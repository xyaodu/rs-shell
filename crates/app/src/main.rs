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
mod ui;
mod widgets;

fn report_startup_failure(error: &eframe::Error) {
    let detail = error.to_string();
    let log_path = rs_shell_core::config::default_config_path().with_file_name("startup-error.log");
    let message = format!(
        "rs-shell 启动失败：{detail}\n\n如果在 Windows 云主机或 RDP 远程会话中双击没有反应，通常是系统 OpenGL 不支持 rs-shell 需要的 OpenGL 3.x。\n请使用带 Mesa3D 的云主机兼容包（rs-shell.exe、opengl32.dll、libgallium_wgl.dll、dxil.dll 必须在同一文件夹），或参阅 README / docs/windows-cloud-startup.md。"
    );
    if let Some(dir) = log_path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(
        &log_path,
        format!("{message}\n\n---\n原始错误：{detail}\n"),
    );
    eprintln!("{message}");
    eprintln!("启动错误日志：{}", log_path.display());
    let _ = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("rs-shell 启动失败")
        .set_description(format!(
            "{message}\n\n错误日志：{}",
            log_path.display()
        ))
        .show();
}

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
    let result = eframe::run_native(
        "rs-shell",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    );
    if let Err(error) = &result {
        report_startup_failure(error);
    }
    result
}
