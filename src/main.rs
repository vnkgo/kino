#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use kino_lib::app::NervCinemaApp;

fn load_app_icon() -> Option<egui::IconData> {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/128x128.png")).ok()
}

fn main() -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Kino")
        .with_decorations(false)
        .with_resizable(true)
        .with_transparent(true)
        .with_inner_size([1360.0, 860.0])
        .with_min_inner_size([960.0, 620.0]);

    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let native_options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        persist_window: false,
        ..Default::default()
    };

    eframe::run_native(
        "Kino",
        native_options,
        Box::new(|cc| Ok(Box::new(NervCinemaApp::new(cc)))),
    )
}
