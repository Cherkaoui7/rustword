mod app;
mod collaboration;
mod document;
mod editor;
mod file;
mod fonts;
mod proofing;

use app::RustWordApp;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("RustWord")
            .with_inner_size([1440.0, 920.0])
            .with_min_inner_size([980.0, 680.0]),
        ..Default::default()
    };
    eframe::run_native(
        "RustWord",
        options,
        Box::new(|creation_context| Ok(Box::new(RustWordApp::new(creation_context)))),
    )
}
