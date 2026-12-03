//! Drawing the treemap, ported from SpaceMonger 1.4's `MinimalDrawDisplayFolder`.
//!
//! Each box gets a 1px black outline shared with its neighbours, a 1px bevel
//! (bright top/left, dark bottom/right) and a fill. A folder's name sits in
//! its header strip. A file's name is centred, with its size and date
//! underneath when the box is big enough.

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Vec2};
use smr_core::{Layout, NodeId, SizeMode, Tree, format};

use crate::palette::{self, Shades};

/// Font for names inside boxes. The original used 9px "Small Fonts".
pub fn box_font() -> FontId {
    FontId::proportional(10.0)
}

/// What the pointer did on the treemap this frame.
pub struct Interaction {
    pub response: egui::Response,
    /// Innermost labelled box under the pointer.
    pub hovered: Option<NodeId>,
}

/// Paint `layout` into the space available in `ui`.
///
/// The layout must have been computed for `area_size(ui)`.
pub fn show(
    ui: &mut egui::Ui,
    tree: &Tree,
    layout: &Layout,
    selected: Option<NodeId>,
    mode: SizeMode,
) -> Interaction {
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
    let text_color = Color32::BLACK;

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

        let is_selected = b.node.is_some() && b.node == selected;
        let base = palette::by_depth(b.depth);
        let shades: Shades = if is_selected {
            palette::SELECTED
        } else if lit[i] {
            palette::hovered(base)
        } else {
            base
        };

        // Black outline, then bevel and fill inside it.
        p.rect_filled(outer, 0.0, Color32::BLACK);
        if w > 2.0 && h > 2.0 {
            let o = outer.min;
            p.rect_filled(
                Rect::from_min_size(o + Vec2::new(1.0, 1.0), Vec2::new(w - 2.0, h - 2.0)),
                0.0,
                shades.bright,
            );
            p.rect_filled(
                Rect::from_min_size(o + Vec2::new(2.0, 2.0), Vec2::new(w - 3.0, h - 3.0)),
                0.0,
                shades.dark,
            );
            p.rect_filled(
                Rect::from_min_size(o + Vec2::new(2.0, 2.0), Vec2::new(w - 4.0, h - 4.0)),
                0.0,
                shades.normal,
            );
        }

        let Some(node) = b.node else { continue };
        let n = tree.node(node);
        let color = if is_selected {
            Color32::WHITE
        } else {
            text_color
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
        let fits_x = |text: &str| {
            let tw = ui.fonts_mut(|f| {
                f.layout_no_wrap(text.to_owned(), font.clone(), color)
                    .size()
                    .x
            });
            tw <= w - 4.0
        };
        let put = |text: String, row: f32| {
            let y = top + row * line_h;
            if fits_x(&text) {
                p.text(
                    Pos2::new(outer.center().x, y),
                    Align2::CENTER_TOP,
                    text,
                    font.clone(),
                    color,
                );
            } else {
                p.text(
                    Pos2::new(outer.min.x + 3.0, y),
                    Align2::LEFT_TOP,
                    text,
                    font.clone(),
                    color,
                );
            }
        };
        put(name.into_owned(), 0.0);
        if show_details {
            put(format::size(n.size.get(mode)), 1.0);
            if let Some(t) = n.mtime {
                put(format::datetime(t), 2.0);
            }
        }
    }

    Interaction { response, hovered }
}
