//! Desktop app entry point. 100% Rust: eframe/egui on wgpu for the chrome,
//! pm-render for the pages.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod canvas;
mod theme;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Page maker")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([960.0, 600.0])
            .with_active(true)
            .with_visible(true),
        ..Default::default()
    };
    eframe::run_native(
        "Page maker",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}
