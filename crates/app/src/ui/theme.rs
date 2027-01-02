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
    border_strong: Color32,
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
    // Cool-neutral graphite. Four-step lightness ladder (base < panel <
    // card < overlay) carries hierarchy; hairlines stay faint. One
    // low-saturation cyan-blue accent (hue ~200) owns primary actions and
    // selection; status colours are desaturated text-on-tint, never blocks.
    bg: rgb(9, 11, 14),
    panel: rgb(16, 19, 24),
    panel_alt: rgb(13, 16, 21),
    panel3: rgb(24, 29, 37),
    input_bg: rgb(20, 25, 32),
    title_bg: rgb(9, 11, 14),
    tab_bg: rgb(16, 19, 24),
    border: rgb(29, 36, 46),
    border_strong: rgb(100, 116, 134),
    soft: rgb(26, 33, 43),
    modal_bg: rgb(33, 40, 51),
    text: rgb(233, 238, 244),
    text_dim: rgb(206, 215, 226),
    text_soft: rgb(186, 197, 210),
    muted: rgb(164, 177, 192),
    faint: rgb(138, 151, 167),
    accent: rgb(104, 166, 198),
    accent_bright: rgb(118, 178, 208),
    accent_dark: rgb(88, 148, 180),
    accent_dim: rgb(52, 78, 96),
    accent_text: rgb(126, 188, 216),
    warn: rgb(210, 172, 108),
    danger: rgb(222, 134, 140),
    ok: rgb(108, 186, 148),
    blue: rgb(110, 172, 202),
    cyan: rgb(110, 172, 202),
    selection: rgb(29, 43, 55),
    hover_bg: rgb(26, 34, 45),
    overlay: Color32::from_rgba_premultiplied(0, 0, 0, 102),
};

const LIGHT: Palette = Palette {
    // Same roles and accent hue as dark. Base is the darkest surface and
    // overlay (modal) is pure white, so raised surfaces step toward the
    // light in both themes. Grey scale stays
    // cool-neutral (hue ~212) at every step.
    bg: rgb(226, 231, 237),
    panel: rgb(238, 242, 246),
    panel_alt: rgb(233, 237, 242),
    panel3: rgb(248, 250, 252),
    input_bg: rgb(255, 255, 255),
    title_bg: rgb(226, 231, 237),
    tab_bg: rgb(238, 242, 246),
    border: rgb(205, 214, 224),
    border_strong: rgb(104, 119, 137),
    soft: rgb(218, 225, 233),
    modal_bg: rgb(255, 255, 255),
    text: rgb(17, 24, 32),
    text_dim: rgb(38, 50, 63),
    text_soft: rgb(56, 70, 85),
    muted: rgb(70, 84, 100),
    faint: rgb(82, 96, 112),
    accent: rgb(50, 100, 136),
    accent_bright: rgb(58, 110, 148),
    accent_dark: rgb(42, 86, 118),
    accent_dim: rgb(168, 190, 205),
    accent_text: rgb(50, 100, 136),
    warn: rgb(132, 92, 28),
    danger: rgb(166, 66, 74),
    ok: rgb(36, 112, 78),
    blue: rgb(50, 100, 136),
    cyan: rgb(50, 100, 136),
    selection: rgb(216, 230, 238),
    hover_bg: rgb(232, 240, 246),
    overlay: Color32::from_rgba_premultiplied(8, 12, 18, 102),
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
thread_local! {
    /// User-imported terminal palette override (fg, bg, cursor, ansi16).
    static CUSTOM_TERMINAL: Cell<Option<(Color32, Color32, Color32, [Color32; 16])>> =
        const { Cell::new(None) };
}

fn parse_hex(text: &str) -> Option<Color32> {
    let hex = text.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    Some(Color32::from_rgb(
        (value >> 16) as u8,
        (value >> 8) as u8,
        value as u8,
    ))
}

/// Apply (or clear, with `None`) an imported terminal palette.
pub fn set_custom_terminal_palette(palette: Option<&rs_shell_core::theme_import::TerminalPalette>) {
    let parsed = palette.and_then(|palette| {
        let mut ansi = [Color32::BLACK; 16];
        for (slot, hex) in ansi.iter_mut().zip(palette.ansi.iter()) {
            *slot = parse_hex(hex)?;
        }
        Some((
            parse_hex(&palette.foreground)?,
            parse_hex(&palette.background)?,
            parse_hex(&palette.cursor)?,
            ansi,
        ))
    });
    CUSTOM_TERMINAL.with(|cell| cell.set(parsed));
}

pub fn terminal_bg() -> Color32 {
    if let Some((_, bg, _, _)) = CUSTOM_TERMINAL.with(|cell| cell.get()) {
        return bg;
    }
    // Opaque in both themes, including when a wallpaper is active.
    rgb(8, 11, 15)
}

pub fn terminal_fg() -> Color32 {
    if let Some((fg, _, _, _)) = CUSTOM_TERMINAL.with(|cell| cell.get()) {
        return fg;
    }
    rgb(232, 238, 245)
}

pub fn terminal_selection() -> Color32 {
    rgb(38, 72, 94)
}

pub fn terminal_cursor() -> Color32 {
    if let Some((_, _, cursor, _)) = CUSTOM_TERMINAL.with(|cell| cell.get()) {
        return cursor;
    }
    rgb(104, 166, 198)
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
/// Interactive control outline. Contrasts at least 3:1 against panel surfaces;
/// use `border()` only for decorative hairlines.
pub fn border_strong() -> Color32 {
    current().palette.border_strong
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
        rgb(255, 255, 255)
    } else {
        rgb(6, 14, 20)
    }
}
/// Keyboard focus ring colour. Same as the interaction accent; exposed by name
/// so components never reach into the raw palette.
pub fn focus_ring() -> Color32 {
    accent()
}

/// Foreground for a solid destructive/high-risk action.
pub fn on_danger() -> Color32 {
    if is_light() {
        rgb(255, 255, 255)
    } else {
        rgb(27, 10, 12)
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

// ---------------------------------------------------------------------------
// Semantic token aliases (design-system names)
//
// New code should use these names; they map onto the palette fields above so
// existing callers keep working. Ladder: bg_base < bg_panel < bg_card <
// bg_overlay by lightness in both themes. Hierarchy comes from
// this lightness step, not from outlines: `border_subtle` is a decorative
// hairline, `border_strong` is the interactive control outline (>= 3:1).
// ---------------------------------------------------------------------------

pub fn bg_base() -> Color32 {
    bg()
}
pub fn bg_panel() -> Color32 {
    panel()
}
/// Raised card surface (legacy name: `panel3`).
pub fn bg_card() -> Color32 {
    panel3()
}
/// Floating surface: modal / popover fill (legacy name: `modal_bg`).
pub fn bg_overlay() -> Color32 {
    modal_bg()
}
pub fn bg_input() -> Color32 {
    input_bg()
}
pub fn text_primary() -> Color32 {
    text()
}
pub fn text_secondary() -> Color32 {
    muted()
}
pub fn text_tertiary() -> Color32 {
    faint()
}
pub fn border_subtle() -> Color32 {
    border()
}
pub fn success() -> Color32 {
    ok()
}
pub fn warning() -> Color32 {
    warn()
}
/// Info shares the single accent hue; there is no second brand colour.
pub fn info() -> Color32 {
    accent_text()
}
/// Selected-row fill: accent at low opacity over the panel surface,
/// pre-composited per theme so painters stay branch-free.
pub fn accent_soft() -> Color32 {
    selection()
}

pub fn alpha(color: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a)
}

/// Shared layout scale. Keep layout values on this scale; 2px is reserved for
/// icon-to-label gaps inside a control.
pub mod space {
    pub const MICRO: f32 = 2.0;
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 24.0;
    pub const XXL: f32 = 32.0;
}

/// Corner radius scale.
pub mod radius {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 6.0;
    pub const MD: f32 = 8.0;
    pub const LG: f32 = 10.0;
    pub const XL: f32 = 12.0;
    pub const FULL: f32 = 999.0;
}

/// Type scale, fixed: 11 / 12 / 13 / 14 / 16 / 20 / 24 for UI text
/// (SMALL / BODY / SUBTITLE / TITLE / HEADING / DISPLAY / DISPLAY_LG);
/// 9–10 are caption-only, 18/28 are display steps for hero surfaces.
/// Headings use weight 600 (`heading_font`), body 400; weak information
/// drops a text colour tier instead of shrinking below 11. Line height is
/// 1.5 for body text and 1.3 for titles (see [`line_height`]). Numbers,
/// addresses and commands use [`numeric_font`] so columns align.
/// User-configured UI/terminal font sizes are settings, not scale values,
/// and are not snapped.
pub mod text_size {
    pub const MICRO: f32 = 9.0;
    pub const CAPTION: f32 = 10.0;
    pub const SMALL: f32 = 11.0;
    pub const BODY: f32 = 12.0;
    pub const SUBTITLE: f32 = 13.0;
    pub const TITLE: f32 = 14.0;
    pub const HEADING: f32 = 16.0;
    pub const HEADING_LG: f32 = 18.0;
    pub const DISPLAY: f32 = 20.0;
    pub const DISPLAY_LG: f32 = 24.0;
    pub const HERO: f32 = 28.0;
}

/// Snap a caller-supplied font size onto [`text_size`] (nearest step, ties
/// to the smaller step so dense layouts keep their proportions).
pub fn snap_text_size(size: f32) -> f32 {
    const SCALE: [f32; 11] = [
        text_size::MICRO,
        text_size::CAPTION,
        text_size::SMALL,
        text_size::BODY,
        text_size::SUBTITLE,
        text_size::TITLE,
        text_size::HEADING,
        text_size::HEADING_LG,
        text_size::DISPLAY,
        text_size::DISPLAY_LG,
        text_size::HERO,
    ];
    SCALE
        .into_iter()
        .min_by(|a, b| {
            (a - size)
                .abs()
                .total_cmp(&(b - size).abs())
                .then(a.total_cmp(b))
        })
        .unwrap_or(text_size::BODY)
}

/// Control, chrome and row heights shared by the shell and components.
/// Buttons use exactly SM / MD / LG; icon-only buttons use SM or MD.
pub mod control {
    pub const SM: f32 = 24.0;
    pub const MD: f32 = 28.0;
    pub const LG: f32 = 34.0;
    pub const ICON: f32 = 28.0;
    pub const ROW: f32 = 32.0;
    pub const HOST_ROW: f32 = 44.0;
    pub const TAB: f32 = 28.0;
    pub const TABSTRIP: f32 = 34.0;
    pub const TOPBAR: f32 = 44.0;
    pub const TERMINAL_HEADER: f32 = 32.0;
    pub const STATUSBAR: f32 = 26.0;
    pub const LEFT_RAIL_DEFAULT: f32 = 264.0;
    pub const LEFT_RAIL_MIN: f32 = 224.0;
    pub const LEFT_RAIL_MAX: f32 = 320.0;
    pub const LEFT_RAIL_COLLAPSED: f32 = 48.0;
    pub const AI_DEFAULT: f32 = 360.0;
    pub const AI_MIN: f32 = 320.0;
    /// Upper bound while dragging the conversation/composer column. Kept
    /// generous (on a 1920px desktop it can reach 760px) while the panel
    /// keeps the terminal at least `TERMINAL_MIN_WIDTH` wide.
    pub const AI_MAX: f32 = 760.0;
    pub const AI_COLLAPSED: f32 = 36.0;
    pub const TERMINAL_MIN_WIDTH: f32 = 520.0;
    pub const TERMINAL_MIN_HEIGHT: f32 = 260.0;
    /// The artifact preview yields width to the Agent column at 1600px:
    /// 416px Agent + 440px artifacts, instead of 348px + 508px.
    pub const ARTIFACTS_MIN: f32 = 220.0;
    pub const ARTIFACTS_MAX: f32 = 440.0;
    pub const SFTP_DOCK_DEFAULT: f32 = 240.0;
    pub const SFTP_DOCK_MIN: f32 = 160.0;
}

/// Snap a caller-supplied button height onto the control scale
/// (SM 24 / MD 28 / LG 34), so one-off heights cannot drift off-system.
pub fn snap_control_height(height: f32) -> f32 {
    [control::SM, control::MD, control::LG]
        .into_iter()
        .min_by(|a, b| {
            (a - height)
                .abs()
                .total_cmp(&(b - height).abs())
                .then(a.total_cmp(b))
        })
        .unwrap_or(control::MD)
}

/// Interaction timings. egui is immediate mode; these are the durations used
/// with `animate_bool_with_time` for panels, popovers and disclosure rows.
pub mod motion {
    pub const HOVER: f32 = 0.12;
    pub const BASE: f32 = 0.18;
    pub const SLOW: f32 = 0.24;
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

/// Tabular figures for numbers, addresses and commands. The bundled mono
/// families are fixed-advance, so digits align in columns without layout
/// tricks; use this instead of a proportional font for any numeric column.
pub fn numeric_font(size: f32) -> FontId {
    mono_font(size)
}

/// Line-height ratios: 1.5 body, 1.3 titles.
pub mod line_height {
    pub const BODY: f32 = 1.5;
    pub const TITLE: f32 = 1.3;
}

/// Absolute line height for a font size on the type scale.
pub fn line_height_for(size: f32, title: bool) -> f32 {
    size * if title {
        line_height::TITLE
    } else {
        line_height::BODY
    }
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
#[cfg(any(target_os = "macos", target_os = "linux"))]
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
    let mut loaded: HashSet<String> = HashSet::new();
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

    #[cfg(target_os = "linux")]
    {
        // Map common Linux system fonts onto the same logical names.
        // Noto Sans CJK covers Chinese UI text; DejaVu Sans Mono is the
        // near-universal monospace fallback. Paths cover Debian/Ubuntu,
        // Fedora and Arch layouts; missing files are skipped silently.
        let cjk: &[(&str, u32)] = &[
            ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 0),
            ("/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc", 0),
            ("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", 0),
            (
                "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
                0,
            ),
            ("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc", 0),
            ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 0),
        ];
        let cjk_bold: &[(&str, u32)] = &[
            ("/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc", 0),
            ("/usr/share/fonts/truetype/noto/NotoSansCJK-Bold.ttc", 0),
            ("/usr/share/fonts/noto-cjk/NotoSansCJK-Bold.ttc", 0),
            ("/usr/share/fonts/google-noto-cjk/NotoSansCJK-Bold.ttc", 0),
            ("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf", 0),
        ];
        let mono: &[(&str, u32)] = &[
            ("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf", 0),
            ("/usr/share/fonts/dejavu/DejaVuSansMono.ttf", 0),
            (
                "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
                0,
            ),
        ];
        let mono_bold: &[(&str, u32)] = &[
            (
                "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf",
                0,
            ),
            ("/usr/share/fonts/dejavu/DejaVuSansMono-Bold.ttf", 0),
        ];
        for name in ["segoe", "deng", "yahei"] {
            load_first_indexed(&mut fonts, &mut loaded, name, cjk);
        }
        for name in ["segoe-bold", "deng-bold", "yahei-bold"] {
            load_first_indexed(&mut fonts, &mut loaded, name, cjk_bold);
        }
        for name in ["consolas", "cascadia", "courier", "lucida"] {
            load_first_indexed(&mut fonts, &mut loaded, name, mono);
        }
        for name in ["consolas-bold", "cascadia-bold", "courier-bold"] {
            load_first_indexed(&mut fonts, &mut loaded, name, mono_bold);
        }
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
        Color32::from_rgb(199, 222, 235)
    } else {
        Color32::from_rgb(38, 72, 94)
    };
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, accent_text());
    visuals.hyperlink_color = accent();
    visuals.window_stroke = egui::Stroke::new(1.0_f32, border_strong());
    visuals.window_rounding = egui::Rounding::same(radius::XL);
    visuals.menu_rounding = egui::Rounding::same(radius::MD);
    visuals.widgets.noninteractive.bg_fill = panel();
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, soft());
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, text());
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(radius::SM);
    visuals.widgets.inactive.bg_fill = panel_alt();
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, border());
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, text());
    visuals.widgets.inactive.rounding = egui::Rounding::same(radius::SM);
    visuals.widgets.hovered.bg_fill = hover_bg();
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, accent_dim());
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, text());
    visuals.widgets.hovered.rounding = egui::Rounding::same(radius::SM);
    visuals.widgets.active.bg_fill = selection();
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, accent());
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, text());
    visuals.widgets.active.rounding = egui::Rounding::same(radius::SM);
    visuals.widgets.open.bg_fill = hover_bg();
    visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0_f32, border());
    visuals.widgets.open.rounding = egui::Rounding::same(radius::SM);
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
    style.spacing.item_spacing = egui::vec2(space::SM, space::XS);
    style.spacing.button_padding = egui::vec2(10.0, 4.0);
    style.spacing.menu_margin = egui::Margin::same(space::SM);
    style.spacing.window_margin = egui::Margin::same(space::MD);
    style.spacing.interact_size = egui::vec2(36.0, control::ICON);
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::new(ui.ui_font_size + 5.5, heading_family()),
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
                CUSTOM_TERMINAL
                    .with(|cell| cell.get())
                    .map(|(_, _, _, ansi)| ansi[i as usize])
                    .unwrap_or(DARK_BASE16[i as usize])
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

#[cfg(test)]
mod token_tests {
    use super::*;

    fn luminance(color: Color32) -> f32 {
        let channel = |c: u8| {
            let s = f32::from(c) / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn type_and_control_scales_snap_legacy_values() {
        assert_eq!(snap_text_size(8.3), text_size::MICRO);
        assert_eq!(snap_text_size(10.5), text_size::CAPTION);
        assert_eq!(snap_text_size(11.6), text_size::BODY);
        assert_eq!(snap_text_size(12.5), text_size::BODY);
        assert_eq!(snap_text_size(17.0), text_size::HEADING);
        assert_eq!(snap_text_size(29.0), text_size::HERO);
        assert_eq!(snap_control_height(22.0), control::SM);
        assert_eq!(snap_control_height(23.0), control::SM);
        assert_eq!(snap_control_height(27.0), control::MD);
        assert_eq!(snap_control_height(30.0), control::MD);
        assert_eq!(snap_control_height(38.0), control::LG);
    }

    #[test]
    fn both_palettes_meet_text_and_control_contrast() {
        for (name, palette) in [("dark", DARK), ("light", LIGHT)] {
            for (fg_name, fg) in [
                ("text", palette.text),
                ("text_dim", palette.text_dim),
                ("text_soft", palette.text_soft),
                ("muted", palette.muted),
                ("faint", palette.faint),
                ("accent_text", palette.accent_text),
                ("warn", palette.warn),
                ("danger", palette.danger),
                ("ok", palette.ok),
                ("blue", palette.blue),
            ] {
                for (bg_name, bg) in [
                    ("canvas", palette.bg),
                    ("panel", palette.panel),
                    ("raised", palette.input_bg),
                    ("overlay", palette.modal_bg),
                    ("active", palette.selection),
                ] {
                    // text_subtle is for hints on quiet surfaces only; it is not
                    // defined as a selected-row or overlay foreground.
                    if fg_name == "faint" && matches!(bg_name, "overlay" | "active") {
                        continue;
                    }
                    // Semantic status text is guaranteed on normal surfaces,
                    // not on an arbitrary selected-row fill.
                    if matches!(fg_name, "warn" | "danger" | "ok" | "blue")
                        && matches!(bg_name, "overlay" | "active")
                    {
                        continue;
                    }
                    let ratio = contrast(fg, bg);
                    assert!(
                        ratio >= 4.5,
                        "{name}: {fg_name} on {bg_name} is {ratio:.2}:1, expected >= 4.5:1"
                    );
                }
            }
            let on_accent = if name == "dark" {
                Color32::from_rgb(6, 14, 20)
            } else {
                Color32::WHITE
            };
            assert!(contrast(on_accent, palette.accent) >= 4.5);
            for (bg_name, bg) in [
                ("canvas", palette.bg),
                ("panel", palette.panel),
                ("raised", palette.input_bg),
            ] {
                let ratio = contrast(palette.border_strong, bg);
                assert!(
                    ratio >= 3.0,
                    "{name}: border_strong on {bg_name} is {ratio:.2}:1, expected >= 3.0:1"
                );
            }
        }
    }

    #[test]
    fn lightness_ladder_is_strictly_ordered_in_both_themes() {
        let dark = [DARK.bg, DARK.panel, DARK.panel3, DARK.modal_bg];
        for pair in dark.windows(2) {
            assert!(
                luminance(pair[0]) < luminance(pair[1]),
                "dark ladder must rise base < panel < card < overlay"
            );
        }
        let light = [LIGHT.bg, LIGHT.panel, LIGHT.panel3, LIGHT.modal_bg];
        for pair in light.windows(2) {
            assert!(
                luminance(pair[0]) < luminance(pair[1]),
                "light ladder must rise base < panel < card < overlay"
            );
        }
        // Subtle hairline sits closer to its surface than the strong outline.
        assert!(contrast(DARK.border, DARK.panel) < contrast(DARK.border_strong, DARK.panel));
        assert!(contrast(LIGHT.border, LIGHT.panel) < contrast(LIGHT.border_strong, LIGHT.panel));
    }

    #[test]
    fn semantic_aliases_map_onto_palette_fields() {
        set_palette(ThemeMode::Dark, false);
        assert_eq!(bg_base(), bg());
        assert_eq!(bg_panel(), panel());
        assert_eq!(bg_card(), panel3());
        assert_eq!(bg_overlay(), modal_bg());
        assert_eq!(text_primary(), text());
        assert_eq!(text_secondary(), muted());
        assert_eq!(text_tertiary(), faint());
        assert_eq!(border_subtle(), border());
        assert_eq!(success(), ok());
        assert_eq!(warning(), warn());
        assert_eq!(line_height_for(12.0, false), 18.0);
        assert!((line_height_for(20.0, true) - 26.0).abs() < f32::EPSILON);
        assert_eq!(numeric_font(12.0), mono_font(12.0));
    }
}
