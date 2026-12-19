#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai_panel;
mod app;
mod approval_log;
mod backdrop;
mod credentials;
mod files_panel;
mod i18n;
mod monitor_panel;
mod terminal_view;
mod theme;
mod widgets;

fn main() -> eframe::Result<()> {
    let icon_rgba = image::load_from_memory(include_bytes!("../assets/rs-shell-icon-256.png"))
        .expect("bundled rs-shell icon must be a valid PNG")
        .to_rgba8();
    let (icon_width, icon_height) = icon_rgba.dimensions();
    let icon = eframe::egui::IconData {
        rgba: icon_rgba.into_raw(),
        width: icon_width,
        height: icon_height,
    };
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("rs-shell")
            // The Calm Desk prototype is drawn at 1600×1000. Start at that
            // baseline so the 244px rail, 64px top bar and 1140px page shell
            // land on the prototype's proportions; the window stays resizable.
            .with_inner_size([1600.0, 1000.0])
            .with_min_inner_size([1120.0, 720.0])
            .with_decorations(false)
            .with_resizable(true)
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native(
        "rs-shell",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}
