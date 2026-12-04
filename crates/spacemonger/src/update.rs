//! Opt-in check for a newer release on GitHub.
//!
//! Nothing is sent unless the user has turned automatic checks on, or asks
//! for a check from the Help menu. A check is one HTTPS GET of the latest
//! release's metadata from api.github.com; nothing about this computer or
//! its files goes with it. SpaceMonger never downloads or installs the
//! update itself: it says what is new and how to get it.

use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui;

const LATEST_URL: &str = "https://api.github.com/repos/fmcglinn/SpaceMonger/releases/latest";
/// Automatic checks run at most this often.
const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

/// Whether the user has agreed to automatic checks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Consent {
    /// Not asked yet.
    Unset,
    On,
    Off,
}

/// How this copy was installed, which decides how to upgrade it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InstallKind {
    Homebrew,
    Deb,
    Direct,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Version(u64, u64, u64);

impl Version {
    /// Parse `X.Y.Z` or `vX.Y.Z`. Anything else, pre-releases included, is `None`.
    pub fn parse(s: &str) -> Option<Self> {
        let mut it = s.strip_prefix('v').unwrap_or(s).split('.');
        let v = Version(
            it.next()?.parse().ok()?,
            it.next()?.parse().ok()?,
            it.next()?.parse().ok()?,
        );
        it.next().is_none().then_some(v)
    }

    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).expect("crate version is X.Y.Z")
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Clone, Debug)]
pub struct Release {
    pub version: Version,
    pub url: String,
    pub notes: String,
}

/// A newer release, `None` if this is the latest, or why the check failed.
type CheckResult = Result<Option<Release>, String>;

pub struct Updater {
    pub consent: Consent,
    /// Unix time of the last check, automatic or not.
    last_check: u64,
    /// A version the user chose to skip.
    skip: Option<Version>,
    install: InstallKind,
    /// A check in flight, and whether the user asked for it.
    pending: Option<(mpsc::Receiver<CheckResult>, bool)>,
    /// A newer release, once found.
    pub available: Option<Release>,
    /// The banner was closed for this session.
    pub hidden: bool,
}

impl Updater {
    pub fn load(get: impl Fn(&str) -> Option<String>) -> Self {
        Updater {
            consent: match get("update_check").as_deref() {
                Some("on") => Consent::On,
                Some("off") => Consent::Off,
                _ => Consent::Unset,
            },
            last_check: get("update_last_check")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            skip: get("update_skip").and_then(|v| Version::parse(&v)),
            install: detect_install(),
            pending: None,
            available: None,
            hidden: false,
        }
    }

    pub fn save(&self, storage: &mut dyn eframe::Storage) {
        let consent = match self.consent {
            Consent::Unset => return,
            Consent::On => "on",
            Consent::Off => "off",
        };
        storage.set_string("update_check", consent.to_owned());
        storage.set_string("update_last_check", self.last_check.to_string());
        if let Some(v) = &self.skip {
            storage.set_string("update_skip", v.to_string());
        }
    }

    /// Debug aid: `SPACEMONGER_UPDATE=X.Y.Z` acts as if that release were
    /// out, without asking GitHub, to show the banner.
    pub fn fake_from_env(&mut self) {
        if let Some(version) = std::env::var("SPACEMONGER_UPDATE")
            .ok()
            .and_then(|v| Version::parse(&v))
        {
            self.available = Some(Release {
                url: format!("{}/releases/tag/v{version}", crate::REPO_URL),
                notes: "Test release from SPACEMONGER_UPDATE.".to_owned(),
                version,
            });
        }
    }

    pub fn checking(&self) -> bool {
        self.pending.is_some()
    }

    /// Start an automatic check if they are on and one is due.
    pub fn tick(&mut self, ctx: &egui::Context) {
        if self.consent == Consent::On
            && self.pending.is_none()
            && now().saturating_sub(self.last_check) >= INTERVAL.as_secs()
        {
            self.start(ctx, false);
        }
    }

    /// Check now. `manual` checks report "up to date" and errors.
    pub fn start(&mut self, ctx: &egui::Context, manual: bool) {
        if self.pending.is_some() {
            return;
        }
        self.last_check = now();
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let res = fetch().map(|r| r.filter(|r| r.version > Version::current()));
            let _ = tx.send(res);
            ctx.request_repaint();
        });
        self.pending = Some((rx, manual));
    }

    /// Collect a finished check. Returns a status-bar message for a manual
    /// check: text and whether it is an error.
    pub fn poll(&mut self) -> Option<(String, bool)> {
        let (rx, manual) = self.pending.as_ref()?;
        let manual = *manual;
        let res = match rx.try_recv() {
            Ok(res) => res,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err("the check stopped".to_owned()),
        };
        self.pending = None;
        match res {
            Ok(Some(rel)) => {
                // A manual check shows a skipped version again.
                if manual || self.skip.as_ref() != Some(&rel.version) {
                    self.hidden = false;
                    self.available = Some(rel);
                }
                None
            }
            Ok(None) => manual.then(|| {
                (
                    format!("SpaceMonger {} is the latest version", Version::current()),
                    false,
                )
            }),
            Err(e) => manual.then(|| (format!("Could not check for updates: {e}"), true)),
        }
    }

    pub fn skip_available(&mut self) {
        if let Some(r) = self.available.take() {
            self.skip = Some(r.version);
        }
    }

    pub fn install_kind(&self) -> InstallKind {
        self.install
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The latest published release, or `None` if there isn't one yet.
fn fetch() -> Result<Option<Release>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut resp = agent
        .get(LATEST_URL)
        .header("Accept", "application/vnd.github+json")
        .header(
            "User-Agent",
            concat!("SpaceMonger/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|e| e.to_string())?;
    match resp.status().as_u16() {
        200 => {}
        404 => return Ok(None),
        s => return Err(format!("GitHub answered HTTP {s}")),
    }
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    parse_release(&body).map(Some)
}

fn parse_release(body: &str) -> Result<Release, String> {
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("unexpected reply: {e}"))?;
    let tag = v["tag_name"].as_str().ok_or("reply has no tag_name")?;
    let version = Version::parse(tag).ok_or_else(|| format!("unexpected tag {tag}"))?;
    let url = v["html_url"]
        .as_str()
        .filter(|u| u.starts_with("https://github.com/"))
        .ok_or("reply has no release link")?
        .to_owned();
    let notes = v["body"].as_str().unwrap_or_default().trim().to_owned();
    Ok(Release {
        version,
        url,
        notes,
    })
}

fn detect_install() -> InstallKind {
    let exe = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .unwrap_or_default();
    let caskroom = [
        "/opt/homebrew/Caskroom/spacemonger",
        "/usr/local/Caskroom/spacemonger",
    ]
    .iter()
    .any(|p| Path::new(p).is_dir());
    classify(&exe, caskroom)
}

fn classify(exe: &Path, caskroom: bool) -> InstallKind {
    let s = exe.to_string_lossy();
    if caskroom && s.ends_with("/SpaceMonger.app/Contents/MacOS/spacemonger") {
        InstallKind::Homebrew
    } else if exe == Path::new("/usr/bin/spacemonger") {
        InstallKind::Deb
    } else {
        InstallKind::Direct
    }
}

pub const BREW_UPGRADE: &str = "brew upgrade --cask spacemonger";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(Version::parse("v1.2.3"), Some(Version(1, 2, 3)));
        assert_eq!(Version::parse("0.10.0"), Some(Version(0, 10, 0)));
        assert_eq!(Version::parse("1.2"), None);
        assert_eq!(Version::parse("1.2.3.4"), None);
        assert_eq!(Version::parse("1.2.3-rc.1"), None);
        assert!(Version(0, 10, 0) > Version(0, 9, 9));
        assert!(Version(1, 0, 0) > Version(0, 99, 99));
        assert_eq!(Version(1, 2, 3).to_string(), "1.2.3");
        let _ = Version::current();
    }

    #[test]
    fn install_kinds() {
        let app = Path::new("/Applications/SpaceMonger.app/Contents/MacOS/spacemonger");
        assert_eq!(classify(app, true), InstallKind::Homebrew);
        assert_eq!(classify(app, false), InstallKind::Direct);
        let dev = Path::new("/Users/me/src/spacemonger/target/release/spacemonger");
        assert_eq!(classify(dev, true), InstallKind::Direct);
        assert_eq!(
            classify(Path::new("/usr/bin/spacemonger"), false),
            InstallKind::Deb
        );
        assert_eq!(
            classify(Path::new("/home/me/bin/spacemonger"), false),
            InstallKind::Direct
        );
    }

    /// Makes the real request: `cargo test -- --ignored live_check`.
    #[test]
    #[ignore = "network"]
    fn live_check() {
        let r = fetch();
        println!("{r:?}");
        assert!(r.is_ok());
    }

    #[test]
    fn release_reply() {
        let r = parse_release(
            r#"{"tag_name":"v0.2.0","html_url":"https://github.com/fmcglinn/SpaceMonger/releases/tag/v0.2.0","body":"  Notes  "}"#,
        )
        .unwrap();
        assert_eq!(r.version, Version(0, 2, 0));
        assert_eq!(r.notes, "Notes");
        assert!(
            parse_release(r#"{"tag_name":"v0.2.0","html_url":"https://evil.example/"}"#).is_err()
        );
        assert!(
            parse_release(r#"{"tag_name":"nightly","html_url":"https://github.com/x"}"#).is_err()
        );
        assert!(parse_release("not json").is_err());
        let r =
            parse_release(r#"{"tag_name":"1.0.0","html_url":"https://github.com/x","body":null}"#)
                .unwrap();
        assert_eq!(r.notes, "");
    }
}
