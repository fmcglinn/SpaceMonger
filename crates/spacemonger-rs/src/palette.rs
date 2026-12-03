//! Box colours, from SpaceMonger 1.4's `BoxColors` table (`FolderView.cpp`).
//!
//! Eight hues cycle with folder depth. Each has a normal, a bright (top/left
//! bevel) and a dark (bottom/right bevel) shade.

use eframe::egui::Color32;

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

const NORMAL: [Color32; 8] = [
    rgb(0xFF, 0x7F, 0x7F),
    rgb(0xFF, 0xBF, 0x7F),
    rgb(0xFF, 0xFF, 0x00),
    rgb(0x7F, 0xFF, 0x7F),
    rgb(0x7F, 0xFF, 0xFF),
    rgb(0xBF, 0xBF, 0xFF),
    rgb(0xBF, 0xBF, 0xBF),
    rgb(0xFF, 0x7F, 0xFF),
];

const BRIGHT: [Color32; 8] = [
    rgb(0xFF, 0xBF, 0xBF),
    rgb(0xFF, 0xDF, 0xBF),
    rgb(0xFF, 0xFF, 0xBF),
    rgb(0xBF, 0xFF, 0xBF),
    rgb(0xDF, 0xFF, 0xFF),
    rgb(0xDF, 0xDF, 0xFF),
    rgb(0xDF, 0xDF, 0xDF),
    rgb(0xFF, 0xBF, 0xFF),
];

const DARK: [Color32; 8] = [
    rgb(0xBF, 0x7F, 0x7F),
    rgb(0xBF, 0x9F, 0x5F),
    rgb(0xBF, 0xBF, 0x3F),
    rgb(0x7F, 0xBF, 0x7F),
    rgb(0x7F, 0xBF, 0xBF),
    rgb(0x9F, 0x9F, 0xFF),
    rgb(0x9F, 0x9F, 0x9F),
    rgb(0xBF, 0x7F, 0xBF),
];

#[derive(Debug, Clone, Copy)]
pub struct Shades {
    pub normal: Color32,
    pub bright: Color32,
    pub dark: Color32,
}

pub fn by_depth(depth: u16) -> Shades {
    let i = (depth & 7) as usize;
    Shades {
        normal: NORMAL[i],
        bright: BRIGHT[i],
        dark: DARK[i],
    }
}

/// Shades for a hovered box: one step lighter, as the original's rollover.
pub fn hovered(s: Shades) -> Shades {
    Shades {
        normal: s.bright,
        bright: Color32::WHITE,
        dark: s.normal,
    }
}

pub const SELECTED: Shades = Shades {
    normal: Color32::BLACK,
    bright: Color32::BLACK,
    dark: Color32::BLACK,
};

fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// Normal/bright/dark from one base colour, matching the original's bevel.
fn shades_of(c: Color32) -> Shades {
    Shades {
        normal: c,
        bright: lerp(c, Color32::WHITE, 0.5),
        dark: lerp(c, Color32::BLACK, 0.25),
    }
}

/// One colour per category, light enough for black text.
pub fn category_colour(c: spacemonger_core::Category) -> Color32 {
    use spacemonger_core::Category::*;
    match c {
        Video => rgb(0xFF, 0x80, 0x80),
        Audio => rgb(0xFF, 0xB0, 0x60),
        Image => rgb(0xFF, 0xE0, 0x50),
        Archive => rgb(0xB8, 0x98, 0xFF),
        DiskImage => rgb(0xFF, 0x80, 0xD8),
        Document => rgb(0x80, 0xC8, 0xFF),
        Code => rgb(0x90, 0xE8, 0x90),
        Executable => rgb(0x60, 0xE0, 0xD0),
        Data => rgb(0xD8, 0xB8, 0x88),
        Other => rgb(0xC8, 0xC8, 0xC8),
    }
}

pub fn by_category(c: spacemonger_core::Category) -> Shades {
    shades_of(category_colour(c))
}

/// Folders in file-type mode: alternating light greys so files stand out.
pub fn folder_neutral(depth: u16) -> Shades {
    shades_of(if depth.is_multiple_of(2) {
        Color32::from_gray(0xE4)
    } else {
        Color32::from_gray(0xCC)
    })
}

/// Push a box toward dark grey, for entries a filter doesn't match.
pub fn dim(s: Shades) -> Shades {
    let g = Color32::from_gray(0x40);
    Shades {
        normal: lerp(s.normal, g, 0.75),
        bright: lerp(s.bright, g, 0.75),
        dark: lerp(s.dark, g, 0.75),
    }
}
