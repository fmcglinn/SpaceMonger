//! Drawing the treemap, ported from SpaceMonger 1.4's `MinimalDrawDisplayFolder`.
//!
//! Each box gets a 1px black outline shared with its neighbours, a 1px bevel
//! (bright top/left, dark bottom/right) and a fill. A folder's name sits in
//! its header strip. A file's name is centred, with its size and date
//! underneath when the box is big enough.

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Vec2};
use spacemonger_core::{Category, Kind, Layout, NodeId, SizeMode, Tree, format};

use crate::palette;

/// Font for names inside boxes. The original used 9px "Small Fonts".
pub fn box_font() -> FontId {
    FontId::proportional(10.0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColourMode {
    /// Cycle eight colours by folder depth, as the original did.
    #[default]
    Depth,
    /// Colour files by type; folders stay neutral.
    FileType,
}

/// How to draw this frame.
pub struct Style<'a> {
    /// Selected nodes; each is drawn highlighted.
    pub selected: &'a [NodeId],
    pub mode: SizeMode,
    pub colour: ColourMode,
    /// Depth of the layout root in the tree, so colours don't shift on zoom.
    pub depth_base: u16,
    /// When a filter is active: which nodes match, indexed by node id.
    /// Files that don't match are drawn dimmed.
    pub matches: Option<&'a [bool]>,
}

/// What the pointer did on the treemap this frame.
pub struct Interaction {
    pub response: egui::Response,
    /// Innermost labelled box under the pointer.
    pub hovered: Option<NodeId>,
}

/// Paint `layout` into the space available in `ui`.
pub fn show(ui: &mut egui::Ui, tree: &Tree, layout: &Layout, style: &Style<'_>) -> Interaction {
    let size = ui.available_size();
    let (response, painter) = ui.allocate_painter(size, Sense::click());
    let origin = response.rect.min;
    let area = response.rect;

    painter.rect_filled(area, 0.0, Color32::BLACK);

    let hovered_block = response
        .hover_pos()
        .and_then(|p| layout.hit((p.x - origin.x) as i32, (p.y - origin.y) as i32));
    let hovered = hovered_block.and_then(|i| layout.blocks[i].node);
    // The hovered box and the folders containing it are lit, as with the
    // original's rollover option.
    let mut lit = vec![false; layout.blocks.len()];
    let mut cur = hovered_block;
    while let Some(i) = cur {
        lit[i] = true;
        cur = layout.blocks[i].parent.map(|p| p as usize);
    }

    let font = box_font();
    let line_h = ui.fonts_mut(|f| f.row_height(&font));

    for (i, b) in layout.blocks.iter().enumerate() {
        let r = &b.rect;
        // Draw one pixel wider and taller so neighbours share an outline.
        let (x, y, w, h) = (r.x as f32, r.y as f32, (r.w + 1) as f32, (r.h + 1) as f32);
        let outer = Rect::from_min_size(origin + Vec2::new(x, y), Vec2::new(w, h));
        let clip = outer.intersect(area);
        if !clip.is_positive() {
            continue;
        }
        let p = painter.with_clip_rect(clip);

        let depth = style.depth_base + b.depth;
        let is_selected = b.node.is_some_and(|n| style.selected.contains(&n));
        let mut shades = match (style.colour, b.node) {
            (ColourMode::Depth, _) => palette::by_depth(depth),
            // A filler takes the colour of the largest entry it stands for.
            (ColourMode::FileType, _) if tree.node(b.rep).kind != Kind::Dir => {
                palette::by_category(Category::of_name(tree.name(b.rep)))
            }
            (ColourMode::FileType, _) => palette::folder_neutral(depth),
        };
        let dimmed = match (style.matches, b.node) {
            (None, _) => false,
            (Some(m), Some(n)) => !b.is_dir && !m[n as usize],
            // Fillers stand in for many small entries; they can't be shown as matching.
            (Some(_), None) => true,
        };
        if dimmed {
            shades = palette::dim(shades);
        }
        if is_selected {
            shades = palette::SELECTED;
        } else if lit[i] {
            shades = palette::hovered(shades);
        }

        // Black outline, then bevel and fill inside it.
        p.rect_filled(outer, 0.0, Color32::BLACK);
        if w > 2.0 && h > 2.0 {
            let o = outer.min;
            let at = |dx: f32, dy: f32, dw: f32, dh: f32| {
                Rect::from_min_size(o + Vec2::new(dx, dy), Vec2::new(w - dw, h - dh))
            };
            p.rect_filled(at(1.0, 1.0, 2.0, 2.0), 0.0, shades.bright);
            p.rect_filled(at(2.0, 2.0, 3.0, 3.0), 0.0, shades.dark);
            p.rect_filled(at(2.0, 2.0, 4.0, 4.0), 0.0, shades.normal);
        }

        let Some(node) = b.node else { continue };
        let n = tree.node(node);
        let color = if is_selected {
            Color32::WHITE
        } else if dimmed {
            Color32::from_gray(90)
        } else {
            Color32::BLACK
        };
        let name = n.name.to_string_lossy();

        if b.is_dir {
            p.text(
                outer.min + Vec2::new(3.0, 1.0),
                Align2::LEFT_TOP,
                name,
                font.clone(),
                color,
            );
            continue;
        }

        // Files: name centred; size and date below it when there's room.
        let show_details = r.h >= 36 && r.w >= 48;
        let lines = if show_details { 3.0 } else { 1.0 };
        let top = outer.center().y - lines * line_h / 2.0;
        let put = |text: String, row: f32| {
            let y = top + row * line_h;
            let galley = p.layout_no_wrap(text, font.clone(), color);
            let x = if galley.size().x <= w - 4.0 {
                outer.center().x - galley.size().x / 2.0
            } else {
                outer.min.x + 3.0
            };
            p.galley(Pos2::new(x, y), galley, color);
        };
        put(name.into_owned(), 0.0);
        if show_details {
            put(format::size(n.size.get(style.mode)), 1.0);
            if let Some(t) = n.mtime {
                put(format::datetime(t), 2.0);
            }
        }
    }

    Interaction { response, hovered }
}
