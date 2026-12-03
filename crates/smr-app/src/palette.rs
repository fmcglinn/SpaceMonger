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
