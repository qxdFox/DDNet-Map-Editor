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
mod console;
mod coop;
mod debug_info;
mod documents;
mod draw_tools;
mod edge_marks;
mod effects;
mod entities;
mod envelope_panel;
mod envelopes;
mod explanations;
mod freeze_bar;
mod grid;
mod held_button;
mod held_mouse;
mod history;
mod images;
mod ingame;
mod items;
mod key_store;
mod keybinds;
mod keys;
mod layer_list;
mod list_search;
mod map_check;
mod map_sizes;
mod more_settings;
mod motion;
mod mouse_cursor;
mod name_picture;
mod name_plate;
mod numbers;
mod pace;
mod panels;
mod paths;
mod picks;
mod pipette;
mod play;
mod play_settings;
mod player_assets;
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
mod tile_numbers;
mod tools;
mod watched;
mod wavpack;
mod widgets;

use eframe::egui;
use winit::event_loop::EventLoop;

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
    #[cfg(feature = "script")]
    script::place_window(&mut options.viewport);
    // Steady frames without waiting for the monitor, see pace.rs.
    options.wgpu_options.present_mode = eframe::wgpu::PresentMode::AutoNoVsync;
    let event_loop = EventLoop::with_user_event().build()?;
    pace::set_window(event_loop.create_proxy());
    let queue = keys::Queue::default();
    let editor_queue = queue.clone();
    let inner = eframe::create_native(
        app::APP_ID,
        options,
        Box::new(|cc| Ok(Box::new(app::Editor::new(cc, paths, editor_queue)))),
        &event_loop,
    );
    event_loop.run_app(&mut keys::Listener {
        inner,
        queue,
        limit: Default::default(),
    })?;
    Ok(())
}
