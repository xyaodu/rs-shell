//! Small custom widgets used by the redesigned rs-shell interface.
//!
//! The goal is to reproduce the visual language of `docs/images/design`
//! (flat dark panels, teal accents, compact rounded controls) without pulling
//! in a large theming crate. Everything here paints with egui primitives and
//! returns ordinary [`egui::Response`] values so callers can add tooltips or
//! click handling.

use crate::i18n::{self, RichText};
use crate::theme;
use eframe::egui::{
    self, Align2, Color32, FontId, Margin, Pos2, Rect, Response, Rounding, Sense, Shape, Stroke,
    Ui, Vec2,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Btn {
    Primary,
    Ghost,
    Outline,
    Subtle,
    Accent,
    Danger,
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        lerp(a.r(), b.r()),
        lerp(a.g(), b.g()),
        lerp(a.b(), b.b()),
        lerp(a.a(), b.a()),
    )
}

/// Scale a colour to 40% opacity (the disabled state), premultiplied so
/// already-translucent tints do not double-darken.
fn dim40(color: Color32) -> Color32 {
    let scale = |c: u8| (u16::from(c) * 102 / 255) as u8;
    Color32::from_rgba_premultiplied(
        scale(color.r()),
        scale(color.g()),
        scale(color.b()),
        scale(color.a()),
    )
}

#[allow(dead_code)]
pub fn gradient_rect(painter: &egui::Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::epaint::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(Shape::mesh(mesh));
}

pub fn paint_dot(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    painter.circle_filled(center, radius + 2.0, theme::alpha(color, 30));
    painter.circle_filled(center, radius, color);
}

/// Draw a small disclosure triangle without relying on font coverage.
pub fn paint_triangle(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    pointing_down: bool,
    color: Color32,
) {
    let points = if pointing_down {
        vec![
            Pos2::new(center.x - size, center.y - size * 0.55),
            Pos2::new(center.x + size, center.y - size * 0.55),
            Pos2::new(center.x, center.y + size * 0.65),
        ]
    } else {
        vec![
            Pos2::new(center.x - size * 0.55, center.y - size),
            Pos2::new(center.x - size * 0.55, center.y + size),
            Pos2::new(center.x + size * 0.65, center.y),
        ]
    };
    painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
}

/// One stroke scale for every drawn icon in the app: weight grows gently
/// with glyph size so small and large icons share the same visual weight.
pub fn icon_stroke(size: f32) -> f32 {
    (size * 0.105).clamp(1.3, 1.75)
}

/// Polyline with round joins/caps (egui strokes alone have butt caps, which
/// look clipped at icon sizes).
pub fn paint_icon_line(painter: &egui::Painter, points: &[Pos2], stroke: Stroke) {
    painter.add(Shape::line(points.to_vec(), stroke));
    for point in points {
        painter.circle_filled(*point, stroke.width * 0.5, stroke.color);
    }
}

pub fn search_icon(ui: &mut Ui, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
    let center = rect.center() - Vec2::new(1.0, 1.0);
    let stroke = Stroke::new(icon_stroke(14.0), color);
    ui.painter().circle_stroke(center, 4.4, stroke);
    paint_icon_line(
        ui.painter(),
        &[center + Vec2::new(3.2, 3.2), center + Vec2::new(6.6, 6.6)],
        stroke,
    );
    response
}

pub fn dot(ui: &mut Ui, color: Color32, radius: f32) -> Response {
    let size = Vec2::splat(radius * 2.0 + 4.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    paint_dot(ui.painter(), rect.center(), radius, color);
    response
}

struct ButtonPalette {
    fill: Color32,
    stroke: Stroke,
    text: Color32,
}

/// Button kinds map onto the four design-system types: Primary (main
/// action), Ghost/Outline (secondary), Subtle/Accent (ghost; Accent is the
/// selected/toggle form with a low-opacity accent fill), Danger.
/// State rules, all token-driven: hover lifts lightness, press drops it,
/// selected uses accent tint + accent text, disabled renders at 40%
/// opacity, keyboard focus gets the shared 2px ring in `paint_button`.
fn button_palette(kind: Btn, enabled: bool, hovered: bool, pressed: bool) -> ButtonPalette {
    let (mut fill, mut stroke, mut text) = match kind {
        Btn::Primary => (
            theme::accent(),
            Stroke::new(1.0_f32, theme::alpha(theme::accent(), 180)),
            theme::on_accent(),
        ),
        Btn::Ghost => (
            theme::input_bg(),
            Stroke::new(1.0_f32, theme::border_subtle()),
            theme::text_dim(),
        ),
        Btn::Outline => (
            Color32::TRANSPARENT,
            Stroke::new(1.0_f32, theme::border_subtle()),
            theme::text_dim(),
        ),
        Btn::Subtle => (Color32::TRANSPARENT, Stroke::NONE, theme::muted()),
        Btn::Accent => (
            theme::alpha(theme::accent(), 26),
            Stroke::new(1.0_f32, theme::alpha(theme::accent(), 86)),
            theme::accent_text(),
        ),
        Btn::Danger => (
            theme::alpha(theme::danger(), 26),
            Stroke::new(1.0_f32, theme::alpha(theme::danger(), 95)),
            theme::danger(),
        ),
    };
    if pressed {
        // Lightness -4% step (a touch more for tinted fills so the press
        // reads at small sizes).
        match kind {
            Btn::Primary => fill = theme::accent_dark(),
            Btn::Ghost | Btn::Outline | Btn::Subtle => fill = theme::accent_soft(),
            Btn::Accent => fill = theme::alpha(theme::accent(), 46),
            Btn::Danger => fill = theme::alpha(theme::danger(), 46),
        }
    } else if hovered {
        match kind {
            Btn::Primary => fill = mix(theme::accent(), Color32::WHITE, 0.08),
            Btn::Ghost | Btn::Outline => {
                fill = theme::hover_bg();
                stroke.color = theme::accent_dim();
                text = theme::text();
            }
            Btn::Subtle => {
                fill = theme::hover_bg();
                text = theme::text();
            }
            Btn::Accent => fill = theme::alpha(theme::accent(), 38),
            Btn::Danger => fill = theme::alpha(theme::danger(), 38),
        }
    }
    if !enabled {
        // Uniform 40% opacity; transparent stays transparent.
        fill = dim40(fill);
        stroke.color = dim40(stroke.color);
        text = dim40(text);
    }
    ButtonPalette { fill, stroke, text }
}

fn mix_premultiplied(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(
        lerp(a.r(), b.r()),
        lerp(a.g(), b.g()),
        lerp(a.b(), b.b()),
        lerp(a.a(), b.a()),
    )
}

fn blend_button_palette(from: &ButtonPalette, to: &ButtonPalette, t: f32) -> ButtonPalette {
    if t <= 0.0 {
        return ButtonPalette {
            fill: from.fill,
            stroke: from.stroke,
            text: from.text,
        };
    }
    if t >= 1.0 {
        return ButtonPalette {
            fill: to.fill,
            stroke: to.stroke,
            text: to.text,
        };
    }
    ButtonPalette {
        fill: mix_premultiplied(from.fill, to.fill, t),
        stroke: Stroke::new(
            from.stroke.width + (to.stroke.width - from.stroke.width) * t,
            mix_premultiplied(from.stroke.color, to.stroke.color, t),
        ),
        text: mix_premultiplied(from.text, to.text, t),
    }
}

fn paint_button(
    ui: &mut Ui,
    rect: Rect,
    response: &Response,
    kind: Btn,
    enabled: bool,
    rounding: Rounding,
) -> ButtonPalette {
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let animate = enabled && ui.ctx().style().animation_time > 0.0;
    let hover_t = if animate {
        ui.ctx().animate_bool_with_time(
            response.id.with("button-hover"),
            hovered,
            theme::motion::HOVER,
        )
    } else if hovered {
        1.0
    } else {
        0.0
    };
    let palette = if pressed || !animate {
        button_palette(kind, enabled, hovered, pressed)
    } else {
        let idle = button_palette(kind, enabled, false, false);
        let hot = button_palette(kind, enabled, true, false);
        blend_button_palette(&idle, &hot, hover_t)
    };
    if palette.fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, rounding, palette.fill);
    }
    if palette.stroke != Stroke::NONE {
        ui.painter().rect_stroke(rect, rounding, palette.stroke);
    }
    if enabled && response.has_focus() {
        crate::ui::components::focus_ring(ui.painter(), rect, rounding);
    }
    palette
}

/// Primary/secondary button with hover and disabled states.
fn button_sized_impl(
    ui: &mut Ui,
    label: &str,
    kind: Btn,
    height: f32,
    font_size: f32,
    full_width: bool,
) -> Response {
    let enabled = ui.is_enabled();
    let height = theme::snap_control_height(height);
    let font = FontId::proportional(theme::snap_text_size(font_size));
    let pad_x = match kind {
        Btn::Subtle => 7.0,
        Btn::Accent | Btn::Danger => 9.0,
        _ => 11.0,
    };
    let text_width = ui.fonts(|fonts| {
        fonts
            .layout_no_wrap(label.to_owned(), font.clone(), theme::text())
            .size()
            .x
    });
    let width = if full_width {
        ui.available_width()
    } else {
        (text_width + pad_x * 2.0).max(24.0)
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let rounding = Rounding::same(theme::radius::SM);
    let palette = paint_button(ui, rect, &response, kind, enabled, rounding);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font,
        palette.text,
    );
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

pub fn button_sized(ui: &mut Ui, label: &str, kind: Btn, height: f32, font_size: f32) -> Response {
    button_sized_impl(ui, label, kind, height, font_size, false)
}

#[derive(Clone, Copy)]
pub enum ButtonIcon {
    Plus,
    Folder,
    Export,
    Import,
    Tunnel,
    Close,
    ChevronLeft,
    ChevronRight,
    Minimize,
    Maximize,
    Minus,
}

fn paint_button_icon(
    painter: &egui::Painter,
    icon: ButtonIcon,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    match icon {
        ButtonIcon::Plus => {
            let half = size * 0.36;
            let stroke = Stroke::new(icon_stroke(size), color);
            painter.line_segment(
                [
                    Pos2::new(center.x - half, center.y),
                    Pos2::new(center.x + half, center.y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(center.x, center.y - half),
                    Pos2::new(center.x, center.y + half),
                ],
                stroke,
            );
        }
        ButtonIcon::Folder => {
            paint_folder(
                painter,
                Rect::from_center_size(center, Vec2::new(size, size * 0.78)),
                color,
            );
        }
        ButtonIcon::Export | ButtonIcon::Import => {
            let stroke = Stroke::new(icon_stroke(size), color);
            let left = center.x - size * 0.41;
            let right = center.x + size * 0.41;
            let bottom = center.y + size * 0.43;
            let tray_top = center.y + size * 0.10;
            painter.line_segment([Pos2::new(left, tray_top), Pos2::new(left, bottom)], stroke);
            painter.line_segment([Pos2::new(left, bottom), Pos2::new(right, bottom)], stroke);
            painter.line_segment(
                [Pos2::new(right, bottom), Pos2::new(right, tray_top)],
                stroke,
            );
            let (shaft_top, shaft_bottom, tip_y) = if matches!(icon, ButtonIcon::Export) {
                (
                    center.y + size * 0.14,
                    center.y - size * 0.45,
                    center.y - size * 0.45,
                )
            } else {
                (
                    center.y - size * 0.45,
                    center.y + size * 0.24,
                    center.y + size * 0.24,
                )
            };
            painter.line_segment(
                [
                    Pos2::new(center.x, shaft_top),
                    Pos2::new(center.x, shaft_bottom),
                ],
                stroke,
            );
            let wing_y = if matches!(icon, ButtonIcon::Export) {
                tip_y + size * 0.30
            } else {
                tip_y - size * 0.30
            };
            painter.line_segment(
                [
                    Pos2::new(center.x - size * 0.29, wing_y),
                    Pos2::new(center.x, tip_y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(center.x + size * 0.29, wing_y),
                    Pos2::new(center.x, tip_y),
                ],
                stroke,
            );
        }
        ButtonIcon::Tunnel => {
            let stroke = Stroke::new(icon_stroke(size), color);
            let left = center.x - size * 0.42;
            let right = center.x + size * 0.42;
            let top = center.y - size * 0.17;
            let bottom = center.y + size * 0.17;
            painter.line_segment([Pos2::new(left, top), Pos2::new(right, top)], stroke);
            painter.line_segment(
                [
                    Pos2::new(right - size * 0.27, top - size * 0.25),
                    Pos2::new(right, top),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(right - size * 0.27, top + size * 0.25),
                    Pos2::new(right, top),
                ],
                stroke,
            );
            painter.line_segment([Pos2::new(right, bottom), Pos2::new(left, bottom)], stroke);
            painter.line_segment(
                [
                    Pos2::new(left + size * 0.27, bottom - size * 0.25),
                    Pos2::new(left, bottom),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(left + size * 0.27, bottom + size * 0.25),
                    Pos2::new(left, bottom),
                ],
                stroke,
            );
        }
        ButtonIcon::Close => {
            let stroke = Stroke::new(icon_stroke(size), color);
            let half = size * 0.27;
            painter.line_segment(
                [
                    Pos2::new(center.x - half, center.y - half),
                    Pos2::new(center.x + half, center.y + half),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(center.x + half, center.y - half),
                    Pos2::new(center.x - half, center.y + half),
                ],
                stroke,
            );
        }
        ButtonIcon::Minimize | ButtonIcon::Minus => {
            let half = size * 0.28;
            painter.line_segment(
                [
                    Pos2::new(center.x - half, center.y),
                    Pos2::new(center.x + half, center.y),
                ],
                Stroke::new(icon_stroke(size), color),
            );
        }
        ButtonIcon::Maximize => {
            let half = size * 0.27;
            painter.add(Shape::closed_line(
                vec![
                    Pos2::new(center.x - half, center.y - half),
                    Pos2::new(center.x + half, center.y - half),
                    Pos2::new(center.x + half, center.y + half),
                    Pos2::new(center.x - half, center.y + half),
                ],
                Stroke::new(icon_stroke(size), color),
            ));
        }
        ButtonIcon::ChevronLeft | ButtonIcon::ChevronRight => {
            let direction = if matches!(icon, ButtonIcon::ChevronLeft) {
                1.0
            } else {
                -1.0
            };
            paint_icon_line(
                painter,
                &[
                    Pos2::new(center.x + direction * size * 0.14, center.y - size * 0.30),
                    Pos2::new(center.x - direction * size * 0.16, center.y),
                    Pos2::new(center.x + direction * size * 0.14, center.y + size * 0.30),
                ],
                Stroke::new(icon_stroke(size), color),
            );
        }
    }
}

/// Bordered action with a compact vector icon followed by its label. Used for
/// the connection-list toolbar so dense actions stay legible and balanced.
pub fn icon_label_button(
    ui: &mut Ui,
    label: &str,
    kind: Btn,
    height: f32,
    font_size: f32,
    icon: ButtonIcon,
) -> Response {
    let enabled = ui.is_enabled();
    let height = theme::snap_control_height(height);
    let font = FontId::proportional(theme::snap_text_size(font_size));
    let icon_size = 14.0;
    let gap = 6.0;
    let pad_x = 12.0;
    let text_width = ui.fonts(|fonts| {
        fonts
            .layout_no_wrap(label.to_owned(), font.clone(), theme::text())
            .size()
            .x
    });
    let width = (text_width + icon_size + gap + pad_x * 2.0).max(24.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let rounding = Rounding::same(theme::radius::SM);
    let palette = paint_button(ui, rect, &response, kind, enabled, rounding);
    let ink = palette.text;
    let content_width = icon_size + gap + text_width;
    let left = rect.center().x - content_width * 0.5;
    paint_button_icon(
        ui.painter(),
        icon,
        Pos2::new(left + icon_size * 0.5, rect.center().y),
        icon_size,
        ink,
    );
    ui.painter().text(
        Pos2::new(left + icon_size + gap, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        ink,
    );
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Full-width primary-style action used by the desktop sidebar (the tauri-ui
/// "Quick Create" slot). Keeps the same paint vocabulary as regular buttons.
pub fn block_button(ui: &mut Ui, label: &str, kind: Btn, height: f32, font_size: f32) -> Response {
    button_sized_impl(ui, label, kind, height, font_size, true)
}

pub fn button(ui: &mut Ui, label: &str, kind: Btn) -> Response {
    button_sized(ui, label, kind, theme::control::MD, theme::text_size::BODY)
}

pub fn small_button(ui: &mut Ui, label: &str, kind: Btn) -> Response {
    button_sized(ui, label, kind, theme::control::SM, theme::text_size::SMALL)
}

pub fn icon_button(ui: &mut Ui, icon: ButtonIcon, label: &str) -> Response {
    icon_button_sized(ui, icon, label, Btn::Subtle, theme::control::SM, 15.0)
}

/// An icon-only button with a caller-chosen tone and square height. Used by
/// the compact zoom controls in the status bar.
pub fn icon_button_sized(
    ui: &mut Ui,
    icon: ButtonIcon,
    label: &str,
    kind: Btn,
    height: f32,
    icon_size: f32,
) -> Response {
    let height = theme::snap_control_height(height).min(theme::control::MD);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(height), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    let palette = paint_button(
        ui,
        rect,
        &response,
        kind,
        enabled,
        Rounding::same(theme::radius::SM),
    );
    paint_button_icon(ui.painter(), icon, rect.center(), icon_size, palette.text);
    let response = response.on_hover_text(label);
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

pub fn badge(ui: &mut Ui, text: &str, fg: Color32, bg: Color32, border: Color32) -> Response {
    let font = FontId::proportional(10.0);
    let width = ui.fonts(|fonts| {
        fonts
            .layout_no_wrap(text.to_owned(), font.clone(), fg)
            .size()
            .x
    }) + 12.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width.max(24.0), 18.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, Rounding::same(theme::radius::SM), bg);
    ui.painter().rect_stroke(
        rect,
        Rounding::same(theme::radius::SM),
        Stroke::new(1.0_f32, border),
    );
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, text, font, fg);
    response
}

pub fn pill(
    ui: &mut Ui,
    text: &str,
    fg: Color32,
    bg: Color32,
    border: Option<Color32>,
) -> Response {
    let font = FontId::proportional(10.0);
    let width = ui.fonts(|fonts| {
        fonts
            .layout_no_wrap(text.to_owned(), font.clone(), fg)
            .size()
            .x
    }) + 14.0;
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(width.max(26.0), theme::control::SM),
        Sense::hover(),
    );
    if bg != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect, Rounding::same(theme::radius::SM), bg);
    }
    if let Some(border) = border {
        ui.painter().rect_stroke(
            rect,
            Rounding::same(theme::radius::SM),
            Stroke::new(1.0_f32, border),
        );
    }
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, text, font, fg);
    response
}

/// A rounded chip with an optional status dot (used in the title bar).
#[allow(dead_code)]
pub fn chip(
    ui: &mut Ui,
    text: &str,
    dot_color: Option<Color32>,
    fg: Color32,
    bg: Color32,
    border: Option<Color32>,
) -> Response {
    let font = FontId::proportional(11.0);
    let text_width = ui.fonts(|fonts| {
        fonts
            .layout_no_wrap(text.to_owned(), font.clone(), fg)
            .size()
            .x
    });
    let dot_space = if dot_color.is_some() { 11.0 } else { 0.0 };
    let width = text_width + dot_space + 20.0;
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, theme::control::SM), Sense::hover());
    ui.painter()
        .rect_filled(rect, Rounding::same(theme::radius::SM), bg);
    if let Some(border) = border {
        ui.painter().rect_stroke(
            rect,
            Rounding::same(theme::radius::SM),
            Stroke::new(1.0_f32, border),
        );
    }
    let left = rect.left() + 10.0;
    if let Some(color) = dot_color {
        paint_dot(
            ui.painter(),
            Pos2::new(left + 2.0, rect.center().y),
            2.6,
            color,
        );
    }
    ui.painter().text(
        Pos2::new(left + dot_space, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        font,
        fg,
    );
    response
}

pub fn kbd(ui: &mut Ui, label: &str) -> Response {
    let font = FontId::monospace(10.0);
    let width = ui.fonts(|fonts| {
        fonts
            .layout_no_wrap(label.to_owned(), font.clone(), theme::text_dim())
            .size()
            .x
    }) + 10.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 18.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, Rounding::same(theme::radius::SM), theme::input_bg());
    ui.painter().rect_stroke(
        rect,
        Rounding::same(theme::radius::SM),
        Stroke::new(1.0_f32, theme::border_subtle()),
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font,
        theme::text_dim(),
    );
    response
}

/// Compact custom checkbox matching the mockup's teal check boxes.
pub fn checkbox(ui: &mut Ui, checked: &mut bool, label: &str) -> Response {
    let font = FontId::proportional(11.0);
    let label_width = ui.fonts(|fonts| {
        fonts
            .layout_no_wrap(label.to_owned(), font.clone(), theme::text())
            .size()
            .x
    });
    let width = label_width + 20.0;
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, theme::control::SM), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, *checked, label)
    });
    let hovered = enabled && response.hovered();
    let box_rect = Rect::from_min_size(
        Pos2::new(rect.left(), rect.center().y - 6.0),
        Vec2::splat(12.0),
    );
    let dim = |color: Color32| {
        if enabled {
            color
        } else {
            dim40(color)
        }
    };
    ui.painter().rect_filled(
        box_rect,
        Rounding::same(theme::radius::XS),
        dim(if *checked {
            theme::alpha(theme::accent(), 46)
        } else {
            theme::input_bg()
        }),
    );
    ui.painter().rect_stroke(
        box_rect,
        Rounding::same(theme::radius::XS),
        Stroke::new(
            1.0_f32,
            dim(if *checked {
                theme::alpha(theme::accent(), 170)
            } else if hovered {
                theme::accent_dim()
            } else {
                theme::border_strong()
            }),
        ),
    );
    if *checked {
        let stroke = Stroke::new(icon_stroke(14.0), dim(theme::accent_text()));
        let p1 = Pos2::new(box_rect.left() + 2.6, box_rect.center().y);
        let p2 = Pos2::new(box_rect.left() + 5.2, box_rect.bottom() - 3.2);
        let p3 = Pos2::new(box_rect.right() - 2.4, box_rect.top() + 3.0);
        paint_icon_line(ui.painter(), &[p1, p2, p3], stroke);
    }
    ui.painter().text(
        Pos2::new(rect.left() + 19.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        if !enabled {
            dim40(theme::text_dim())
        } else if hovered {
            theme::text()
        } else {
            theme::text_dim()
        },
    );
    if enabled && response.has_focus() {
        crate::ui::components::focus_ring(ui.painter(), rect, Rounding::same(theme::radius::SM));
    }
    if response.clicked() && enabled {
        *checked = !*checked;
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// On/off switch sharing the control system: radius 6 track, strong border
/// when off, accent tint + accent knob when on, 40% opacity when disabled,
/// 2px focus ring. Label sits right of the track; empty label = track only.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let font = FontId::proportional(theme::text_size::SMALL);
    let label_width = if label.is_empty() {
        0.0
    } else {
        ui.fonts(|fonts| {
            fonts
                .layout_no_wrap(label.to_owned(), font.clone(), theme::text())
                .size()
                .x
        }) + theme::space::SM
    };
    let track = Vec2::new(34.0, 20.0);
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(track.x + label_width, theme::control::SM),
        Sense::click(),
    );
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, *on, label)
    });
    let hovered = enabled && response.hovered();
    let dim = |color: Color32| {
        if enabled {
            color
        } else {
            dim40(color)
        }
    };
    let track_rect = Rect::from_min_size(
        Pos2::new(rect.left(), rect.center().y - track.y * 0.5),
        track,
    );
    let (fill, stroke, knob) = if *on {
        (
            theme::alpha(theme::accent(), if hovered { 64 } else { 46 }),
            theme::alpha(theme::accent(), 170),
            theme::accent_text(),
        )
    } else {
        (
            if hovered {
                theme::hover_bg()
            } else {
                theme::input_bg()
            },
            theme::border_strong(),
            theme::muted(),
        )
    };
    ui.painter()
        .rect_filled(track_rect, Rounding::same(theme::radius::SM), dim(fill));
    ui.painter().rect_stroke(
        track_rect,
        Rounding::same(theme::radius::SM),
        Stroke::new(1.0_f32, dim(stroke)),
    );
    let knob_x = if *on {
        track_rect.right() - 10.0
    } else {
        track_rect.left() + 10.0
    };
    ui.painter()
        .circle_filled(Pos2::new(knob_x, track_rect.center().y), 6.0, dim(knob));
    if !label.is_empty() {
        ui.painter().text(
            Pos2::new(rect.left() + track.x + theme::space::SM, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font,
            dim(if hovered {
                theme::text()
            } else {
                theme::text_dim()
            }),
        );
    }
    if enabled && response.has_focus() {
        crate::ui::components::focus_ring(ui.painter(), rect, Rounding::same(theme::radius::SM));
    }
    if response.clicked() && enabled {
        *on = !*on;
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Compact segmented control (the select control). Returns true when the
/// selection changed.
pub fn segmented<T: Copy + PartialEq>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let font = FontId::proportional(11.0);
    let widths: Vec<f32> = options
        .iter()
        .map(|(_, label)| {
            ui.fonts(|fonts| {
                fonts
                    .layout_no_wrap((*label).to_owned(), font.clone(), theme::text())
                    .size()
                    .x
            }) + 18.0
        })
        .collect();
    let total_width: f32 = widths.iter().sum::<f32>() + 4.0;
    let height = theme::control::MD;
    let (rect, group_response) =
        ui.allocate_exact_size(Vec2::new(total_width, height), Sense::hover());
    let group_id = group_response.id;
    let enabled = ui.is_enabled();
    let dim = |color: Color32| {
        if enabled {
            color
        } else {
            dim40(color)
        }
    };
    ui.painter().rect_filled(
        rect,
        Rounding::same(theme::radius::SM),
        dim(theme::input_bg()),
    );
    ui.painter().rect_stroke(
        rect,
        Rounding::same(theme::radius::SM),
        Stroke::new(1.0_f32, dim(theme::border_strong())),
    );
    let mut offset = rect.left() + 2.0;
    let mut changed = false;
    for (index, ((option, label), width)) in options.iter().zip(widths.iter()).enumerate() {
        let item_rect = Rect::from_min_size(
            Pos2::new(offset, rect.top() + 2.0),
            Vec2::new(*width, height - 4.0),
        );
        let mut response =
            ui.interact(item_rect, group_id.with(("segment", index)), Sense::click());
        let active = *option == *value;
        let hovered = enabled && response.hovered();
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::RadioButton, enabled, active, *label)
        });
        if active {
            ui.painter().rect_filled(
                item_rect,
                Rounding::same(theme::radius::XS),
                dim(theme::accent_soft()),
            );
            ui.painter().rect_stroke(
                item_rect,
                Rounding::same(theme::radius::XS),
                Stroke::new(1.0_f32, dim(theme::alpha(theme::accent(), 90))),
            );
        } else if hovered {
            ui.painter().rect_filled(
                item_rect,
                Rounding::same(theme::radius::XS),
                theme::hover_bg(),
            );
        }
        let color = dim(if active {
            theme::accent_text()
        } else if hovered {
            theme::text()
        } else {
            theme::muted()
        });
        ui.painter().text(
            item_rect.center(),
            Align2::CENTER_CENTER,
            *label,
            font.clone(),
            color,
        );
        if enabled && response.has_focus() {
            crate::ui::components::focus_ring(
                ui.painter(),
                item_rect,
                Rounding::same(theme::radius::XS),
            );
        }
        if enabled && response.clicked() && !active {
            *value = *option;
            changed = true;
            response.mark_changed();
        }
        if enabled {
            response.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        offset += width;
    }
    changed
}

fn input_impl(
    ui: &mut Ui,
    value: &mut String,
    hint: &str,
    width: f32,
    height: f32,
    mono: bool,
    password: bool,
    multiline: bool,
) -> Response {
    let font = if mono {
        FontId::monospace(12.0)
    } else {
        FontId::proportional(12.0)
    };
    // Single-line inputs share the button height scale; multiline editors
    // keep their caller-chosen height.
    let height = if multiline {
        height
    } else {
        theme::snap_control_height(height)
    };
    let reserved_width = width.max(24.0);
    let inner_width = (reserved_width - 18.0).max(12.0);
    let inner_height = (height - 10.0).max(16.0);
    let frame = egui::Frame::none()
        .fill(theme::input_bg())
        .stroke(Stroke::new(1.0_f32, theme::border_strong()))
        .rounding(Rounding::same(theme::radius::SM))
        .inner_margin(Margin::symmetric(9.0, 5.0));
    let (response, frame_rect) = ui
        .allocate_ui_with_layout(
            Vec2::new(reserved_width, height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let frame_out = frame.show(ui, |ui| {
                    let edit = if multiline {
                        egui::TextEdit::multiline(value).desired_rows(2)
                    } else {
                        egui::TextEdit::singleline(value)
                    };
                    let edit = edit
                        .frame(false)
                        .hint_text(RichText::new(hint).color(theme::faint()))
                        .font(font.clone())
                        .desired_width(f32::INFINITY)
                        .margin(Margin::symmetric(0.0, 0.0));
                    let mut password_layouter = |ui: &egui::Ui, text: &str, wrap_width: f32| {
                        // A custom layouter receives the raw text (egui only
                        // masks in its default layouter), so mask every char
                        // here. `password(true)` still blocks copying.
                        let stars: String = text.chars().map(|_| '*').collect();
                        let job = egui::text::LayoutJob::simple(
                            stars,
                            font.clone(),
                            theme::text(),
                            wrap_width,
                        );
                        ui.fonts(|fonts| fonts.layout_job(job))
                    };
                    let edit = if password {
                        edit.password(true).layouter(&mut password_layouter)
                    } else {
                        edit
                    };
                    ui.add_sized([inner_width, inner_height], edit)
                });
                (frame_out.inner, frame_out.response.rect)
            },
        )
        .inner;
    if response.has_focus() {
        ui.painter().rect_stroke(
            frame_rect,
            Rounding::same(theme::radius::SM),
            Stroke::new(2.0_f32, theme::accent()),
        );
    }
    response
}

pub fn text_input(
    ui: &mut Ui,
    value: &mut String,
    hint: &str,
    width: f32,
    height: f32,
    mono: bool,
) -> Response {
    input_impl(ui, value, hint, width, height, mono, false, false)
}

/// Eye toggle for secret inputs. Returns the click response; caller owns the
/// `revealed` boolean (false means the value stays masked with `*`).
pub fn eye_toggle(ui: &mut Ui, revealed: &mut bool, size: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let enabled = ui.is_enabled();
    let label = i18n::tr(if *revealed {
        "隐藏内容"
    } else {
        "显示内容"
    });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    let response = if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    };
    if enabled && response.hovered() {
        ui.painter()
            .rect_filled(rect, Rounding::same(theme::radius::SM), theme::hover_bg());
    }
    let color = if !enabled {
        theme::faint()
    } else if *revealed {
        theme::accent_text()
    } else {
        theme::muted()
    };
    let center = rect.center();
    let width = size * 0.30;
    let height = size * 0.16;
    let mut top = Vec::new();
    let mut bottom = Vec::new();
    let steps = 10;
    for index in 0..=steps {
        let t = (index as f32 / steps as f32) * 2.0 - 1.0;
        let x = center.x + t * width;
        let bulge = height * (1.0 - t * t);
        top.push(Pos2::new(x, center.y - bulge));
        bottom.push(Pos2::new(x, center.y + bulge));
    }
    ui.painter()
        .add(Shape::line(top, Stroke::new(icon_stroke(size), color)));
    ui.painter()
        .add(Shape::line(bottom, Stroke::new(icon_stroke(size), color)));
    ui.painter()
        .circle_filled(center, (size * 0.075).max(1.4), color);
    if !*revealed {
        paint_icon_line(
            ui.painter(),
            &[
                center + Vec2::new(-width * 0.85, height * 1.15),
                center + Vec2::new(width * 0.85, -height * 1.15),
            ],
            Stroke::new(icon_stroke(size), color),
        );
    }
    if enabled && response.has_focus() {
        crate::ui::components::focus_ring(ui.painter(), rect, Rounding::same(theme::radius::SM));
    }
    if enabled && response.clicked() {
        *revealed = !*revealed;
    }
    response.on_hover_text(label)
}

pub fn secret_input(
    ui: &mut Ui,
    value: &mut String,
    hint: &str,
    width: f32,
    height: f32,
    masked: bool,
) -> Response {
    input_impl(ui, value, hint, width, height, true, masked, false)
}

pub fn multiline_input(
    ui: &mut Ui,
    value: &mut String,
    hint: &str,
    width: f32,
    height: f32,
) -> Response {
    input_impl(ui, value, hint, width, height, false, false, true)
}

/// Folder glyph: tab + body with a front-panel shade line so it reads as a
/// folder at 12px, not a plain blue rectangle.
pub fn paint_folder(painter: &egui::Painter, rect: Rect, color: Color32) {
    let w = rect.width();
    let h = rect.height();
    // Back panel + tab.
    let back = Rect::from_min_max(
        Pos2::new(rect.left(), rect.top() + h * 0.16),
        Pos2::new(rect.right(), rect.bottom()),
    );
    painter.rect_filled(back, Rounding::same(2.0), theme::alpha(color, 150));
    let tab = Rect::from_min_max(
        Pos2::new(rect.left(), rect.top() + h * 0.08),
        Pos2::new(rect.left() + w * 0.46, rect.top() + h * 0.30),
    );
    painter.rect_filled(tab, Rounding::same(2.0), theme::alpha(color, 150));
    // Front panel, slightly lower and full strength, with a top edge line.
    let front = Rect::from_min_max(
        Pos2::new(rect.left(), rect.top() + h * 0.34),
        rect.right_bottom(),
    );
    painter.rect_filled(front, Rounding::same(2.0), color);
    painter.line_segment(
        [
            Pos2::new(front.left() + 1.0, front.top() + 0.75),
            Pos2::new(front.right() - 1.0, front.top() + 0.75),
        ],
        Stroke::new(1.0_f32, theme::alpha(Color32::WHITE, 70)),
    );
}

/// File glyph: outline document with folded corner (line style, matching the
/// rest of the icon set) instead of a solid block with a background patch.
pub fn paint_file(painter: &egui::Painter, rect: Rect, color: Color32) {
    let body = Rect::from_min_max(
        Pos2::new(
            rect.left() + rect.width() * 0.18,
            rect.top() + rect.height() * 0.06,
        ),
        Pos2::new(
            rect.right() - rect.width() * 0.18,
            rect.bottom() - rect.height() * 0.06,
        ),
    );
    let fold = body.width() * 0.36;
    let stroke = Stroke::new(icon_stroke(rect.height()), color);
    let outline = vec![
        body.left_top(),
        Pos2::new(body.right() - fold, body.top()),
        Pos2::new(body.right(), body.top() + fold),
        body.right_bottom(),
        body.left_bottom(),
    ];
    painter.add(Shape::closed_line(outline.clone(), stroke));
    for point in &outline {
        painter.circle_filled(*point, stroke.width * 0.5, color);
    }
    paint_icon_line(
        painter,
        &[
            Pos2::new(body.right() - fold, body.top()),
            Pos2::new(body.right() - fold, body.top() + fold),
            Pos2::new(body.right(), body.top() + fold),
        ],
        Stroke::new(icon_stroke(rect.height()) * 0.85, color),
    );
}

/// Favorite star drawn as a vector polygon (the ★/☆ glyphs render at
/// inconsistent weight/size across platform fonts).
pub fn paint_star(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    filled: bool,
    color: Color32,
) {
    let mut points = Vec::with_capacity(10);
    for i in 0..10 {
        let r = if i % 2 == 0 { radius } else { radius * 0.45 };
        let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        points.push(Pos2::new(
            center.x + r * angle.cos(),
            center.y + r * angle.sin(),
        ));
    }
    if filled {
        painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
    } else {
        let stroke = Stroke::new(icon_stroke(radius * 2.0), color);
        painter.add(Shape::closed_line(points.clone(), stroke));
        for point in &points {
            painter.circle_filled(*point, stroke.width * 0.5, color);
        }
    }
}

pub fn section_header(ui: &mut Ui, title: &str, subtitle: &str) {
    // Not horizontal_centered: that allocates the full available height,
    // which inside a ScrollArea pushes everything below it off-screen.
    ui.horizontal(|ui| {
        let _ = dot(ui, theme::accent(), 2.0);
        ui.label(
            RichText::new(title)
                .font(theme::heading_font(14.0))
                .color(theme::text()),
        );
        if !subtitle.is_empty() {
            ui.label(RichText::new(subtitle).size(10.0).color(theme::muted()));
        }
    });
}

/// Single-row summary replacing the old 82px metric cards. Details stay
/// available as hover text instead of taking permanent vertical space.
pub fn compact_metric_strip(ui: &mut Ui, metrics: &[(&str, &str, &str, Color32)]) {
    egui::Frame::none()
        .fill(theme::panel())
        .stroke(Stroke::new(1.0_f32, theme::border()))
        .rounding(Rounding::same(theme::radius::SM))
        .inner_margin(Margin::symmetric(12.0, 6.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                for (index, (label, value, hint, color)) in metrics.iter().enumerate() {
                    if index > 0 {
                        ui.add_space(4.0);
                        let (divider, _) =
                            ui.allocate_exact_size(Vec2::new(1.0, 14.0), Sense::hover());
                        ui.painter().rect_filled(divider, 0.0, theme::border());
                        ui.add_space(4.0);
                    }
                    let (dot, _) = ui.allocate_exact_size(Vec2::new(9.0, 9.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 2.2, *color);
                    let label_response =
                        ui.label(RichText::new(*label).size(10.0).color(theme::muted()));
                    if !hint.is_empty() {
                        label_response.on_hover_text(*hint);
                    }
                    ui.label(
                        RichText::new(*value)
                            .font(theme::heading_font(14.0))
                            .color(theme::text()),
                    );
                }
            });
        });
}

/// Full-width hero header for the resource-center modals (Skills / Knowledge).
/// Returns true when the user clicked the top-right close control.
pub fn studio_header(
    ui: &mut Ui,
    width: f32,
    _glyph: &str,
    _eyebrow: &str,
    title: &str,
    subtitle: &str,
    _accent: Color32,
) -> bool {
    // shadcn dialog header: plain title + description + ghost close. The
    // legacy letter-tile / eyebrow hero was intentionally removed.
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 78.0), Sense::hover());
    let p = ui.painter().with_clip_rect(rect);
    p.rect_filled(
        rect,
        Rounding {
            nw: 12.0,
            ne: 12.0,
            sw: 0.0,
            se: 0.0,
        },
        theme::bg(),
    );
    let p = p.with_clip_rect(Rect::from_min_max(
        rect.min,
        Pos2::new(rect.right() - 52.0, rect.bottom()),
    ));
    p.text(
        Pos2::new(rect.left() + 20.0, rect.top() + 28.0),
        Align2::LEFT_CENTER,
        title,
        theme::heading_font(20.0),
        theme::text(),
    );
    p.text(
        Pos2::new(rect.left() + 20.0, rect.top() + 53.0),
        Align2::LEFT_CENTER,
        subtitle,
        FontId::proportional(11.0),
        theme::muted(),
    );
    p.rect_filled(
        Rect::from_min_size(
            Pos2::new(rect.left(), rect.bottom() - 1.0),
            Vec2::new(rect.width(), 1.0),
        ),
        0.0,
        theme::border(),
    );
    let close_rect = Rect::from_min_size(
        Pos2::new(rect.right() - 44.0, rect.top() + 13.0),
        Vec2::new(28.0, 28.0),
    );
    let response = ui.interact(
        close_rect,
        ui.id().with(("studio-close", title)),
        Sense::click(),
    );
    let enabled = ui.is_enabled();
    let label = i18n::tr("关闭 (Esc)");
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if hovered || pressed {
        let fill = if pressed {
            theme::selection()
        } else {
            theme::hover_bg()
        };
        p.rect_filled(close_rect, Rounding::same(theme::radius::SM), fill);
    }
    paint_button_icon(
        &p,
        ButtonIcon::Close,
        close_rect.center(),
        16.0,
        if hovered || pressed {
            theme::text()
        } else {
            theme::muted()
        },
    );
    if enabled && response.has_focus() {
        crate::ui::components::focus_ring(&p, close_rect, Rounding::same(theme::radius::SM));
    }
    let response = response.on_hover_text(label);
    let response = if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    };
    response.clicked()
}

/// Rounded search box used by the resource-center pages and workspace sidebar.
pub fn search_box(ui: &mut Ui, value: &mut String, hint: &str) -> Response {
    let frame = egui::Frame::none()
        .fill(theme::input_bg())
        .stroke(Stroke::new(1.0_f32, theme::border_strong()))
        .rounding(Rounding::same(theme::radius::SM))
        .inner_margin(Margin::symmetric(9.0, 5.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let _ = search_icon(ui, theme::faint());
                ui.add(
                    egui::TextEdit::singleline(value)
                        .frame(false)
                        .hint_text(RichText::new(hint).color(theme::faint()))
                        .font(theme::body_font(12.0))
                        .margin(Margin::symmetric(0.0, 0.0))
                        .desired_width(f32::INFINITY),
                )
            })
            .inner
        });
    let response = frame.inner;
    if response.has_focus() {
        ui.painter().rect_stroke(
            frame.response.rect,
            Rounding::same(theme::radius::SM),
            Stroke::new(2.0_f32, theme::focus_ring()),
        );
    }
    response
}

/// Modal width never exceeds the screen (minus a 16px gutter per side),
/// so fixed-width dialogs stay reachable in narrow windows.
fn modal_width(width: f32, screen_width: f32) -> f32 {
    width.min((screen_width - 32.0).max(280.0))
}

pub fn modal<R>(ctx: &egui::Context, id: &str, width: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    modal_impl(ctx, id, width, None, add)
}

/// Compact modal for short content (e.g. a type picker): caps the height
/// instead of stretching the scroll area to the full screen height.
pub fn modal_compact<R>(
    ctx: &egui::Context,
    id: &str,
    width: f32,
    max_height: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    modal_impl(ctx, id, width, Some(max_height), add)
}

fn modal_impl<R>(
    ctx: &egui::Context,
    id: &str,
    width: f32,
    max_height: Option<f32>,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new((id, "overlay")))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let _ = ui.allocate_rect(screen, Sense::click());
            // 40% scrim in both themes; the workspace stays present behind
            // the dialog instead of feeling like a separate app.
            let veil = theme::overlay();
            ui.painter().rect_filled(screen, Rounding::same(0.0), veil);
        });
    let shadow = egui::epaint::Shadow {
        offset: Vec2::new(0.0, 16.0),
        blur: 44.0,
        spread: 0.0,
        color: Color32::from_black_alpha(95),
    };
    egui::Area::new(egui::Id::new((id, "body")))
        .order(egui::Order::Tooltip)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(theme::modal_bg())
                .stroke(Stroke::new(1.0_f32, theme::border()))
                .rounding(Rounding::same(theme::radius::XL))
                .shadow(shadow)
                .show(ui, |ui| {
                    ui.set_width(modal_width(width, screen.width()));
                    // min_scrolled_height matters: inside an auto-sizing
                    // Area the available height is last frame's size, so a
                    // plain max_height ScrollArea can never grow past its
                    // first-frame height and clips the footer buttons.
                    let scroll_max = max_height
                        .map(|h| h.min((screen.height() - 32.0).max(240.0)))
                        .unwrap_or_else(|| (screen.height() - 32.0).max(240.0));
                    egui::ScrollArea::vertical()
                        .id_salt((id, "modal-scroll"))
                        .max_height(scroll_max)
                        .min_scrolled_height(scroll_max)
                        .auto_shrink([false, true])
                        .show(ui, |ui| add(ui))
                        .inner
                })
                .inner
        })
        .inner
}

/// A page-like sheet for the sidebar destinations. It leaves the sidebar
/// uncovered and clickable so those destinations behave like navigation
/// instead of dead-ending in a modal. The rest of the workspace still gets a
/// click shield (the body sits in Tooltip order) while a sheet is open.
pub fn page_modal<R>(
    ctx: &egui::Context,
    id: &str,
    width: f32,
    sidebar_width: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let screen = ctx.screen_rect();
    let hit_rect = Rect::from_min_max(
        Pos2::new(screen.left() + sidebar_width, screen.top()),
        screen.max,
    );
    egui::Area::new(egui::Id::new((id, "overlay")))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let _ = ui.allocate_rect(hit_rect, Sense::click());
            // The workbench panels are not drawn while a page is open, so the
            // sheet sits on the bare paper canvas like the prototype view;
            // no dimming veil is needed. The hit rect still shields the
            // canvas while the sidebar keeps its click-through navigation.
        });
    let shadow = egui::epaint::Shadow {
        offset: Vec2::new(0.0, 16.0),
        blur: 44.0,
        spread: 0.0,
        color: Color32::from_black_alpha(95),
    };
    egui::Area::new(egui::Id::new((id, "body")))
        .order(egui::Order::Tooltip)
        .anchor(Align2::CENTER_CENTER, [sidebar_width * 0.5, 0.0])
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(theme::modal_bg())
                .stroke(Stroke::new(1.0_f32, theme::border()))
                .rounding(Rounding::same(theme::radius::XL))
                .shadow(shadow)
                .show(ui, |ui| {
                    ui.set_width(modal_width(width, screen.width() - sidebar_width));
                    egui::ScrollArea::vertical()
                        .id_salt((id, "page-modal-scroll"))
                        .max_height((screen.height() - 32.0).max(240.0))
                        .min_scrolled_height((screen.height() - 32.0).max(240.0))
                        .auto_shrink([false, true])
                        .show(ui, |ui| add(ui))
                        .inner
                })
                .inner
        })
        .inner
}

/// A full main-column page surface used by ports of the prototype's `.view`.
/// It is positioned below the 44px top bar and to the right of the 212px rail,
/// owns the whole remaining canvas, and scrolls vertically by itself. Unlike
/// `page_modal` it has no card, border, shadow or veil.
pub fn page_view<R>(
    ctx: &egui::Context,
    id: &str,
    sidebar_width: f32,
    top_height: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let screen = ctx.screen_rect();
    let page = Rect::from_min_max(
        Pos2::new(screen.left() + sidebar_width, screen.top() + top_height),
        screen.max,
    );
    egui::Area::new(egui::Id::new((id, "calm-view")))
        .order(egui::Order::Middle)
        .fixed_pos(page.min)
        .show(ctx, |ui| {
            ui.set_width(page.width());
            ui.set_min_height(page.height());
            ui.set_clip_rect(page);
            ui.painter().rect_filled(page, 0.0, theme::bg());
            egui::ScrollArea::vertical()
                .id_salt((id, "calm-view-scroll"))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(page.width());
                    add(ui)
                })
                .inner
        })
        .inner
}

/// Draw the small window buttons used by the custom title bar.
pub fn window_button(ui: &mut Ui, icon: ButtonIcon, close: bool, label: &str) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(34.0, theme::control::MD), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    let hovered = response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    if hovered || pressed {
        let fill = if pressed && close {
            theme::alpha(theme::danger(), 56)
        } else if pressed {
            theme::selection()
        } else if close {
            theme::alpha(theme::danger(), 36)
        } else {
            theme::hover_bg()
        };
        ui.painter()
            .rect_filled(rect, Rounding::same(theme::radius::SM), fill);
    }
    let color = if (hovered || pressed) && close {
        theme::danger()
    } else if hovered || pressed {
        theme::text()
    } else {
        theme::muted()
    };
    paint_button_icon(ui.painter(), icon, rect.center(), 14.0, color);
    if enabled && response.has_focus() {
        crate::ui::components::focus_ring(ui.painter(), rect, Rounding::same(theme::radius::SM));
    }
    response.on_hover_text(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_button_frame_with_output(
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> (Response, egui::FullOutput) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 200.0))),
            events,
            ..Default::default()
        };
        let mut response = None;
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                response = Some(button(ui, "测试按钮", Btn::Primary));
            });
        });
        (
            response.expect("the button is laid out in the frame"),
            output,
        )
    }

    fn run_button_frame(ctx: &egui::Context, events: Vec<egui::Event>) -> Response {
        run_button_frame_with_output(ctx, events).0
    }

    fn paints_focus_ring(output: &egui::FullOutput) -> bool {
        fn contains_ring(shape: &egui::epaint::Shape, color: Color32) -> bool {
            match shape {
                egui::epaint::Shape::Rect(rect) => {
                    rect.stroke.width >= 2.0 && rect.stroke.color == color
                }
                egui::epaint::Shape::Vec(shapes) => {
                    shapes.iter().any(|shape| contains_ring(shape, color))
                }
                _ => false,
            }
        }
        let color = theme::focus_ring();
        output
            .shapes
            .iter()
            .any(|shape| contains_ring(&shape.shape, color))
    }

    #[test]
    fn button_palette_keeps_state_changes_distinct() {
        for (index, kind) in [
            Btn::Primary,
            Btn::Ghost,
            Btn::Outline,
            Btn::Subtle,
            Btn::Accent,
            Btn::Danger,
        ]
        .into_iter()
        .enumerate()
        {
            let normal = button_palette(kind, true, false, false);
            let disabled = button_palette(kind, false, false, false);
            assert_eq!(
                disabled.text.a(),
                102,
                "disabled renders at 40% opacity for kind {index}"
            );
            assert_ne!(
                disabled.text, normal.text,
                "disabled must lose normal text emphasis for kind {index}"
            );

            let hovered = button_palette(kind, true, true, false);
            let pressed = button_palette(kind, true, false, true);
            assert_ne!(hovered.fill, normal.fill, "hover fill for kind {index}");
            assert_ne!(pressed.fill, normal.fill, "pressed fill for kind {index}");
            assert_ne!(
                hovered.fill, pressed.fill,
                "hover and pressed fills for kind {index}"
            );
        }
    }

    #[test]
    fn hover_blend_keeps_palette_endpoints_exact() {
        for kind in [
            Btn::Primary,
            Btn::Ghost,
            Btn::Outline,
            Btn::Subtle,
            Btn::Accent,
            Btn::Danger,
        ] {
            let idle = button_palette(kind, true, false, false);
            let hot = button_palette(kind, true, true, false);
            let start = blend_button_palette(&idle, &hot, 0.0);
            let end = blend_button_palette(&idle, &hot, 1.0);
            assert_eq!(start.fill, idle.fill);
            assert_eq!(start.text, idle.text);
            assert_eq!(start.stroke.color, idle.stroke.color);
            assert_eq!(end.fill, hot.fill);
            assert_eq!(end.text, hot.text);
            assert_eq!(end.stroke.color, hot.stroke.color);
        }
    }

    #[test]
    fn focused_custom_button_activates_with_enter_and_space() {
        for key in [egui::Key::Enter, egui::Key::Space] {
            let ctx = egui::Context::default();
            let first = run_button_frame(&ctx, vec![]);
            ctx.memory_mut(|memory| memory.request_focus(first.id));
            let second = run_button_frame(
                &ctx,
                vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            assert!(
                second.clicked(),
                "a focused custom button should activate with {key:?}"
            );
        }
    }

    #[test]
    fn focused_button_paints_a_focus_ring() {
        let ctx = egui::Context::default();
        let (first, idle_output) = run_button_frame_with_output(&ctx, vec![]);
        assert!(!paints_focus_ring(&idle_output));
        ctx.memory_mut(|memory| memory.request_focus(first.id));
        let (focused, focused_output) = run_button_frame_with_output(&ctx, vec![]);
        assert!(focused.has_focus());
        assert!(paints_focus_ring(&focused_output));
    }

    #[test]
    fn every_button_icon_paints_vector_shapes() {
        for icon in [
            ButtonIcon::Plus,
            ButtonIcon::Folder,
            ButtonIcon::Export,
            ButtonIcon::Import,
            ButtonIcon::Tunnel,
            ButtonIcon::Close,
            ButtonIcon::ChevronLeft,
            ButtonIcon::ChevronRight,
            ButtonIcon::Minimize,
            ButtonIcon::Maximize,
            ButtonIcon::Minus,
        ] {
            let ctx = egui::Context::default();
            let input = || egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 200.0))),
                ..Default::default()
            };
            let empty = ctx.run(input(), |ctx| {
                egui::CentralPanel::default().show(ctx, |_| {});
            });
            let mut response = None;
            let painted = ctx.run(input(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    response = Some(icon_button(ui, icon, "icon"));
                });
            });
            assert!(response.is_some());
            assert!(
                painted.shapes.len() > empty.shapes.len(),
                "icon_button should paint shapes for every ButtonIcon"
            );
        }
    }

    fn key_event(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn run_segmented_frame(
        ctx: &egui::Context,
        value: &mut u8,
        events: Vec<egui::Event>,
    ) -> (bool, egui::Id, egui::FullOutput) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 200.0))),
            events,
            ..Default::default()
        };
        let mut changed = false;
        let mut group_id = None;
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                group_id = Some(ui.next_auto_id());
                changed = segmented(ui, &mut *value, &[(0u8, "一"), (1, "二"), (2, "三")]);
            });
        });
        (
            changed,
            group_id.expect("the segmented control is laid out in the frame"),
            output,
        )
    }

    #[test]
    fn modal_width_clamps_to_narrow_screens() {
        assert_eq!(modal_width(780.0, 1120.0), 780.0);
        assert_eq!(modal_width(780.0, 700.0), 668.0);
        assert_eq!(modal_width(430.0, 400.0), 368.0);
        assert_eq!(modal_width(430.0, 200.0), 280.0);
    }

    #[test]
    fn focused_segment_activates_with_enter_and_space() {
        let ctx = egui::Context::default();
        let mut value = 0u8;
        let (changed, group_id, _) = run_segmented_frame(&ctx, &mut value, vec![]);
        assert!(!changed);
        assert_eq!(value, 0);

        let second = group_id.with(("segment", 1usize));
        ctx.memory_mut(|memory| memory.request_focus(second));
        let (changed, _, _) =
            run_segmented_frame(&ctx, &mut value, vec![key_event(egui::Key::Enter)]);
        assert!(changed, "Enter on a focused segment should select it");
        assert_eq!(value, 1);
        assert!(ctx.memory(|memory| memory.has_focus(second)));

        let third = group_id.with(("segment", 2usize));
        ctx.memory_mut(|memory| memory.request_focus(third));
        let (changed, _, _) =
            run_segmented_frame(&ctx, &mut value, vec![key_event(egui::Key::Space)]);
        assert!(changed, "Space on a focused segment should select it");
        assert_eq!(value, 2);
        assert!(ctx.memory(|memory| memory.has_focus(third)));
    }

    #[test]
    fn focused_segment_paints_a_focus_ring() {
        let ctx = egui::Context::default();
        let mut value = 0u8;
        let (_, group_id, idle) = run_segmented_frame(&ctx, &mut value, vec![]);
        assert!(!paints_focus_ring(&idle));
        let second = group_id.with(("segment", 1usize));
        ctx.memory_mut(|memory| memory.request_focus(second));
        let (_, _, focused) = run_segmented_frame(&ctx, &mut value, vec![]);
        assert!(ctx.memory(|memory| memory.has_focus(second)));
        assert!(paints_focus_ring(&focused));
    }
}
