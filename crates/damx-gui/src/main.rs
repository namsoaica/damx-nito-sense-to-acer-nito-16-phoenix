mod app;
mod i18n;
mod theme;
mod widgets;
mod worker;

use app::DamxApp;
use damx_common::DAMX_VERSION;
use egui::ViewportBuilder;

fn load_window_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../../../assets/icon.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result {
    let mut viewport = ViewportBuilder::default()
        .with_app_id("damx")
        .with_title(format!("DAMX v{DAMX_VERSION} — Acer Nitro & Predator Control Suite"))
        .with_inner_size([1140.0, 740.0])
        .with_min_inner_size([920.0, 620.0]);

    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "DAMX",
        options,
        Box::new(|cc| Ok(Box::new(DamxApp::new(cc)))),
    )
}
