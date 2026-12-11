//! VBuild, a voxel editor for MagicaVoxel and Teardown.

// No console window behind the editor in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;

use eframe::egui;

fn main() -> eframe::Result {
    let file = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("VBuild")
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([900.0, 600.0])
            .with_maximized(app::start_maximized())
            .with_icon(app::window_icon()),
        depth_buffer: 24,
        multisampling: 4,
        ..Default::default()
    };
    eframe::run_native(
        "VBuild",
        options,
        Box::new(move |cc| Ok(Box::new(app::VBuildApp::new(cc, file)))),
    )
}
