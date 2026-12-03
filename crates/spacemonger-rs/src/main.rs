mod actions;
mod app;
mod autoshot;
mod cli;
mod palette;
mod treemap;

use std::process::ExitCode;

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

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("SpaceMonger-rs")
            .with_inner_size([1100.0, 750.0])
            .with_min_inner_size([400.0, 300.0]),
        ..Default::default()
    };
    match eframe::run_native(
        "spacemonger-rs",
        options,
        Box::new(move |cc| Ok(Box::new(app::SpaceMongerApp::new(cc, path)))),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("spacemonger-rs: {e}");
            ExitCode::FAILURE
        }
    }
}
