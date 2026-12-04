mod actions;
mod app;
mod autoshot;
mod cli;
mod crash;
mod palette;
mod selection;
mod treemap;
mod update;

use std::process::ExitCode;

/// Used for the settings and crash-report folders.
pub const APP_ID: &str = "spacemonger";
pub const REPO_URL: &str = "https://github.com/fmcglinn/SpaceMonger";
/// The SpaceMonger 1.4 source this port follows.
pub const ORIGINAL_URL: &str = "https://github.com/seanofw/spacemonger1";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--dump") {
        return cli::run(&args);
    }
    let path = match args.as_slice() {
        [] => None,
        [p] if !p.starts_with('-') => Some(std::path::PathBuf::from(p)),
        _ => {
            eprintln!("{}", cli::USAGE);
            return ExitCode::from(2);
        }
    };

    crash::install();
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("SpaceMonger")
        .with_inner_size([1100.0, 750.0])
        .with_min_inner_size([400.0, 300.0]);
    // Taskbar and title-bar icon on Windows and Linux. The macOS bundle has its own.
    if let Ok(icon) =
        eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icon-256.png"))
    {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    match eframe::run_native(
        APP_ID,
        options,
        Box::new(move |cc| Ok(Box::new(app::SpaceMongerApp::new(cc, path)))),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("spacemonger: {e}");
            ExitCode::FAILURE
        }
    }
}
