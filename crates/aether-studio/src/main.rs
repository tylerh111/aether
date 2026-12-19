//! `aether-studio [spec-file]`: opens the flowgraph editor, optionally on a
//! JSON, TOML, or XML spec file.

use aether_studio::{AetherApp, Document};

fn main() -> eframe::Result {
    let mut args = std::env::args().skip(1);
    let first = args.next();
    if matches!(first.as_deref(), Some("-h" | "--help")) {
        println!(
            "usage: aether-studio [SPEC_FILE]\n       aether-studio --catalog   print the block catalog as JSON"
        );
        return Ok(());
    }
    if first.as_deref() == Some("--catalog") {
        println!("{}", aether::catalog::to_json());
        return Ok(());
    }

    let mut app = AetherApp::new(Document::new());
    if let Some(path) = first {
        app.open_path(path.into());
    }

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([640.0, 400.0])
            .with_title("Aether"),
        ..Default::default()
    };
    eframe::run_native("Aether", options, Box::new(|_cc| Ok(Box::new(app))))
}
