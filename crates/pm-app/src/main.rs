//! Desktop app entry point. 100% Rust: eframe/egui on wgpu for the chrome,
//! pm-render for the pages.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod canvas;
mod caret;
mod inspector;
mod manuscript_ui;
mod panels;
mod pdf;
mod settings;
mod theme;
mod widgets;

#[cfg(test)]
mod ui_tests;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Page maker")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([1024.0, 640.0])
            .with_drag_and_drop(true)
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
