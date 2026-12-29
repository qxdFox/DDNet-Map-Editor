#![cfg_attr(
    all(not(debug_assertions), not(feature = "script")),
    windows_subsystem = "windows"
)]

mod app;
mod assets;
mod camera;
mod canvas;
mod coop;
mod panels;
mod render;
#[cfg(feature = "script")]
mod script;
mod widgets;

use eframe::egui;

fn main() -> eframe::Result {
    let path = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_title("DDNet Map Editor")
            .with_inner_size([1280.0, 720.0])
            .with_min_inner_size([800.0, 450.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    #[cfg(feature = "script")]
    if std::env::var_os("DDMAP_NO_VSYNC").is_some() {
        options.wgpu_options.present_mode = eframe::wgpu::PresentMode::AutoNoVsync;
    }
    eframe::run_native(
        app::APP_ID,
        options,
        Box::new(|cc| Ok(Box::new(app::Editor::new(cc, path)))),
    )
}
