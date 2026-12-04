//! Main window: toolbar, breadcrumb, treemap and status bar.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, RwLock, mpsc};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, Key, Modifiers, RichText};
use spacemonger_core::{
    Age, Category, Filter, Kind, Layout, LayoutParams, Matches, NodeId, ROOT, Rect, Scan,
    ScanOptions, SizeMode, Tree, format, layout,
};

use spacemonger_core::volumes::{self, Space};

use crate::actions;
use crate::autoshot::Autoshot;
use crate::crash;
use crate::palette;
use crate::selection::{Selection, Toggle};
use crate::treemap::{self, ColourMode, Style};
use crate::update::{self, Consent, InstallKind, Release, Updater};

const MB: u64 = 1024 * 1024;
const SIZE_CHOICES: [(&str, Option<u64>); 5] = [
    ("Any size", None),
    ("≥ 1 MB", Some(MB)),
    ("≥ 10 MB", Some(10 * MB)),
    ("≥ 100 MB", Some(100 * MB)),
    ("≥ 1 GB", Some(1024 * MB)),
];
const DAY: u64 = 86_400;
const AGE_CHOICES: [(&str, Option<Age>); 5] = [
    ("Any age", None),
    (
        "Changed in last 7 days",
        Some(Age::NewerThan(Duration::from_secs(7 * DAY))),
    ),
    (
        "Changed in last 30 days",
        Some(Age::NewerThan(Duration::from_secs(30 * DAY))),
    ),
    (
        "Older than 1 year",
        Some(Age::OlderThan(Duration::from_secs(365 * DAY))),
    ),
    (
        "Older than 3 years",
        Some(Age::OlderThan(Duration::from_secs(3 * 365 * DAY))),
    ),
];
const FILTER_ID: &str = "filter_text";
/// Open, Show in and Get Info act on at most this many items at once.
const MAX_BULK: usize = 20;

/// While a scan runs, re-lay out at most this often.
const LIVE_RELAYOUT: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LayoutKey {
    /// Which scan's tree the layout was built from. Node ids from one scan
    /// mean nothing in another, so a layout is never reused across scans.
    scan: u64,
    zoom: NodeId,
    w: i32,
    h: i32,
    mode: SizeMode,
    density: i32,
    header: i32,
    generation: u64,
}

impl LayoutKey {
    /// Whether a layout built for `old` can still be drawn for `self`: the same
    /// key, or (while `throttled`) the same scan with only new data added.
    fn can_reuse(self, old: LayoutKey, throttled: bool) -> bool {
        let only_data_changed = LayoutKey {
            generation: old.generation,
            ..self
        } == old;
        old == self || (only_data_changed && throttled)
    }
}

struct TrashJob {
    /// Node, path and size of each item, in the order they are trashed.
    items: Vec<(NodeId, PathBuf, u64)>,
    /// The tree the nodes belong to, so a rescan in between is noticed.
    tree: Arc<RwLock<Tree>>,
    /// One result per item, tagged with its index in `items`.
    rx: mpsc::Receiver<(usize, Result<(), String>)>,
    /// Results received so far.
    done: usize,
    moved: usize,
    moved_bytes: u64,
    failed: Vec<(NodeId, PathBuf, String)>,
}

pub struct SpaceMongerApp {
    root_path: Option<PathBuf>,
    scan: Option<Scan>,
    tree: Option<Arc<RwLock<Tree>>>,
    /// Bumped each time `tree` is replaced by a new scan; keys the caches below.
    scan_id: u64,
    started: Instant,
    finished_in: Option<Duration>,

    zoom: NodeId,
    /// After a rescan, zoom back to this path (relative to the root) once it appears.
    pending_zoom: Option<PathBuf>,
    selection: Selection,
    /// Box the context menu was opened on.
    menu_target: Option<NodeId>,

    mode: SizeMode,
    density: i32,
    colour: ColourMode,
    /// Bytes per file category in the current view, refreshed with the layout.
    legend: [u64; Category::ALL.len()],

    filter_text: String,
    filter_size: usize,
    filter_age: usize,
    filter_error: Option<String>,
    filter: Filter,
    /// Bumped whenever the filter settings change.
    filter_version: u64,
    matches: Option<Matches>,
    /// Layout (scan id and generation), size mode and filter version `matches` was built for.
    matches_key: Option<(u64, u64, SizeMode, u64)>,

    layout: Layout,
    layout_key: Option<LayoutKey>,
    layout_at: Instant,

    error: Option<String>,
    /// Space on the volume being scanned, read when a scan starts or a trash finishes.
    volume_space: Option<Space>,
    /// Last folder scanned, from saved settings.
    last_path: Option<PathBuf>,
    /// Short-lived message in the status bar: text, is-error, when shown.
    notice: Option<(String, bool, Instant)>,
    /// Waiting for the user to confirm moving these nodes to the trash.
    confirm_trash: Option<Vec<NodeId>>,
    /// A trash operation running in the background.
    trash_job: Option<TrashJob>,
    /// Results of Get Info / Properties requests run off the UI thread.
    info_tx: mpsc::Sender<(PathBuf, std::io::Result<()>)>,
    info_rx: mpsc::Receiver<(PathBuf, std::io::Result<()>)>,
    title: String,
    autoshot: Option<Autoshot>,
    /// Crash reports from earlier runs, waiting to be shown.
    crash_reports: Vec<crash::Report>,
    /// Debug aid: panic after the first frame, to test crash reporting.
    test_panic: bool,
    show_about: bool,
    /// Opt-in check for a newer release.
    updater: Updater,
}

impl SpaceMongerApp {
    pub fn new(cc: &eframe::CreationContext<'_>, path: Option<PathBuf>) -> Self {
        let (info_tx, info_rx) = mpsc::channel();
        let mut app = SpaceMongerApp {
            root_path: None,
            scan: None,
            tree: None,
            scan_id: 0,
            started: Instant::now(),
            finished_in: None,
            zoom: ROOT,
            pending_zoom: None,
            selection: Selection::default(),
            menu_target: None,
            mode: SizeMode::Allocated,
            density: 0,
            colour: ColourMode::Depth,
            legend: [0; Category::ALL.len()],
            filter_text: String::new(),
            filter_size: 0,
            filter_age: 0,
            filter_error: None,
            filter: Filter::default(),
            filter_version: 0,
            matches: None,
            matches_key: None,
            layout: Layout::default(),
            layout_key: None,
            layout_at: Instant::now(),
            error: None,
            volume_space: None,
            last_path: None,
            notice: None,
            confirm_trash: None,
            trash_job: None,
            info_tx,
            info_rx,
            title: String::new(),
            autoshot: Autoshot::from_env(),
            crash_reports: crash::pending(),
            test_panic: std::env::var_os("SPACEMONGER_PANIC").is_some(),
            show_about: std::env::var_os("SPACEMONGER_ABOUT").is_some(),
            updater: Updater::load(|_| None),
        };
        if let Some(st) = cc.storage {
            app.load_settings(st);
        }
        app.updater.fake_from_env();
        if let Some(p) = path {
            app.start_scan(p);
            // Debug aid alongside SPACEMONGER_SCREENSHOT: open zoomed into this subfolder.
            app.pending_zoom = std::env::var_os("SPACEMONGER_ZOOM").map(PathBuf::from);
            if let Ok(f) = std::env::var("SPACEMONGER_FILTER") {
                app.filter_text = f;
                app.apply_filter_settings();
            }
            if std::env::var("SPACEMONGER_COLOUR").is_ok_and(|v| v == "type") {
                app.colour = ColourMode::FileType;
            }
        }
        app
    }

    fn start_scan(&mut self, path: PathBuf) {
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        match Scan::start(&path, ScanOptions::default()) {
            Ok(scan) => {
                self.tree = Some(Arc::clone(&scan.tree));
                self.scan_id += 1;
                self.scan = Some(scan);
                self.volume_space = volumes::space(&path);
                self.last_path = Some(path.clone());
                self.root_path = Some(path);
                self.started = Instant::now();
                self.finished_in = None;
                self.zoom = ROOT;
                self.selection.clear();
                self.menu_target = None;
                self.layout_key = None;
                self.error = None;
            }
            Err(e) => self.error = Some(format!("{}: {e}", path.display())),
        }
    }

    /// Scan the same folder again, keeping the zoom. `tree` is the current
    /// tree, passed in by callers that already hold its read lock: taking it
    /// a second time on one thread can deadlock if the scanner is waiting to write.
    fn rescan(&mut self, tree: Option<&Tree>) {
        let Some(root) = self.root_path.clone() else {
            return;
        };
        let rel = tree.and_then(|t| {
            t.path(self.zoom)
                .strip_prefix(&root)
                .ok()
                .map(Path::to_path_buf)
        });
        self.start_scan(root);
        self.pending_zoom = rel.filter(|r| !r.as_os_str().is_empty());
    }

    fn cancel_scan(&mut self) {
        if let Some(s) = &self.scan {
            s.cancel();
        }
    }

    fn scanning(&self) -> bool {
        self.scan.as_ref().is_some_and(|s| !s.is_done())
    }

    fn open_dialog(&mut self) {
        let mut dlg = rfd::FileDialog::new();
        if let Some(p) = &self.root_path {
            dlg = dlg.set_directory(p);
        }
        if let Some(p) = dlg.pick_folder() {
            self.start_scan(p);
        }
    }

    fn zoom_to(&mut self, id: NodeId) {
        self.zoom = id;
        // A selection of several items is kept while moving around, so it
        // can be gathered from different folders.
        if self.selection.len() <= 1 {
            self.selection.clear();
        }
        self.pending_zoom = None;
    }

    fn zoom_out(&mut self, tree: &Tree) {
        if let Some(p) = tree.node(self.zoom).parent {
            let from = self.zoom;
            self.zoom_to(p);
            if self.selection.is_empty() {
                self.selection.set_one(Some(from));
            }
        }
    }

    fn params(&self, ui: &egui::Ui) -> LayoutParams {
        let mut p = LayoutParams::with_density(self.density);
        let line_h = ui.fonts_mut(|f| f.row_height(&treemap::box_font()));
        p.header = line_h.ceil() as i32 + 2;
        p
    }

    /// `scan` is the id of the scan `tree` came from. Callers pass the id read
    /// with the tree's lock, since a rescan earlier in the frame changes `self.scan_id`.
    fn ensure_layout(&mut self, tree: &Tree, scan: u64, ui: &egui::Ui) {
        let size = ui.available_size();
        let params = self.params(ui);
        let key = LayoutKey {
            scan,
            zoom: self.zoom,
            w: size.x.floor() as i32 - 1,
            h: size.y.floor() as i32 - 1,
            mode: self.mode,
            density: self.density,
            header: params.header,
            generation: tree.generation(),
        };
        if let Some(old) = self.layout_key
            && key.can_reuse(old, self.layout_at.elapsed() < LIVE_RELAYOUT)
        {
            return;
        }
        self.layout = layout(
            tree,
            self.zoom,
            Rect::new(0, 0, key.w, key.h),
            &params,
            self.mode,
        );
        self.layout_key = Some(key);
        self.legend = spacemonger_core::category::totals(tree, self.zoom, self.mode);
        self.layout_at = Instant::now();
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        let (open, rescan, up, top, esc, enter) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::COMMAND, Key::O),
                i.consume_key(Modifiers::COMMAND, Key::R)
                    || i.consume_key(Modifiers::NONE, Key::F5),
                i.consume_key(Modifiers::NONE, Key::Backspace)
                    || i.consume_key(Modifiers::ALT, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::Home),
                i.consume_key(Modifiers::NONE, Key::Escape),
                i.consume_key(Modifiers::NONE, Key::Enter),
            )
        });
        if open {
            self.open_dialog();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            ctx.memory_mut(|m| m.request_focus(egui::Id::unique(FILTER_ID)));
        }
        let Some(tree) = self.tree.clone() else {
            return;
        };
        let t = tree.read().expect("tree lock poisoned");
        if rescan {
            self.rescan(Some(&t));
            return;
        }
        if up {
            self.zoom_out(&t);
        }
        if top {
            self.zoom_to(ROOT);
        }
        if esc {
            if self.scanning() {
                self.cancel_scan();
            } else {
                self.selection.clear();
            }
        }
        let trash_key = ctx.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND, Key::Backspace)
                || i.consume_key(Modifiers::NONE, Key::Delete)
        });
        if trash_key && self.can_trash(self.selection.items()) {
            self.confirm_trash = Some(self.selection.items().to_vec());
        }
        if enter
            && let Some(s) = self.selection.single()
            && t.node(s).kind == Kind::Dir
        {
            self.zoom_to(s);
        }
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui, tree: Option<&Tree>) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("Open folder…").clicked() {
                    ui.close();
                    self.open_dialog();
                }
                ui.menu_button("Open drive", |ui| self.open_menu(ui));
                ui.separator();
                if self.scanning() {
                    if ui.button("Stop scan").clicked() {
                        ui.close();
                        self.cancel_scan();
                    }
                } else if ui
                    .add_enabled(tree.is_some(), egui::Button::new("Rescan"))
                    .clicked()
                {
                    ui.close();
                    self.rescan(tree);
                }
                ui.separator();
                if ui.button("Quit").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("View", |ui| {
                let can_up = self.zoom != ROOT;
                if ui
                    .add_enabled(can_up, egui::Button::new("Zoom out"))
                    .clicked()
                    && let Some(t) = tree
                {
                    ui.close();
                    self.zoom_out(t);
                }
                if ui
                    .add_enabled(can_up, egui::Button::new("Zoom to top"))
                    .clicked()
                {
                    ui.close();
                    self.zoom_to(ROOT);
                }
                ui.separator();
                ui.radio_value(&mut self.mode, SizeMode::Allocated, "Size on disk");
                ui.radio_value(&mut self.mode, SizeMode::Apparent, "File length");
                ui.separator();
                ui.radio_value(&mut self.colour, ColourMode::Depth, "Colour by depth");
                ui.radio_value(&mut self.colour, ColourMode::FileType, "Colour by type");
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Density");
                    ui.add(egui::Slider::new(&mut self.density, -3..=3).show_value(false));
                });
            });
            ui.menu_button("Help", |ui| {
                if ui.button("About SpaceMonger").clicked() {
                    ui.close();
                    self.show_about = true;
                }
                ui.separator();
                if ui.button("SpaceMonger on GitHub").clicked() {
                    ui.close();
                    ui.ctx().open_url(egui::OpenUrl::new_tab(crate::REPO_URL));
                }
                if ui.button("Report a problem").clicked() {
                    ui.close();
                    let url = format!("{}/issues/new", crate::REPO_URL);
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
                ui.separator();
                let checking = self.updater.checking();
                if ui
                    .add_enabled(!checking, egui::Button::new("Check for Updates Now"))
                    .clicked()
                {
                    ui.close();
                    self.updater.start(ui.ctx(), true);
                }
                let mut auto = self.updater.consent == Consent::On;
                if ui
                    .checkbox(&mut auto, "Check for updates daily")
                    .on_hover_text(
                        "Asks api.github.com for the latest release. Nothing else is sent.",
                    )
                    .changed()
                {
                    self.updater.consent = if auto { Consent::On } else { Consent::Off };
                }
                ui.separator();
                if let Some(dir) = crash::dir()
                    && ui.button("Show crash reports").clicked()
                {
                    ui.close();
                    let shown = std::fs::create_dir_all(&dir).and_then(|()| actions::open(&dir));
                    if let Err(e) = shown {
                        self.notify(format!("Could not open {}: {e}", dir.display()), true);
                    }
                }
            });
        });
    }

    /// A newer release is out: say so, and how to get it.
    fn update_banner(&mut self, ui: &mut egui::Ui, rel: &Release) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("SpaceMonger {} is available", rel.version)).strong());
            if !rel.notes.is_empty() {
                let notes: String = rel.notes.chars().take(1500).collect();
                ui.label(RichText::new("What's new").underline())
                    .on_hover_text(notes);
            }
            match self.updater.install_kind() {
                InstallKind::Homebrew => {
                    if ui
                        .button("Copy upgrade command")
                        .on_hover_text(update::BREW_UPGRADE)
                        .clicked()
                    {
                        ui.ctx().copy_text(update::BREW_UPGRADE.to_owned());
                        self.notify(format!("Copied: {}", update::BREW_UPGRADE), false);
                    }
                }
                InstallKind::Deb | InstallKind::Direct => {
                    if ui.button("Download…").clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(&rel.url));
                    }
                }
            }
            if ui.button("Skip this version").clicked() {
                self.updater.skip_available();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("Hide")
                    .on_hover_text("Hide until next launch")
                    .clicked()
                {
                    self.updater.hidden = true;
                }
            });
        });
    }

    /// Ask once whether to check for updates. Nothing is sent until the
    /// user says yes.
    fn update_consent(&mut self, ctx: &egui::Context) {
        if self.updater.consent != Consent::Unset
            || !self.crash_reports.is_empty()
            || self.autoshot.is_some()
        {
            return;
        }
        egui::Window::new("Check for updates?")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::RIGHT_BOTTOM, [-12.0, -40.0])
            .show(ctx, |ui| {
                ui.set_max_width(320.0);
                ui.label(
                    "SpaceMonger can ask GitHub once a day whether a newer version is \
                     out. Only that request is made; nothing about this computer or \
                     its files is sent. You can change this in the Help menu.",
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Check daily").clicked() {
                        self.updater.consent = Consent::On;
                    }
                    if ui.button("Don't check").clicked() {
                        self.updater.consent = Consent::Off;
                    }
                });
            });
    }

    fn about_window(&mut self, ctx: &egui::Context) {
        egui::Window::new("About SpaceMonger")
            .open(&mut self.show_about)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(4.0);
                    ui.heading(RichText::new("SpaceMonger").size(24.0).strong());
                    ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
                    ui.add_space(8.0);
                    ui.label("See what's using your disk.");
                    ui.add_space(8.0);
                    ui.hyperlink_to("SpaceMonger on GitHub", crate::REPO_URL);
                    ui.add_space(8.0);
                    ui.label("A Rust port of SpaceMonger 1.4 by Sean Werkema.");
                    ui.hyperlink_to("SpaceMonger 1.4 source", crate::ORIGINAL_URL);
                    ui.add_space(8.0);
                    ui.label(RichText::new("MIT licence").weak());
                    ui.add_space(4.0);
                });
            });
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, tree: Option<&Tree>) {
        ui.horizontal(|ui| {
            ui.menu_button("📂 Open", |ui| self.open_menu(ui))
                .response
                .on_hover_text("Open a folder or drive (⌘O / Ctrl+O chooses a folder)");
            let has_tree = self.tree.is_some();
            if self.scanning() {
                if ui
                    .button("⏹ Stop")
                    .on_hover_text("Stop scanning (Esc)")
                    .clicked()
                {
                    self.cancel_scan();
                }
            } else if ui
                .add_enabled(has_tree, egui::Button::new("⟳ Rescan"))
                .on_hover_text("Scan again (F5)")
                .clicked()
            {
                self.rescan(tree);
            }
            ui.separator();
            let can_up = self.zoom != ROOT;
            if ui
                .add_enabled(can_up, egui::Button::new("⬆ Up"))
                .on_hover_text("Zoom out (Backspace)")
                .clicked()
                && let Some(t) = tree
            {
                self.zoom_out(t);
            }
            if ui
                .add_enabled(can_up, egui::Button::new("⏫ Top"))
                .on_hover_text("Zoom out fully (Home)")
                .clicked()
            {
                self.zoom_to(ROOT);
            }
            ui.separator();
            egui::ComboBox::from_id_salt("size_mode")
                .selected_text(match self.mode {
                    SizeMode::Allocated => "Size on disk",
                    SizeMode::Apparent => "File length",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.mode, SizeMode::Allocated, "Size on disk");
                    ui.selectable_value(&mut self.mode, SizeMode::Apparent, "File length");
                });
            egui::ComboBox::from_id_salt("colour_mode")
                .selected_text(match self.colour {
                    ColourMode::Depth => "Colour by depth",
                    ColourMode::FileType => "Colour by type",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.colour, ColourMode::Depth, "Colour by depth");
                    ui.selectable_value(&mut self.colour, ColourMode::FileType, "Colour by type");
                });
            ui.label("Density");
            ui.add(egui::Slider::new(&mut self.density, -3..=3).show_value(false));
        });
    }

    fn load_settings(&mut self, st: &dyn eframe::Storage) {
        let get = |k: &str| st.get_string(k);
        if let Some(v) = get("size_mode") {
            self.mode = if v == "apparent" {
                SizeMode::Apparent
            } else {
                SizeMode::Allocated
            };
        }
        if let Some(v) = get("colour") {
            self.colour = if v == "type" {
                ColourMode::FileType
            } else {
                ColourMode::Depth
            };
        }
        if let Some(d) = get("density").and_then(|v| v.parse::<i32>().ok()) {
            self.density = d.clamp(-3, 3);
        }
        self.last_path = get("last_path").map(PathBuf::from);
        self.updater = Updater::load(get);
    }

    /// Menu of volumes, with used and free space, plus the last folder.
    fn open_menu(&mut self, ui: &mut egui::Ui) {
        if ui.button("Choose folder…").clicked() {
            ui.close();
            self.open_dialog();
        }
        if let Some(last) = self.last_path.clone()
            && self.root_path.as_ref() != Some(&last)
            && ui.button(format!("Last: {}", last.display())).clicked()
        {
            ui.close();
            self.start_scan(last);
        }
        ui.separator();
        for v in volumes::list() {
            let label = match v.space {
                Some(sp) => format!(
                    "{}   {} free of {}",
                    v.name,
                    format::size(sp.available),
                    format::size(sp.total)
                ),
                None => v.name.clone(),
            };
            if ui
                .button(label)
                .on_hover_text(v.path.display().to_string())
                .clicked()
            {
                ui.close();
                self.start_scan(v.path);
            }
        }
    }

    fn notify(&mut self, text: String, is_error: bool) {
        self.notice = Some((text, is_error, Instant::now()));
    }

    fn open_node(&mut self, tree: &Tree, id: NodeId) {
        let path = tree.path(id);
        if let Err(e) = actions::open(&path) {
            self.notify(format!("Could not open {}: {e}", path.display()), true);
        }
    }

    fn reveal_node(&mut self, tree: &Tree, id: NodeId) {
        let path = tree.path(id);
        if let Err(e) = actions::reveal(&path) {
            self.notify(format!("Could not show {}: {e}", path.display()), true);
        }
    }

    fn info_node(&mut self, ctx: &egui::Context, tree: &Tree, id: NodeId) {
        let path = tree.path(id);
        if cfg!(windows) {
            // The Properties sheet lives on the calling thread's message loop.
            let res = actions::show_info(&path);
            let _ = self.info_tx.send((path, res));
        } else {
            // Finder can block on the Automation prompt; keep the UI live.
            let tx = self.info_tx.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let res = actions::show_info(&path);
                let _ = tx.send((path, res));
                ctx.request_repaint();
            });
        }
    }

    fn poll_info(&mut self) {
        while let Ok((path, res)) = self.info_rx.try_recv() {
            if let Err(e) = res {
                self.notify(
                    format!(
                        "Could not show {} for {}: {e}",
                        actions::info_label(),
                        path.display()
                    ),
                    true,
                );
            }
        }
    }

    /// Cmd/Ctrl-click: add the box to the selection or take it out.
    fn toggle_selected(&mut self, tree: &Tree, id: NodeId) {
        match self.selection.toggle(tree, id) {
            Toggle::Added | Toggle::Removed => {}
            Toggle::Covered(folder) => self.notify(
                format!("Already included in {}", tree.path(folder).display()),
                false,
            ),
            Toggle::Ignored => self.notify(
                "The whole scan can't be part of a multiple selection".to_owned(),
                false,
            ),
        }
    }

    fn can_trash(&self, ids: &[NodeId]) -> bool {
        !ids.is_empty() && !ids.contains(&ROOT) && !self.scanning() && self.trash_job.is_none()
    }

    fn confirm_trash_dialog(&mut self, ctx: &egui::Context, tree: &Tree) {
        let Some(ids) = &self.confirm_trash else {
            return;
        };
        let items: Vec<(NodeId, PathBuf, u64)> = ids
            .iter()
            .map(|&id| (id, tree.path(id), tree.size(id, self.mode)))
            .collect();
        let total: u64 = items.iter().map(|i| i.2).sum();
        let mut decision = None;
        let modal = egui::Modal::new(egui::Id::unique("confirm_trash")).show(ctx, |ui| {
            ui.set_max_width(560.0);
            if let [(id, path, size)] = items.as_slice() {
                let n = tree.node(*id);
                ui.heading("Move to Trash?");
                ui.add_space(6.0);
                ui.label(RichText::new(path.display().to_string()).monospace());
                let what = if n.kind == Kind::Dir {
                    format!(
                        "Folder with {} items, {}",
                        format::count(n.descendants),
                        format::size(*size)
                    )
                } else {
                    format::size(*size)
                };
                ui.label(what);
            } else {
                ui.heading(format!("Move {} items to Trash?", items.len()));
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .max_height(280.0)
                    .show(ui, |ui| {
                        egui::Grid::new("trash_list")
                            .num_columns(2)
                            .striped(true)
                            .show(ui, |ui| {
                                for (_, path, size) in &items {
                                    ui.label(RichText::new(path.display().to_string()).monospace());
                                    ui.label(format::size(*size));
                                    ui.end_row();
                                }
                            });
                    });
                ui.add_space(6.0);
                ui.label(format!("Total: {}", format::size(total)));
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let label = if items.len() == 1 {
                    "Move to Trash".to_owned()
                } else {
                    format!("Move {} items to Trash", items.len())
                };
                if ui.button(label).clicked() {
                    decision = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    decision = Some(false);
                }
            });
        });
        if modal.should_close() && decision.is_none() {
            decision = Some(false);
        }
        match decision {
            Some(true) => {
                self.confirm_trash = None;
                self.start_trash(items);
            }
            Some(false) => self.confirm_trash = None,
            None => {}
        }
    }

    /// Offer the first crash report from an earlier run. A panic can be
    /// followed by a second report ("panic in a function that cannot
    /// unwind") as it reaches the windowing code; the first one has the cause.
    fn crash_dialog(&mut self, ctx: &egui::Context) {
        let Some(report) = self.crash_reports.first() else {
            return;
        };
        let text = crash::redact(&report.text);
        let more = self.crash_reports.len() - 1;
        let mut dismiss = false;
        let modal = egui::Modal::new(egui::Id::unique("crash_report")).show(ctx, |ui| {
            ui.set_width(640.0);
            ui.heading("SpaceMonger quit unexpectedly last time");
            ui.add_space(6.0);
            ui.label(
                "This report stayed on this computer. To report the problem, copy the \
                 report, then open a GitHub issue and paste it in. Your home folder \
                 is shown as ~.",
            );
            if more > 0 {
                let what = if more == 1 {
                    "report is"
                } else {
                    "reports are"
                };
                ui.label(format!("{more} more {what} in the crash folder."));
            }
            ui.add_space(6.0);
            egui::ScrollArea::both()
                .max_height(320.0)
                .max_width(640.0)
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(&text).monospace().size(11.0))
                            .wrap_mode(egui::TextWrapMode::Extend),
                    );
                });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Copy report").clicked() {
                    ctx.copy_text(text.clone());
                    self.notice = Some(("Crash report copied".to_owned(), false, Instant::now()));
                }
                if ui.button("Open GitHub issue").clicked() {
                    ctx.copy_text(text.clone());
                    ctx.open_url(egui::OpenUrl::new_tab(report.issue_url()));
                }
                if ui
                    .button(format!("Show in {}", actions::file_manager_name()))
                    .clicked()
                {
                    let _ = actions::reveal(&report.path);
                }
                if ui.button("Dismiss").clicked() {
                    dismiss = true;
                }
            });
        });
        if dismiss || modal.should_close() {
            for r in self.crash_reports.drain(..) {
                if let Err(e) = crash::mark_seen(&r) {
                    self.notice = Some((
                        format!("Could not mark {} as seen: {e}", r.path.display()),
                        true,
                        Instant::now(),
                    ));
                }
            }
        }
    }

    fn start_trash(&mut self, items: Vec<(NodeId, PathBuf, u64)>) {
        let Some(tree) = self.tree.clone() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        let paths: Vec<PathBuf> = items.iter().map(|i| i.1.clone()).collect();
        std::thread::spawn(move || {
            for (i, p) in paths.iter().enumerate() {
                let res = if std::fs::symlink_metadata(p).is_err() {
                    Err("it no longer exists; rescan to refresh".to_owned())
                } else {
                    actions::move_to_trash(p)
                };
                if tx.send((i, res)).is_err() {
                    break;
                }
            }
        });
        self.trash_job = Some(TrashJob {
            items,
            tree,
            rx,
            done: 0,
            moved: 0,
            moved_bytes: 0,
            failed: Vec::new(),
        });
    }

    /// Apply each item's result as the background trash reports it, and
    /// report once every item is done.
    fn poll_trash(&mut self) {
        let Some(mut job) = self.trash_job.take() else {
            return;
        };
        let same_tree = self
            .tree
            .as_ref()
            .is_some_and(|t| Arc::ptr_eq(t, &job.tree));
        let mut removed = false;
        loop {
            let (i, res) = match job.rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    // The worker sends in order, so anything not reported
                    // was never attempted.
                    for (node, path, _) in &job.items[job.done..] {
                        job.failed
                            .push((*node, path.clone(), "trash worker stopped".to_owned()));
                    }
                    job.done = job.items.len();
                    break;
                }
            };
            job.done += 1;
            let (node, path, size) = &job.items[i];
            match res {
                Ok(()) => {
                    job.moved += 1;
                    job.moved_bytes += size;
                    if same_tree {
                        let mut t = job.tree.write().expect("tree lock poisoned");
                        if t.ancestry(self.zoom).contains(node) {
                            self.zoom = t.node(*node).parent.unwrap_or(ROOT);
                        }
                        t.remove(*node);
                        removed = true;
                    }
                }
                Err(e) => job.failed.push((*node, path.clone(), e)),
            }
        }
        if removed {
            let t = job.tree.read().expect("tree lock poisoned");
            self.selection.retain_alive(&t);
        }
        if job.done < job.items.len() {
            self.trash_job = Some(job);
            return;
        }

        if job.moved > 0
            && let Some(root) = &self.root_path
        {
            self.volume_space = volumes::space(root);
        }
        let n = job.items.len();
        let text = match (job.failed.first(), n) {
            (None, 1) => format!(
                "Moved {} to Trash ({})",
                job.items[0].1.display(),
                format::size(job.moved_bytes)
            ),
            (None, _) => format!(
                "Moved {n} items to Trash ({})",
                format::size(job.moved_bytes)
            ),
            (Some((_, path, e)), 1) => {
                format!("Could not move {} to Trash: {e}", path.display())
            }
            (Some((_, path, e)), _) => {
                let more = match job.failed.len() - 1 {
                    0 => String::new(),
                    m => format!(" (+{m} more)"),
                };
                format!(
                    "Moved {} of {n} ({}). Could not move {}: {e}{more}",
                    job.moved,
                    format::size(job.moved_bytes),
                    path.display()
                )
            }
        };
        let failed = !job.failed.is_empty();
        if failed && n > 1 && same_tree {
            // Leave what failed selected, to retry or look into.
            let t = job.tree.read().expect("tree lock poisoned");
            self.selection.clear();
            for (node, _, _) in &job.failed {
                self.selection.toggle(&t, *node);
            }
        }
        self.notify(text, failed);
    }

    fn filter_bar(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label("🔍");
            let edit = egui::TextEdit::singleline(&mut self.filter_text)
                .id(egui::Id::unique(FILTER_ID))
                .hint_text("Filter: name or *.mp4  (⌘F / Ctrl+F)")
                .desired_width(260.0);
            changed |= ui.add(edit).changed();
            egui::ComboBox::from_id_salt("filter_size")
                .selected_text(SIZE_CHOICES[self.filter_size].0)
                .show_ui(ui, |ui| {
                    for (i, (label, _)) in SIZE_CHOICES.iter().enumerate() {
                        changed |= ui
                            .selectable_value(&mut self.filter_size, i, *label)
                            .changed();
                    }
                });
            egui::ComboBox::from_id_salt("filter_age")
                .selected_text(AGE_CHOICES[self.filter_age].0)
                .show_ui(ui, |ui| {
                    for (i, (label, _)) in AGE_CHOICES.iter().enumerate() {
                        changed |= ui
                            .selectable_value(&mut self.filter_age, i, *label)
                            .changed();
                    }
                });
            if self.filter.is_active() && ui.button("× Clear").clicked() {
                self.filter_text.clear();
                self.filter_size = 0;
                self.filter_age = 0;
                changed = true;
            }
            if let Some(err) = &self.filter_error {
                ui.colored_label(ui.visuals().error_fg_color, err);
            } else if let Some(m) = self.matches.as_ref().filter(|_| self.filter.is_active()) {
                ui.label(format!(
                    "{} matching files, {}",
                    format::count(m.files),
                    format::size(m.bytes)
                ));
            }
        });
        if changed {
            self.apply_filter_settings();
        }
    }

    fn apply_filter_settings(&mut self) {
        self.filter_error = self.filter.set_name(&self.filter_text).err();
        self.filter.min_size = SIZE_CHOICES[self.filter_size].1;
        self.filter.age = AGE_CHOICES[self.filter_age].1;
        self.filter_version += 1;
    }

    /// Re-evaluate the filter when it or the tree changed (throttled while scanning).
    ///
    /// Call after `ensure_layout`. The matches are rebuilt whenever the layout
    /// is, so their flags always cover every node the layout draws. They have
    /// no throttle of their own: one that lagged the layout's left the flags
    /// shorter than the node ids being drawn.
    fn ensure_matches(&mut self, tree: &Tree) {
        let Some(layout) = self.layout_key else {
            return;
        };
        if !self.filter.is_active() || self.filter_error.is_some() {
            self.matches = None;
            self.matches_key = None;
            return;
        }
        let key = (
            layout.scan,
            layout.generation,
            self.mode,
            self.filter_version,
        );
        if self.matches_key == Some(key) {
            return;
        }
        self.matches = Some(self.filter.apply(tree, self.mode, SystemTime::now()));
        self.matches_key = Some(key);
    }

    /// Swatch, name and share of the view for each file category present.
    fn legend_row(&self, ui: &mut egui::Ui) {
        let total: u64 = self.legend.iter().sum();
        ui.horizontal_wrapped(|ui| {
            let mut cats: Vec<Category> = Category::ALL
                .into_iter()
                .filter(|c| self.legend[c.index()] > 0)
                .collect();
            cats.sort_by_key(|c| std::cmp::Reverse(self.legend[c.index()]));
            for c in cats {
                let bytes = self.legend[c.index()];
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                ui.painter()
                    .rect_filled(rect, 2.0, palette::category_colour(c));
                ui.label(format!("{} {}", c.label(), pct(bytes, total)))
                    .on_hover_text(format::size(bytes));
                ui.add_space(8.0);
            }
        });
    }

    fn breadcrumb(&mut self, ui: &mut egui::Ui, tree: &Tree) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let chain = tree.ancestry(self.zoom);
            for (i, &id) in chain.iter().enumerate() {
                if i > 0 {
                    ui.label(RichText::new("›").weak());
                }
                let label = if id == ROOT {
                    tree.root_path().display().to_string()
                } else {
                    tree.name(id).to_string_lossy().into_owned()
                };
                let current = id == self.zoom;
                if ui.selectable_label(current, label).clicked() && !current {
                    self.zoom_to(id);
                }
            }
            ui.label(
                RichText::new(format!(
                    "  {}",
                    format::size(tree.size(self.zoom, self.mode))
                ))
                .weak(),
            );
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui, tree: Option<&Tree>) {
        if let Some((text, is_error, at)) = &self.notice {
            if at.elapsed() < Duration::from_secs(8) {
                let color = if *is_error {
                    ui.visuals().error_fg_color
                } else {
                    ui.visuals().text_color()
                };
                ui.colored_label(color, text);
                ui.ctx().request_repaint_after(Duration::from_secs(1));
            } else {
                self.notice = None;
            }
        }
        if let Some(job) = &self.trash_job {
            ui.horizontal(|ui| {
                ui.spinner();
                match job.items.as_slice() {
                    [(_, path, _)] => ui.label(format!("Moving {} to Trash…", path.display())),
                    items => ui.label(format!(
                        "Moving {} of {} to Trash…",
                        (job.done + 1).min(items.len()),
                        items.len()
                    )),
                };
            });
        }
        ui.horizontal(|ui| {
            if let Some(err) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, err);
                return;
            }
            let (Some(scan), Some(tree)) = (&self.scan, tree) else {
                ui.label("No folder open");
                return;
            };
            let p = &scan.progress;
            let files = p.files.load(Ordering::Relaxed);
            let dirs = p.dirs.load(Ordering::Relaxed);
            let errors = p.errors.load(Ordering::Relaxed);
            let total = format::size(tree.size(ROOT, self.mode));
            if !scan.is_done() {
                ui.spinner();
                ui.label(format!(
                    "Scanning… {} files, {} folders, {}  ({:.0?})",
                    format::count(files),
                    format::count(dirs),
                    total,
                    self.started.elapsed()
                ));
            } else {
                let took = *self
                    .finished_in
                    .get_or_insert_with(|| self.started.elapsed());
                let mut s = format!(
                    "{} in {} files, {} folders  ·  scanned in {:.1?}",
                    total,
                    format::count(files),
                    format::count(dirs),
                    took
                );
                if p.cancelled.load(Ordering::Relaxed) {
                    s.push_str("  ·  stopped early, totals are partial");
                }
                ui.label(s);
            }
            if let Some(sp) = self.volume_space {
                ui.label(format!(
                    "·  disk: {} free of {}",
                    format::size(sp.available),
                    format::size(sp.total)
                ));
            }
            if errors > 0 {
                ui.label(
                    RichText::new(format!("·  {} unreadable", format::count(errors)))
                        .color(ui.visuals().warn_fg_color),
                )
                .on_hover_text(
                    "Folders that could not be read (permissions). Their contents are not counted.",
                );
            }
            if let Some(sel) = self.selection.single() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let size = tree.size(sel, self.mode);
                    let share = pct(size, tree.size(self.zoom, self.mode));
                    ui.label(format!(
                        "{}  ·  {}  ·  {share}",
                        tree.path(sel).display(),
                        format::size(size)
                    ));
                });
            } else if self.selection.len() > 1 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // The items can sit in different folders, so the share is
                    // of the whole scan rather than of the current view.
                    let size = self.selection.total(tree, self.mode);
                    let share = pct(size, tree.size(ROOT, self.mode));
                    ui.label(format!(
                        "{} items  ·  {}  ·  {share} of scan",
                        self.selection.len(),
                        format::size(size)
                    ));
                });
            }
        });
    }

    fn welcome(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() / 3.0);
            ui.heading("See what's using your disk");
            ui.add_space(12.0);
            if ui
                .button(RichText::new("📂 Open a folder…").size(16.0))
                .clicked()
            {
                self.open_dialog();
            }
            if let Some(home) = std::env::home_dir() {
                ui.add_space(6.0);
                if ui.link(format!("Scan {}", home.display())).clicked() {
                    self.start_scan(home);
                }
            }
            if let Some(last) = self.last_path.clone() {
                ui.add_space(4.0);
                if ui.link(format!("Scan {} again", last.display())).clicked() {
                    self.start_scan(last);
                }
            }
            ui.add_space(18.0);
            ui.label(RichText::new("Drives").strong());
            for v in volumes::list() {
                ui.add_space(4.0);
                let Some(sp) = v.space else { continue };
                let used = sp.used() as f32 / sp.total.max(1) as f32;
                let text = format!(
                    "{}  ·  {} free of {}",
                    v.name,
                    format::size(sp.available),
                    format::size(sp.total)
                );
                let clicked = ui
                    .add(egui::ProgressBar::new(used).text(text).desired_width(360.0))
                    .on_hover_text(format!("Scan {}", v.path.display()))
                    .interact(egui::Sense::click())
                    .clicked();
                if clicked {
                    self.start_scan(v.path);
                }
            }
        });
    }

    fn tooltip(ui: &mut egui::Ui, tree: &Tree, id: NodeId, view_root: NodeId, mode: SizeMode) {
        let n = tree.node(id);
        ui.label(RichText::new(n.name.to_string_lossy()).strong());
        ui.label(
            RichText::new(tree.path(id).display().to_string())
                .small()
                .weak(),
        );
        let size = n.size.get(mode);
        ui.label(format!(
            "{}  ({} bytes)  ·  {} of view",
            format::size(size),
            format::count(size),
            pct(size, tree.size(view_root, mode))
        ));
        if n.size.allocated != n.size.apparent && n.kind != Kind::Dir {
            let (label, other) = match mode {
                SizeMode::Allocated => ("File length", n.size.apparent),
                SizeMode::Apparent => ("Size on disk", n.size.allocated),
            };
            ui.label(RichText::new(format!("{label}: {}", format::size(other))).weak());
        }
        if n.kind == Kind::Dir {
            ui.label(format!("{} items", format::count(n.descendants)));
        }
        if let Some(t) = n.mtime {
            ui.label(format!("Modified {}", format::datetime(t)));
        }
        if n.error {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Some contents could not be read",
            );
        }
    }

    /// What the context menu acts on: the whole selection when it was
    /// opened on a selected box, otherwise just that box.
    fn menu_targets(&self) -> Vec<NodeId> {
        match self.menu_target {
            Some(t) if self.selection.contains(t) => self.selection.items().to_vec(),
            Some(t) => vec![t],
            None => Vec::new(),
        }
    }

    /// Run `f` on each target, at most `MAX_BULK` of them.
    fn for_each_capped(&mut self, targets: &[NodeId], mut f: impl FnMut(&mut Self, NodeId)) {
        for &t in targets.iter().take(MAX_BULK) {
            f(self, t);
        }
        if targets.len() > MAX_BULK {
            self.notify(
                format!("Acted on the first {MAX_BULK} of {} items", targets.len()),
                true,
            );
        }
    }

    fn context_menu(&mut self, ui: &mut egui::Ui, tree: &Tree) {
        let targets = self.menu_targets();
        let any = !targets.is_empty();
        let single_dir = match targets.as_slice() {
            [t] => tree.node(*t).kind == Kind::Dir,
            _ => false,
        };
        // "Open (3 items)" etc. when acting on several.
        let label = |verb: &str| match targets.len() {
            0 | 1 => verb.to_owned(),
            n => format!("{verb} ({n} items)"),
        };
        if ui
            .add_enabled(single_dir, egui::Button::new("Zoom in"))
            .clicked()
        {
            self.zoom_to(targets[0]);
            ui.close();
        }
        if ui
            .add_enabled(self.zoom != ROOT, egui::Button::new("Zoom out"))
            .clicked()
        {
            self.zoom_out(tree);
            ui.close();
        }
        if ui
            .add_enabled(self.zoom != ROOT, egui::Button::new("Zoom to top"))
            .clicked()
        {
            self.zoom_to(ROOT);
            ui.close();
        }
        ui.separator();
        if ui
            .add_enabled(any, egui::Button::new(label("Open")))
            .clicked()
        {
            self.for_each_capped(&targets, |app, t| app.open_node(tree, t));
            ui.close();
        }
        let reveal = label(&format!("Show in {}", actions::file_manager_name()));
        if ui.add_enabled(any, egui::Button::new(reveal)).clicked() {
            self.for_each_capped(&targets, |app, t| app.reveal_node(tree, t));
            ui.close();
        }
        if ui
            .add_enabled(any, egui::Button::new(label(actions::info_label())))
            .clicked()
        {
            let ctx = ui.ctx().clone();
            self.for_each_capped(&targets, |app, t| app.info_node(&ctx, tree, t));
            ui.close();
        }
        let trash_label = match targets.len() {
            0 | 1 => "Move to Trash…".to_owned(),
            n => format!("Move {n} items to Trash…"),
        };
        let trash_btn = ui
            .add_enabled(self.can_trash(&targets), egui::Button::new(trash_label))
            .on_disabled_hover_text("Not available while scanning");
        if trash_btn.clicked() {
            self.confirm_trash = Some(targets.clone());
            ui.close();
        }
        ui.separator();
        if ui
            .add_enabled(any, egui::Button::new(label("Copy path")))
            .clicked()
        {
            let text: Vec<String> = targets
                .iter()
                .map(|&t| tree.path(t).display().to_string())
                .collect();
            ui.ctx().copy_text(text.join("\n"));
            ui.close();
        }
    }

    fn update_title(&mut self, ctx: &egui::Context, tree: Option<&Tree>) {
        let title = match tree {
            Some(t) => format!("{} — SpaceMonger", t.path(self.zoom).display()),
            None => "SpaceMonger".to_owned(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    /// After a rescan, return to the folder that was open once it has been found.
    fn resolve_pending_zoom(&mut self, tree: &Tree) {
        if let Some(rel) = &self.pending_zoom
            && let Some(id) = spacemonger_core::scan::find(tree, rel)
        {
            self.zoom = id;
            self.pending_zoom = None;
        }
    }
}

fn pct(part: u64, whole: u64) -> String {
    if whole == 0 {
        return "–".to_owned();
    }
    let p = part as f64 * 100.0 / whole as f64;
    if part > 0 && p < 0.1 {
        return "<0.1%".to_owned();
    }
    format!("{p:.1}%")
}

impl eframe::App for SpaceMongerApp {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let mode = match self.mode {
            SizeMode::Allocated => "allocated",
            SizeMode::Apparent => "apparent",
        };
        let colour = match self.colour {
            ColourMode::Depth => "depth",
            ColourMode::FileType => "type",
        };
        storage.set_string("size_mode", mode.to_owned());
        storage.set_string("colour", colour.to_owned());
        storage.set_string("density", self.density.to_string());
        if let Some(p) = &self.last_path {
            storage.set_string("last_path", p.display().to_string());
        }
        self.updater.save(storage);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_trash();
        self.poll_info();
        if let Some((text, is_error)) = self.updater.poll() {
            self.notify(text, is_error);
        }
        self.updater.tick(&ctx);
        if self.confirm_trash.is_none() && self.crash_reports.is_empty() {
            self.handle_keys(&ctx);
        }

        // Hold one read lock for the whole frame. The scanner takes the write
        // lock briefly between batches, so this never stalls it for long.
        let tree_arc = self.tree.clone();
        let guard = tree_arc
            .as_ref()
            .map(|t| t.read().expect("tree lock poisoned"));
        let tree = guard.as_deref();
        // The scan `tree` belongs to. A rescan later in this frame replaces
        // `self.tree` and bumps `self.scan_id`, but this frame keeps drawing `tree`.
        let frame_scan = self.scan_id;

        if let Some(t) = tree {
            self.resolve_pending_zoom(t);
        }

        egui::Panel::top("menu_bar").show(ui, |ui| self.menu_bar(ui, tree));
        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.add_space(2.0);
            self.toolbar(ui, tree);
            if tree.is_some() {
                self.filter_bar(ui);
            }
            if let Some(t) = tree {
                self.breadcrumb(ui, t);
                if self.colour == ColourMode::FileType {
                    self.legend_row(ui);
                }
            }
            ui.add_space(2.0);
        });

        if let Some(rel) = self.updater.available.clone()
            && !self.updater.hidden
        {
            egui::Panel::top("update").show(ui, |ui| self.update_banner(ui, &rel));
        }

        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui, tree));

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let Some(t) = tree else {
                    self.welcome(ui);
                    return;
                };
                self.ensure_layout(t, frame_scan, ui);
                self.ensure_matches(t);
                let style = Style {
                    selected: self.selection.items(),
                    mode: self.mode,
                    colour: self.colour,
                    depth_base: t.depth(self.zoom) as u16,
                    matches: self.matches.as_ref().map(|m| m.flags.as_slice()),
                };
                let it = treemap::show(ui, t, &self.layout, &style);
                let resp = &it.response;

                if resp.clicked() {
                    if ui.input(|i| i.modifiers.command) {
                        if let Some(h) = it.hovered {
                            self.toggle_selected(t, h);
                        }
                    } else {
                        self.selection.set_one(it.hovered);
                    }
                }
                if resp.double_clicked()
                    && let Some(h) = it.hovered
                {
                    if t.node(h).kind == Kind::Dir {
                        self.zoom_to(h);
                    } else {
                        self.open_node(t, h);
                    }
                }
                if resp.secondary_clicked() {
                    self.menu_target = it.hovered;
                    // Right-clicking a selected box keeps the selection, so the
                    // menu can act on all of it.
                    if !it.hovered.is_some_and(|h| self.selection.contains(h)) {
                        self.selection.set_one(it.hovered);
                    }
                }
                if let Some(h) = it.hovered
                    && !resp.context_menu_opened()
                {
                    let (zoom, mode) = (self.zoom, self.mode);
                    resp.clone()
                        .on_hover_ui_at_pointer(|ui| Self::tooltip(ui, t, h, zoom, mode));
                }
                resp.context_menu(|ui| self.context_menu(ui, t));
                if it.hovered.is_some() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
            });

        if let Some(t) = tree {
            self.confirm_trash_dialog(&ctx, t);
        }
        self.about_window(&ctx);
        self.crash_dialog(&ctx);
        self.update_consent(&ctx);
        self.update_title(&ctx, tree);
        drop(guard);
        if self.trash_job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        if self.scanning() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        let done = !self.scanning();
        if let Some(a) = &mut self.autoshot {
            a.tick(&ctx, done);
        }
        if self.test_panic && ctx.cumulative_frame_nr() > 0 {
            panic!("SPACEMONGER_PANIC is set: test crash");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(scan: u64, generation: u64) -> LayoutKey {
        LayoutKey {
            scan,
            zoom: ROOT,
            w: 800,
            h: 600,
            mode: SizeMode::Allocated,
            density: 0,
            header: 16,
            generation,
        }
    }

    #[test]
    fn layout_reused_while_throttled_within_one_scan() {
        assert!(key(1, 20).can_reuse(key(1, 10), true));
        assert!(!key(1, 20).can_reuse(key(1, 10), false));
        assert!(key(1, 10).can_reuse(key(1, 10), false));
    }

    #[test]
    fn layout_never_reused_across_scans() {
        // A rescan's new tree: the old layout's node ids may not exist in it.
        assert!(!key(2, 1).can_reuse(key(1, 33441), true));
        // Even when a finished rescan reaches the same generation.
        assert!(!key(2, 10).can_reuse(key(1, 10), false));
    }
}
