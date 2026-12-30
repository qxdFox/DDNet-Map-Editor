#![cfg_attr(
    all(not(debug_assertions), not(feature = "script")),
    windows_subsystem = "windows"
)]

mod app;
mod assets;
mod audio;
mod automap;
mod autosaves;
mod camera;
mod canvas;
mod color_picker;
mod coop;
mod debug_info;
mod documents;
mod effects;
mod entities;
mod envelope_panel;
mod envelopes;
mod explanations;
mod held_button;
mod held_mouse;
mod history;
mod images;
mod ingame;
mod items;
mod keybinds;
mod layer_list;
mod list_search;
mod map_check;
mod map_sizes;
mod more_settings;
mod numbers;
mod pace;
mod panels;
mod paths;
mod picks;
mod pipette;
mod play;
mod prompt;
mod proof;
mod quad_tools;
mod quads;
mod render;
#[cfg(feature = "script")]
mod script;
mod server_settings;
mod settings;
mod smooth;
mod sounds;
mod sources;
mod tee;
mod text_mode;
mod tools;
mod widgets;

use eframe::egui;

fn main() -> eframe::Result {
    let paths = std::env::args_os().skip(1).map(Into::into).collect();
    let mut options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_title("DDNet Map Editor")
            .with_inner_size([1280.0, 720.0])
            .with_min_inner_size([800.0, 450.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    // Steady frames without waiting for the monitor, see pace.rs.
    options.wgpu_options.present_mode = eframe::wgpu::PresentMode::AutoNoVsync;
    eframe::run_native(
        app::APP_ID,
        options,
        Box::new(|cc| Ok(Box::new(app::Editor::new(cc, paths)))),
    )
}
