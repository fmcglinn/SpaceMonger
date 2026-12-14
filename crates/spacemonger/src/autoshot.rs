//! Debug aid: with `SPACEMONGER_SCREENSHOT=<file.bmp>` set, save the window as a BMP
//! once the scan has finished, then quit. Used to check rendering without a
//! person at the screen. BMP needs no image crate.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, ColorImage};

pub struct Autoshot {
    path: PathBuf,
    /// Frames drawn since the scan finished; waits a few so layout settles.
    settled: u32,
    requested: bool,
    saved: Arc<AtomicBool>,
}

impl Autoshot {
    pub fn from_env() -> Option<Self> {
        let path = std::env::var_os("SPACEMONGER_SCREENSHOT")?;
        Some(Autoshot {
            path: path.into(),
            settled: 0,
            requested: false,
            saved: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Call once per frame with whether the scan is done.
    pub fn tick(&mut self, ctx: &egui::Context, scan_done: bool) {
        if self.saved.load(Ordering::Acquire) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        ctx.request_repaint();
        if !scan_done {
            return;
        }
        self.settled += 1;
        if self.settled >= 5 && !self.requested {
            self.requested = true;
            let path = self.path.clone();
            let saved = Arc::clone(&self.saved);
            let ctx2 = ctx.clone();
            ctx.request_screenshot(move |img| {
                if let Err(e) = write_bmp(&path, &img) {
                    eprintln!("spacemonger: screenshot {}: {e}", path.display());
                }
                saved.store(true, Ordering::Release);
                ctx2.request_repaint();
            });
        }
    }
}

fn write_bmp(path: &Path, img: &ColorImage) -> std::io::Result<()> {
    let [w, h] = img.resolution();
    let row = w * 4;
    let data_len = row * h;
    let mut out = Vec::with_capacity(54 + data_len);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((54 + data_len) as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(-(h as i32)).to_le_bytes()); // top-down
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0u8; 24]);
    for px in img.pixels() {
        let [r, g, b, a] = px.to_srgba_unmultiplied();
        out.extend_from_slice(&[b, g, r, a]);
    }
    std::fs::write(path, out)
}
