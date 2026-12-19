use eframe::egui::{self, Color32, FontFamily, FontId};
use rs_shell_core::config::{TerminalFont, ThemeMode, UiFont, UiSettings};
use std::cell::Cell;
use std::collections::HashSet;
use std::sync::OnceLock;

// ---------------------------------------------------------------------------
// Palettes
// ---------------------------------------------------------------------------

/// A complete, high-contrast colour system. Two curated palettes live in this
/// file; the rest of the UI only talks to the accessor functions below.
/// This keeps light mode and background-image translucency consistent across
/// every widget without scattering `if light { .. }` branches everywhere.
#[derive(Clone, Copy)]
struct Palette {
    bg: Color32,
    panel: Color32,
    panel_alt: Color32,
    panel3: Color32,
    input_bg: Color32,
    title_bg: Color32,
    tab_bg: Color32,
    border: Color32,
    soft: Color32,
    modal_bg: Color32,
    text: Color32,
    text_dim: Color32,
    text_soft: Color32,
    muted: Color32,
    faint: Color32,
    accent: Color32,
    accent_bright: Color32,
    accent_dark: Color32,
    accent_dim: Color32,
    accent_text: Color32,
    warn: Color32,
    danger: Color32,
    ok: Color32,
    blue: Color32,
    cyan: Color32,
    selection: Color32,
    hover_bg: Color32,
    overlay: Color32,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

const DARK: Palette = Palette {
    // shadcn / tauri-ui dark: neutral zinc surfaces, a near-white primary,
    // and restrained semantic colour used only for state. Values follow the
    // oklch tokens in tauri-ui's docs app, mapped to sRGB for egui.
    bg: rgb(10, 10, 10),
    panel: rgb(23, 23, 23),
    panel_alt: rgb(23, 23, 23),
    panel3: rgb(17, 17, 17),
    input_bg: rgb(17, 17, 17),
    title_bg: rgb(10, 10, 10),
    tab_bg: rgb(23, 23, 23),
    border: rgb(39, 39, 42),
    soft: rgb(38, 38, 38),
    modal_bg: rgb(23, 23, 23),
    text: rgb(250, 250, 250),
    text_dim: rgb(229, 229, 229),
    text_soft: rgb(212, 212, 212),
    muted: rgb(163, 163, 163),
    faint: rgb(115, 115, 115),
    accent: rgb(229, 229, 229),
    accent_bright: rgb(229, 229, 229),
    accent_dark: rgb(212, 212, 212),
    accent_dim: rgb(64, 64, 64),
    accent_text: rgb(250, 250, 250),
    warn: rgb(251, 191, 36),
    danger: rgb(248, 113, 113),
    ok: rgb(74, 222, 128),
    blue: rgb(96, 165, 250),
    cyan: rgb(34, 211, 238),
    selection: rgb(39, 39, 42),
    hover_bg: rgb(39, 39, 42),
    overlay: Color32::from_rgba_premultiplied(0, 0, 0, 196),
};

const LIGHT: Palette = Palette {
    // shadcn / tauri-ui light: white canvas, neutral sidebar and low-chroma
    // borders, near-black primary. Readability beats decoration.
    bg: rgb(255, 255, 255),
    panel: rgb(255, 255, 255),
    panel_alt: rgb(250, 250, 250),
    panel3: rgb(247, 247, 247),
    input_bg: rgb(255, 255, 255),
    title_bg: rgb(255, 255, 255),
    tab_bg: rgb(245, 245, 245),
    border: rgb(229, 229, 229),
    soft: rgb(245, 245, 245),
    modal_bg: rgb(255, 255, 255),
    text: rgb(10, 10, 10),
    text_dim: rgb(23, 23, 23),
    text_soft: rgb(38, 38, 38),
    muted: rgb(115, 115, 115),
    faint: rgb(163, 163, 163),
    accent: rgb(23, 23, 23),
    accent_bright: rgb(23, 23, 23),
    accent_dark: rgb(10, 10, 10),
    accent_dim: rgb(212, 212, 212),
    accent_text: rgb(23, 23, 23),
    warn: rgb(180, 83, 9),
    danger: rgb(220, 38, 38),
    ok: rgb(21, 128, 61),
    blue: rgb(37, 99, 235),
    cyan: rgb(8, 145, 178),
    selection: rgb(244, 244, 245),
    hover_bg: rgb(244, 244, 245),
    overlay: Color32::from_rgba_premultiplied(0, 0, 0, 96),
};

#[derive(Clone, Copy)]
struct ThemeState {
    palette: Palette,
    light: bool,
    /// When a background image is active the large surfaces become
    /// translucent so the wallpaper shows through, while text and controls
    /// keep full contrast.
    backdrop: bool,
}

thread_local! {
    static STATE: Cell<ThemeState> = const { Cell::new(ThemeState {
        palette: DARK,
        light: false,
        backdrop: false,
    }) };
}

pub fn set_palette(mode: ThemeMode, backdrop: bool) {
    STATE.with(|state| {
        let light = matches!(mode, ThemeMode::Light);
        state.set(ThemeState {
            palette: if light { LIGHT } else { DARK },
            light,
            backdrop,
        });
    });
}

pub fn is_light() -> bool {
    STATE.with(|state| state.get().light)
}

/// Draw a small region with the Calm Desk Night palette regardless of the
/// active light/dark mode. Used for terminal chrome that sits on the dark
/// terminal surface while the rest of the app is in Light mode.
pub fn with_dark_palette<R>(f: impl FnOnce() -> R) -> R {
    let previous = STATE.with(|state| state.get());
    STATE.with(|state| {
        state.set(ThemeState {
            palette: DARK,
            light: false,
            backdrop: false,
        })
    });
    let result = f();
    STATE.with(|state| state.set(previous));
    result
}

fn current() -> ThemeState {
    STATE.with(|state| state.get())
}

/// Translucent surface when a wallpaper is visible behind the workspace.
fn surface(color: impl FnOnce(&Palette) -> Color32, alpha: u8) -> Color32 {
    let state = current();
    let color = color(&state.palette);
    if state.backdrop {
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
    } else {
        color
    }
}

pub fn bg() -> Color32 {
    surface(|p| p.bg, 172)
}

// The Calm Desk prototype uses the deep terminal as the visual anchor on the
// warm paper workspace. Keep the terminal palette dark in light mode (and the
// existing dark terminal in dark mode) instead of letting the UI theme wash
// the terminal out to paper white.
pub fn terminal_bg() -> Color32 {
    // Opaque in both themes, including when a wallpaper is active.
    rgb(9, 9, 11)
}

pub fn terminal_fg() -> Color32 {
    rgb(250, 250, 250)
}

pub fn terminal_selection() -> Color32 {
    rgb(63, 63, 70)
}

pub fn terminal_cursor() -> Color32 {
    rgb(250, 250, 250)
}

/// Fully opaque base colour used underneath the optional background image.
pub fn canvas() -> Color32 {
    current().palette.bg
}
pub fn panel() -> Color32 {
    surface(|p| p.panel, 218)
}
pub fn panel_alt() -> Color32 {
    surface(|p| p.panel_alt, 224)
}
pub fn panel3() -> Color32 {
    surface(|p| p.panel3, 214)
}
pub fn input_bg() -> Color32 {
    surface(|p| p.input_bg, 220)
}
pub fn title_bg() -> Color32 {
    surface(|p| p.title_bg, 196)
}
pub fn tab_bg() -> Color32 {
    surface(|p| p.tab_bg, 190)
}
pub fn border() -> Color32 {
    current().palette.border
}
pub fn soft() -> Color32 {
    current().palette.soft
}
pub fn modal_bg() -> Color32 {
    surface(|p| p.modal_bg, 248)
}
pub fn text() -> Color32 {
    current().palette.text
}
pub fn text_dim() -> Color32 {
    current().palette.text_dim
}
pub fn text_soft() -> Color32 {
    current().palette.text_soft
}
pub fn muted() -> Color32 {
    current().palette.muted
}
pub fn faint() -> Color32 {
    current().palette.faint
}
pub fn accent() -> Color32 {
    current().palette.accent
}
pub fn accent_bright() -> Color32 {
    current().palette.accent_bright
}
pub fn accent_dark() -> Color32 {
    current().palette.accent_dark
}
pub fn accent_dim() -> Color32 {
    current().palette.accent_dim
}
pub fn accent_text() -> Color32 {
    current().palette.accent_text
}
/// Foreground colour used on top of a filled accent button.
pub fn on_accent() -> Color32 {
    if is_light() {
        rgb(250, 250, 250)
    } else {
        rgb(10, 10, 10)
    }
}
pub fn warn() -> Color32 {
    current().palette.warn
}
pub fn danger() -> Color32 {
    current().palette.danger
}
pub fn ok() -> Color32 {
    current().palette.ok
}
pub fn blue() -> Color32 {
    current().palette.blue
}
pub fn cyan() -> Color32 {
    current().palette.cyan
}
pub fn selection() -> Color32 {
    current().palette.selection
}
pub fn hover_bg() -> Color32 {
    surface(|p| p.hover_bg, 206)
}
pub fn overlay() -> Color32 {
    current().palette.overlay
}

pub fn alpha(color: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a)
}

// ---------------------------------------------------------------------------
// Typography
// ---------------------------------------------------------------------------

/// Font family used for prominent headings (bold Latin + bold CJK).
pub fn heading_family() -> FontFamily {
    FontFamily::Name("heading".into())
}

pub fn heading_font(size: f32) -> FontId {
    FontId::new(size, heading_family())
}

/// Proportional font used by ordinary labels.
pub fn body_font(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn mono_font(size: f32) -> FontId {
    FontId::monospace(size)
}

fn load_font(
    fonts: &mut egui::FontDefinitions,
    loaded: &mut HashSet<String>,
    name: &str,
    path: &str,
    index: u32,
) -> bool {
    match std::fs::read(path) {
        Ok(bytes) => {
            let mut data = egui::FontData::from_owned(bytes);
            data.index = index;
            fonts.font_data.insert(name.to_owned(), data);
            loaded.insert(name.to_owned());
            true
        }
        Err(_) => false,
    }
}

fn load_first(
    fonts: &mut egui::FontDefinitions,
    loaded: &mut HashSet<String>,
    name: &str,
    paths: &[&str],
    index: u32,
) -> bool {
    for path in paths {
        if load_font(fonts, loaded, name, path, index) {
            return true;
        }
    }
    false
}

/// Like [`load_first`], but each candidate path carries its own collection
/// index so a TTC face can be selected per-path (macOS ships several fonts as
/// TTC collections).
#[cfg(target_os = "macos")]
fn load_first_indexed(
    fonts: &mut egui::FontDefinitions,
    loaded: &mut HashSet<String>,
    name: &str,
    candidates: &[(&str, u32)],
) -> bool {
    for (path, index) in candidates {
        if load_font(fonts, loaded, name, path, *index) {
            return true;
        }
    }
    false
}

/// Load the built-in Windows fonts and select the user's preferred UI and
/// terminal families. Called at start-up and whenever the settings change.
pub fn install_fonts(ctx: &egui::Context, ui_font: UiFont, terminal_font: TerminalFont) {
    let mut fonts = egui::FontDefinitions::default();
    let mut loaded = HashSet::new();
    #[cfg(target_os = "windows")]
    {
    load_first(
        &mut fonts,
        &mut loaded,
        "segoe",
        &["C:/Windows/Fonts/segoeui.ttf"],
        0,
    );
    load_first(
        &mut fonts,
        &mut loaded,
        "segoe-bold",
        &["C:/Windows/Fonts/seguisb.ttf"],
        0,
    );
    load_first(
        &mut fonts,
        &mut loaded,
        "deng",
        &["C:/Windows/Fonts/Deng.ttf"],
        0,
    );
    load_first(
        &mut fonts,
        &mut loaded,
        "deng-bold",
        &["C:/Windows/Fonts/Dengb.ttf"],
        0,
    );
    load_first(
        &mut fonts,
        &mut loaded,
        "yahei",
        &["C:/Windows/Fonts/msyh.ttc"],
        0,
    );
    load_first(
        &mut fonts,
        &mut loaded,
        "yahei-bold",
        &["C:/Windows/Fonts/msyhbd.ttc"],
        0,
    );
    load_first(
        &mut fonts,
        &mut loaded,
        "consolas",
        &["C:/Windows/Fonts/consola.ttf"],
        0,
    );
    load_first(
        &mut fonts,
        &mut loaded,
        "consolas-bold",
        &["C:/Windows/Fonts/consolab.ttf"],
        0,
    );
    load_first(
        &mut fonts,
        &mut loaded,
        "cascadia",
        &[
            "C:/Windows/Fonts/CascadiaMono.ttf",
            "C:/Windows/Fonts/CascadiaCode.ttf",
        ],
        0,
    );
    load_first(
        &mut fonts,
        &mut loaded,
        "cascadia-bold",
        &["C:/Windows/Fonts/CascadiaMono-Bold.ttf"],
        0,
    );
    load_first(
        &mut fonts,
        &mut loaded,
        "courier",
        &["C:/Windows/Fonts/cour.ttf"],
        0,
    );
    load_first(
        &mut fonts,
        &mut loaded,
        "courier-bold",
        &["C:/Windows/Fonts/courbd.ttf"],
        0,
    );
    load_first(
        &mut fonts,
        &mut loaded,
        "lucida",
        &["C:/Windows/Fonts/lucon.ttf"],
        0,
    );
    // Older Windows installs may only ship SimHei as a plain TTF.
    if !loaded.contains("deng") {
        load_first(
            &mut fonts,
            &mut loaded,
            "deng",
            &["C:/Windows/Fonts/simhei.ttf"],
            0,
        );
    }
    }
    #[cfg(target_os = "macos")]
    {
        // Map macOS system fonts onto the same logical names used by the
        // family-selection logic below, so that logic stays platform-neutral.
        // PingFang covers CJK (no tofu boxes); Menlo is the system monospace.
        // `load_first_indexed` picks a TTC face per candidate path.
        load_first_indexed(
            &mut fonts,
            &mut loaded,
            "segoe",
            &[
                ("/System/Library/Fonts/PingFang.ttc", 0),
                ("/System/Library/Fonts/Supplemental/Arial Unicode.ttf", 0),
            ],
        );
        load_first_indexed(
            &mut fonts,
            &mut loaded,
            "segoe-bold",
            &[
                ("/System/Library/Fonts/PingFang.ttc", 2),
                ("/System/Library/Fonts/PingFang.ttc", 1),
                ("/System/Library/Fonts/PingFang.ttc", 0),
            ],
        );
        load_first_indexed(
            &mut fonts,
            &mut loaded,
            "deng",
            &[("/System/Library/Fonts/PingFang.ttc", 0)],
        );
        load_first_indexed(
            &mut fonts,
            &mut loaded,
            "deng-bold",
            &[
                ("/System/Library/Fonts/PingFang.ttc", 2),
                ("/System/Library/Fonts/PingFang.ttc", 0),
            ],
        );
        load_first_indexed(
            &mut fonts,
            &mut loaded,
            "yahei",
            &[("/System/Library/Fonts/PingFang.ttc", 0)],
        );
        load_first_indexed(
            &mut fonts,
            &mut loaded,
            "yahei-bold",
            &[
                ("/System/Library/Fonts/PingFang.ttc", 2),
                ("/System/Library/Fonts/PingFang.ttc", 0),
            ],
        );
        load_first_indexed(
            &mut fonts,
            &mut loaded,
            "consolas",
            &[("/System/Library/Fonts/Menlo.ttc", 0)],
        );
        load_first_indexed(
            &mut fonts,
            &mut loaded,
            "consolas-bold",
            &[("/System/Library/Fonts/Menlo.ttc", 1)],
        );
        load_first_indexed(
            &mut fonts,
            &mut loaded,
            "cascadia",
            &[("/System/Library/Fonts/Menlo.ttc", 0)],
        );
        load_first_indexed(
            &mut fonts,
            &mut loaded,
            "cascadia-bold",
            &[("/System/Library/Fonts/Menlo.ttc", 1)],
        );
        load_first_indexed(
            &mut fonts,
            &mut loaded,
            "courier",
            &[
                ("/System/Library/Fonts/Supplemental/Courier New.ttf", 0),
                ("/System/Library/Fonts/Menlo.ttc", 0),
            ],
        );
        load_first_indexed(
            &mut fonts,
            &mut loaded,
            "courier-bold",
            &[
                ("/System/Library/Fonts/Supplemental/Courier New Bold.ttf", 0),
                ("/System/Library/Fonts/Menlo.ttc", 1),
            ],
        );
        load_first_indexed(
            &mut fonts,
            &mut loaded,
            "lucida",
            &[("/System/Library/Fonts/Menlo.ttc", 0)],
        );
    }

    // UI family order.
    let ui_primary: Vec<&str> = match ui_font {
        UiFont::System => vec!["segoe", "deng"],
        UiFont::DengXian => vec!["deng", "segoe"],
        UiFont::MicrosoftYaHei => vec!["yahei", "segoe", "deng"],
    };
    let ui_bold_primary: Vec<&str> = match ui_font {
        UiFont::System => vec!["segoe-bold", "deng-bold", "segoe", "deng"],
        UiFont::DengXian => vec!["deng-bold", "deng", "segoe-bold", "segoe"],
        UiFont::MicrosoftYaHei => vec!["yahei-bold", "deng-bold", "segoe-bold", "yahei"],
    };
    let mut proportional: Vec<String> = Vec::new();
    for name in ui_primary {
        if loaded.contains(name) && !proportional.contains(&name.to_string()) {
            proportional.push(name.to_string());
        }
    }
    let existing_proportional: Vec<String> = fonts
        .families
        .get(&FontFamily::Proportional)
        .map(|existing| {
            existing
                .iter()
                .filter(|name| !proportional.contains(name))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    proportional.extend(existing_proportional);
    if !proportional.is_empty() {
        fonts
            .families
            .insert(FontFamily::Proportional, proportional.clone());
    }

    // Terminal / code family order.
    let (mono_primary, mono_bold_primary) = match terminal_font {
        TerminalFont::Consolas => ("consolas", Some("consolas-bold")),
        TerminalFont::CascadiaMono => ("cascadia", Some("cascadia-bold")),
        TerminalFont::CourierNew => ("courier", Some("courier-bold")),
        TerminalFont::LucidaConsole => ("lucida", None),
    };
    let chosen_mono = if loaded.contains(mono_primary) {
        mono_primary
    } else {
        "consolas"
    };
    let mut monospace: Vec<String> = Vec::new();
    if loaded.contains(chosen_mono) {
        monospace.push(chosen_mono.to_string());
    }
    for name in ["deng", "segoe", "consolas"] {
        if loaded.contains(name) && !monospace.contains(&name.to_string()) {
            monospace.push(name.to_string());
        }
    }
    if let Some(existing) = fonts.families.get(&FontFamily::Monospace) {
        for family in existing {
            if !monospace.contains(family) {
                monospace.push(family.clone());
            }
        }
    }
    if !monospace.is_empty() {
        fonts.families.insert(FontFamily::Monospace, monospace);
    }

    let mut heading: Vec<String> = Vec::new();
    for name in ui_bold_primary {
        if loaded.contains(name) && !heading.contains(&name.to_string()) {
            heading.push(name.to_string());
        }
    }
    if heading.is_empty() {
        heading = proportional;
    }
    fonts
        .families
        .insert(FontFamily::Name("heading".into()), heading);

    // A named monospace family with bold fallback for code headers.
    let chosen_bold = mono_bold_primary
        .filter(|name| loaded.contains(*name))
        .unwrap_or("consolas-bold");
    if loaded.contains(chosen_bold) {
        let mut mono_bold = vec![chosen_bold.to_string()];
        for family in fonts
            .families
            .get(&FontFamily::Monospace)
            .into_iter()
            .flatten()
        {
            if !mono_bold.contains(family) {
                mono_bold.push(family.clone());
            }
        }
        fonts
            .families
            .insert(FontFamily::Name("mono-bold".into()), mono_bold);
    }

    ctx.set_fonts(fonts);
}

// ---------------------------------------------------------------------------
// egui visuals & text styles
// ---------------------------------------------------------------------------

pub fn apply(ctx: &egui::Context, ui: &UiSettings) {
    let light = matches!(ui.theme, ThemeMode::Light);
    set_palette(ui.theme, ui.active_background().is_some());
    ctx.set_theme(if light {
        egui::ThemePreference::Light
    } else {
        egui::ThemePreference::Dark
    });
    // One global scale keeps every custom-painted widget in proportion.
    let zoom = (ui.ui_font_size / 12.5).clamp(0.82, 1.4);
    ctx.set_zoom_factor(zoom);

    let mut visuals = if light {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    visuals.dark_mode = !light;
    visuals.panel_fill = panel();
    visuals.window_fill = modal_bg();
    visuals.extreme_bg_color = input_bg();
    visuals.faint_bg_color = panel_alt();
    visuals.override_text_color = Some(text());
    // Text selection needs real contrast; `selection()` is a quiet row hover
    // fill, so keep a separate blue highlight for editable text.
    visuals.selection.bg_fill = if light {
        Color32::from_rgb(191, 219, 254)
    } else {
        Color32::from_rgb(30, 64, 175)
    };
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, blue());
    visuals.hyperlink_color = accent();
    visuals.window_stroke = egui::Stroke::new(1.0_f32, border());
    visuals.window_rounding = egui::Rounding::same(12.0);
    visuals.menu_rounding = egui::Rounding::same(8.0);
    visuals.widgets.noninteractive.bg_fill = panel();
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, soft());
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, text());
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(6.0);
    visuals.widgets.inactive.bg_fill = panel_alt();
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, border());
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, text());
    visuals.widgets.inactive.rounding = egui::Rounding::same(6.0);
    visuals.widgets.hovered.bg_fill = hover_bg();
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, accent_dim());
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, text());
    visuals.widgets.hovered.rounding = egui::Rounding::same(6.0);
    visuals.widgets.active.bg_fill = selection();
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, accent());
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, text());
    visuals.widgets.active.rounding = egui::Rounding::same(6.0);
    visuals.widgets.open.bg_fill = hover_bg();
    visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0_f32, border());
    visuals.widgets.open.rounding = egui::Rounding::same(6.0);
    let shadow_alpha = if light { 54 } else { 145 };
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: egui::vec2(0.0, 6.0),
        blur: 20.0,
        spread: 0.0,
        color: Color32::from_black_alpha(shadow_alpha),
    };
    visuals.window_shadow = egui::epaint::Shadow {
        offset: egui::vec2(0.0, 12.0),
        blur: 40.0,
        spread: 0.0,
        color: Color32::from_black_alpha(shadow_alpha + 10),
    };
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.menu_margin = egui::Margin::same(7.0);
    style.spacing.window_margin = egui::Margin::same(10.0);
    style.spacing.interact_size = egui::vec2(36.0, 24.0);
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::new(ui.ui_font_size + 4.5, heading_family()),
    );
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::proportional(ui.ui_font_size + 0.5),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::proportional((ui.ui_font_size - 0.5).max(10.0)),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::proportional((ui.ui_font_size - 1.5).max(9.0)),
    );
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        egui::FontId::monospace(ui.font_size),
    );
    ctx.set_style(style);
}

// ---------------------------------------------------------------------------
// Terminal colours
// ---------------------------------------------------------------------------

const DARK_BASE16: [Color32; 16] = [
    rgb(26, 27, 38),
    rgb(247, 118, 142),
    rgb(158, 206, 106),
    rgb(224, 175, 104),
    rgb(122, 162, 247),
    rgb(187, 154, 247),
    rgb(125, 207, 255),
    rgb(169, 177, 214),
    rgb(65, 72, 104),
    rgb(255, 137, 160),
    rgb(185, 242, 124),
    rgb(255, 200, 120),
    rgb(150, 190, 255),
    rgb(210, 180, 255),
    rgb(160, 230, 255),
    rgb(210, 218, 240),
];

/// Darker ANSI colours used on paper-white terminal backgrounds.
#[allow(dead_code)]
const LIGHT_BASE16: [Color32; 16] = [
    rgb(30, 35, 43),
    rgb(183, 60, 82),
    rgb(62, 129, 80),
    rgb(154, 104, 30),
    rgb(55, 103, 168),
    rgb(128, 85, 159),
    rgb(40, 119, 137),
    rgb(102, 113, 128),
    rgb(112, 124, 141),
    rgb(205, 75, 95),
    rgb(77, 147, 94),
    rgb(176, 122, 43),
    rgb(74, 121, 189),
    rgb(151, 104, 180),
    rgb(48, 141, 160),
    rgb(173, 183, 198),
];

fn palette() -> &'static [Color32; 256] {
    static PALETTE: OnceLock<[Color32; 256]> = OnceLock::new();
    PALETTE.get_or_init(|| {
        let mut colors = [Color32::BLACK; 256];
        colors[..16].copy_from_slice(&DARK_BASE16);
        let levels = [0u8, 95, 135, 175, 215, 255];
        for (i, &r) in levels.iter().enumerate() {
            for (j, &g) in levels.iter().enumerate() {
                for (k, &b) in levels.iter().enumerate() {
                    colors[16 + i * 36 + j * 6 + k] = Color32::from_rgb(r, g, b);
                }
            }
        }
        for i in 0..24u8 {
            let v = 8 + i * 10;
            colors[232 + i as usize] = Color32::from_rgb(v, v, v);
        }
        colors
    })
}

pub fn vt_color(color: vt100::Color, fallback: Color32) -> Color32 {
    match color {
        vt100::Color::Default => fallback,
        vt100::Color::Idx(i) => {
            if i < 16 {
            // Both Calm Desk (light UI) and the dark theme use a dark terminal
            // surface, so use the bright-on-dark ANSI palette in both cases.
            DARK_BASE16[i as usize]
            } else {
                palette()[i as usize]
            }
        }
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
    }
}

fn relative_luminance(rgb: [u8; 3]) -> f32 {
    let channel = |c: u8| {
        let s = c as f32 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])
}

/// Foreground variant for the dark Calm Desk terminal. A few 256-colour
/// entries (for example some shell prompts) are too dark on warm dark green;
/// lift only those low-luminance foreground colours toward white enough to
/// keep small terminal text readable. Explicit cell backgrounds stay intact.
pub fn vt_fg_color(color: vt100::Color, fallback: Color32) -> Color32 {
    let color = vt_color(color, fallback);
    if !is_light() {
        return color;
    }
    let mut rgb = [color.r(), color.g(), color.b()];
    for _ in 0..8 {
        let lum = relative_luminance(rgb);
        if lum >= 0.30 {
            break;
        }
        let amount = ((0.30 - lum) / (1.0 - lum)).clamp(0.0, 1.0);
        for c in &mut rgb {
            *c = (*c as f32 + (255.0 - *c as f32) * amount).round() as u8;
        }
    }
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}
