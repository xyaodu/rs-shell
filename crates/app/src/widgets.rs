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

pub fn search_icon(ui: &mut Ui, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
    let center = rect.center() - Vec2::new(1.0, 1.0);
    ui.painter()
        .circle_stroke(center, 4.2, Stroke::new(1.2_f32, color));
    ui.painter().line_segment(
        [center + Vec2::new(3.1, 3.1), center + Vec2::new(6.4, 6.4)],
        Stroke::new(1.2_f32, color),
    );
    response
}

pub fn dot(ui: &mut Ui, color: Color32, radius: f32) -> Response {
    let size = Vec2::splat(radius * 2.0 + 4.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    paint_dot(ui.painter(), rect.center(), radius, color);
    response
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
    let font = FontId::proportional(font_size);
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
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let (mut fill, mut stroke, mut text) = match kind {
        Btn::Primary => (
            theme::accent_bright(),
            Stroke::new(1.0_f32, theme::alpha(theme::accent(), 180)),
            theme::on_accent(),
        ),
        Btn::Ghost => (
            theme::input_bg(),
            Stroke::new(1.0_f32, theme::border()),
            theme::text_dim(),
        ),
        Btn::Outline => (
            Color32::TRANSPARENT,
            Stroke::new(1.0_f32, theme::border()),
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
    if !enabled {
        fill = match kind {
            Btn::Primary => theme::accent_dim(),
            _ => fill,
        };
        text = theme::faint();
        stroke.color = theme::soft();
    } else if pressed {
        match kind {
            Btn::Primary => fill = theme::accent_dark(),
            Btn::Subtle => fill = theme::selection(),
            _ => fill = mix(fill, theme::accent(), 0.18),
        }
    } else if hovered {
        match kind {
            Btn::Primary => fill = mix(theme::accent_bright(), Color32::WHITE, 0.10),
            Btn::Ghost | Btn::Outline => {
                fill = theme::hover_bg();
                stroke.color = theme::accent_dim();
                text = theme::text();
            }
            Btn::Subtle => {
                fill = theme::hover_bg();
                text = theme::text();
            }
            Btn::Accent | Btn::Danger => fill = mix(fill, theme::accent(), 0.10),
        }
    }
    let rounding = Rounding::same(6.0);
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, rounding, fill);
    }
    if stroke != Stroke::NONE {
        ui.painter().rect_stroke(rect, rounding, stroke);
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font,
        if enabled { text } else { theme::faint() },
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
            let stroke = Stroke::new(1.6_f32, color);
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
            let stroke = Stroke::new(1.55_f32, color);
            let left = center.x - size * 0.41;
            let right = center.x + size * 0.41;
            let bottom = center.y + size * 0.43;
            let tray_top = center.y + size * 0.10;
            painter.line_segment(
                [Pos2::new(left, tray_top), Pos2::new(left, bottom)],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(left, bottom),
                    Pos2::new(right, bottom),
                ],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(right, bottom), Pos2::new(right, tray_top)],
                stroke,
            );
            let (shaft_top, shaft_bottom, tip_y) = if matches!(icon, ButtonIcon::Export) {
                (center.y + size * 0.14, center.y - size * 0.45, center.y - size * 0.45)
            } else {
                (center.y - size * 0.45, center.y + size * 0.24, center.y + size * 0.24)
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
            let stroke = Stroke::new(1.55_f32, color);
            let left = center.x - size * 0.42;
            let right = center.x + size * 0.42;
            let top = center.y - size * 0.17;
            let bottom = center.y + size * 0.17;
            painter.line_segment(
                [Pos2::new(left, top), Pos2::new(right, top)],
                stroke,
            );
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
            painter.line_segment(
                [Pos2::new(right, bottom), Pos2::new(left, bottom)],
                stroke,
            );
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
    let font = FontId::proportional(font_size);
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
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let (mut fill, mut stroke, mut text) = match kind {
        Btn::Primary => (
            theme::accent_bright(),
            Stroke::new(1.0_f32, theme::alpha(theme::accent(), 180)),
            theme::on_accent(),
        ),
        Btn::Ghost => (
            theme::input_bg(),
            Stroke::new(1.0_f32, theme::border()),
            theme::text_dim(),
        ),
        Btn::Outline => (
            Color32::TRANSPARENT,
            Stroke::new(1.0_f32, theme::border()),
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
    if !enabled {
        fill = match kind {
            Btn::Primary => theme::accent_dim(),
            _ => fill,
        };
        text = theme::faint();
        stroke.color = theme::soft();
    } else if pressed {
        match kind {
            Btn::Primary => fill = theme::accent_dark(),
            Btn::Subtle => fill = theme::selection(),
            _ => fill = mix(fill, theme::accent(), 0.18),
        }
    } else if hovered {
        match kind {
            Btn::Primary => fill = mix(theme::accent_bright(), Color32::WHITE, 0.10),
            Btn::Ghost | Btn::Outline => {
                fill = theme::hover_bg();
                stroke.color = theme::accent_dim();
                text = theme::text();
            }
            Btn::Subtle => {
                fill = theme::hover_bg();
                text = theme::text();
            }
            Btn::Accent | Btn::Danger => fill = mix(fill, theme::accent(), 0.10),
        }
    }
    let rounding = Rounding::same(6.0);
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, rounding, fill);
    }
    if stroke != Stroke::NONE {
        ui.painter().rect_stroke(rect, rounding, stroke);
    }
    let ink = if enabled { text } else { theme::faint() };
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
    button_sized(ui, label, kind, 27.0, 12.0)
}

pub fn small_button(ui: &mut Ui, label: &str, kind: Btn) -> Response {
    button_sized(ui, label, kind, 23.0, 11.0)
}

pub fn icon_button(ui: &mut Ui, glyph: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    let enabled = ui.is_enabled();
    if enabled && response.hovered() {
        ui.painter()
            .rect_filled(rect, Rounding::same(5.0), theme::hover_bg());
    }
    let color = if !enabled {
        theme::faint()
    } else if response.hovered() {
        theme::text()
    } else {
        theme::muted()
    };
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(20.0),
        color,
    );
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
    ui.painter().rect_filled(rect, Rounding::same(9.0), bg);
    ui.painter()
        .rect_stroke(rect, Rounding::same(9.0), Stroke::new(1.0_f32, border));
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
    let font = FontId::proportional(10.5);
    let width = ui.fonts(|fonts| {
        fonts
            .layout_no_wrap(text.to_owned(), font.clone(), fg)
            .size()
            .x
    }) + 14.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width.max(26.0), 23.0), Sense::hover());
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, Rounding::same(6.0), bg);
    }
    if let Some(border) = border {
        ui.painter()
            .rect_stroke(rect, Rounding::same(6.0), Stroke::new(1.0_f32, border));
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
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 23.0), Sense::hover());
    ui.painter().rect_filled(rect, Rounding::same(12.0), bg);
    if let Some(border) = border {
        ui.painter()
            .rect_stroke(rect, Rounding::same(12.0), Stroke::new(1.0_f32, border));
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
        .rect_filled(rect, Rounding::same(4.0), theme::input_bg());
    ui.painter().rect_stroke(
        rect,
        Rounding::same(4.0),
        Stroke::new(1.0_f32, theme::soft()),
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
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::click());
    let enabled = ui.is_enabled();
    let hovered = enabled && response.hovered();
    let box_rect = Rect::from_min_size(
        Pos2::new(rect.left(), rect.center().y - 6.0),
        Vec2::splat(12.0),
    );
    ui.painter().rect_filled(
        box_rect,
        Rounding::same(3.0),
        if *checked {
            theme::alpha(theme::accent(), 46)
        } else {
            theme::input_bg()
        },
    );
    ui.painter().rect_stroke(
        box_rect,
        Rounding::same(3.0),
        Stroke::new(
            1.0_f32,
            if *checked {
                theme::alpha(theme::accent(), 170)
            } else if hovered {
                theme::alpha(theme::accent(), 110)
            } else {
                theme::alpha(theme::accent(), 70)
            },
        ),
    );
    if *checked {
        let stroke = Stroke::new(1.6_f32, theme::accent_text());
        let p1 = Pos2::new(box_rect.left() + 2.6, box_rect.center().y);
        let p2 = Pos2::new(box_rect.left() + 5.2, box_rect.bottom() - 3.2);
        let p3 = Pos2::new(box_rect.right() - 2.4, box_rect.top() + 3.0);
        ui.painter().line_segment([p1, p2], stroke);
        ui.painter().line_segment([p2, p3], stroke);
    }
    ui.painter().text(
        Pos2::new(rect.left() + 19.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        if !enabled {
            theme::faint()
        } else if hovered {
            theme::text()
        } else {
            theme::text_dim()
        },
    );
    if response.clicked() && enabled {
        *checked = !*checked;
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Compact segmented control. Returns true when the selection changed.
pub fn segmented<T: Copy + PartialEq>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let font = FontId::proportional(11.5);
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
    let height = 26.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(total_width, height), Sense::click());
    ui.painter()
        .rect_filled(rect, Rounding::same(7.0), theme::input_bg());
    ui.painter().rect_stroke(
        rect,
        Rounding::same(7.0),
        Stroke::new(1.0_f32, theme::soft()),
    );
    let pointer = ui.ctx().pointer_interact_pos();
    let mut offset = rect.left() + 2.0;
    let mut changed = false;
    for ((option, label), width) in options.iter().zip(widths.iter()) {
        let item_rect = Rect::from_min_size(
            Pos2::new(offset, rect.top() + 2.0),
            Vec2::new(*width, height - 4.0),
        );
        let active = *option == *value;
        let hovered = response.hovered() && pointer.map(|p| item_rect.contains(p)).unwrap_or(false);
        if active {
            ui.painter()
                .rect_filled(item_rect, Rounding::same(5.0), theme::panel_alt());
            ui.painter().rect_stroke(
                item_rect,
                Rounding::same(5.0),
                Stroke::new(1.0_f32, theme::alpha(theme::accent(), 90)),
            );
        } else if hovered {
            ui.painter()
                .rect_filled(item_rect, Rounding::same(5.0), theme::hover_bg());
        }
        let color = if active {
            theme::text()
        } else if hovered {
            theme::text()
        } else {
            theme::muted()
        };
        ui.painter().text(
            item_rect.center(),
            Align2::CENTER_CENTER,
            *label,
            font.clone(),
            color,
        );
        offset += width;
    }
    if response.clicked() && ui.is_enabled() {
        if let Some(pointer) = pointer {
            let mut offset = rect.left() + 2.0;
            for ((option, _), width) in options.iter().zip(widths.iter()) {
                let item_rect = Rect::from_min_size(
                    Pos2::new(offset, rect.top() + 2.0),
                    Vec2::new(*width, height - 4.0),
                );
                if item_rect.contains(pointer) {
                    if *value != *option {
                        *value = *option;
                        changed = true;
                    }
                    break;
                }
                offset += width;
            }
        }
    }
    if response.hovered() && ui.is_enabled() {
        response.on_hover_cursor(egui::CursorIcon::PointingHand);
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
        FontId::proportional(12.5)
    };
    let reserved_width = width.max(24.0);
    let inner_width = (reserved_width - 20.0).max(12.0);
    let inner_height = (height - 10.0).max(16.0);
    let frame = egui::Frame::none()
        .fill(theme::input_bg())
        .stroke(Stroke::new(1.0_f32, theme::border()))
        .rounding(Rounding::same(8.0))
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
                    let mut password_layouter = |ui: &egui::Ui,
                                                text: &str,
                                                wrap_width: f32| {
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
            Rounding::same(8.0),
            Stroke::new(1.0_f32, theme::accent()),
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
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.hovered() {
        ui.painter().rect_filled(rect, Rounding::same(8.0), theme::hover_bg());
    }
    let color = if *revealed {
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
    ui.painter().add(Shape::line(top, Stroke::new(1.25_f32, color)));
    ui.painter().add(Shape::line(bottom, Stroke::new(1.25_f32, color)));
    ui.painter()
        .circle_filled(center, (size * 0.075).max(1.4), color);
    if !*revealed {
        ui.painter().line_segment(
            [
                center + Vec2::new(-width * 0.8, height * 0.85),
                center + Vec2::new(width * 0.8, -height * 0.85),
            ],
            Stroke::new(1.45_f32, color),
        );
    }
    if response.clicked() {
        *revealed = !*revealed;
    }
    response.on_hover_text(if *revealed {
        i18n::tr("隐藏内容")
    } else {
        i18n::tr("显示内容")
    })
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

/// Minimal flat toggle switch used for SFTP / panel visibility controls.
#[allow(dead_code)]
pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(Vec2::new(30.0, 16.0), Sense::click());
    if response.hovered() {
        response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    let t = ui.ctx().animate_bool(response.id, *on);
    let radius = rect.height() * 0.5;
    let track = mix(theme::soft(), theme::accent(), t);
    ui.painter()
        .rect_filled(rect, Rounding::same(radius), track);
    ui.painter().rect_stroke(
        rect,
        Rounding::same(radius),
        Stroke::new(
            1.0_f32,
            if *on {
                theme::accent()
            } else {
                theme::border()
            },
        ),
    );
    let knob_x = rect.left() + radius + (rect.width() - rect.height()) * t;
    ui.painter().circle_filled(
        egui::pos2(knob_x, rect.center().y),
        radius - 2.2,
        if *on {
            theme::canvas()
        } else {
            theme::text_dim()
        },
    );
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response
}

pub fn paint_folder(painter: &egui::Painter, rect: Rect, color: Color32) {
    let body = Rect::from_min_max(
        Pos2::new(rect.left(), rect.top() + rect.height() * 0.28),
        rect.right_bottom(),
    );
    painter.rect_filled(body, Rounding::same(1.5), color);
    let tab = Rect::from_min_max(
        Pos2::new(rect.left(), rect.top() + rect.height() * 0.12),
        Pos2::new(
            rect.left() + rect.width() * 0.48,
            rect.top() + rect.height() * 0.36,
        ),
    );
    painter.rect_filled(tab, Rounding::same(1.5), color);
}

pub fn paint_file(painter: &egui::Painter, rect: Rect, color: Color32) {
    let body = Rect::from_min_max(
        Pos2::new(
            rect.left() + rect.width() * 0.16,
            rect.top() + rect.height() * 0.08,
        ),
        Pos2::new(
            rect.right() - rect.width() * 0.12,
            rect.bottom() - rect.height() * 0.08,
        ),
    );
    painter.rect_filled(body, Rounding::same(1.5), color);
    let folded = Rect::from_min_max(
        Pos2::new(body.right() - body.width() * 0.38, body.top()),
        Pos2::new(body.right(), body.top() + body.height() * 0.28),
    );
    painter.rect_filled(
        folded,
        Rounding::same(1.0),
        theme::alpha(theme::input_bg(), 220),
    );
}

pub fn section_header(ui: &mut Ui, title: &str, subtitle: &str) {
    ui.horizontal(|ui| {
        let _ = dot(ui, theme::accent(), 2.0);
        ui.label(
            RichText::new(title)
                .font(theme::heading_font(14.5))
                .color(theme::text()),
        );
        if !subtitle.is_empty() {
            ui.label(RichText::new(subtitle).size(10.5).color(theme::muted()));
        }
    });
}

/// Single-row summary replacing the old 82px metric cards. Details stay
/// available as hover text instead of taking permanent vertical space.
pub fn compact_metric_strip(
    ui: &mut Ui,
    metrics: &[(&str, &str, &str, Color32)],
) {
    egui::Frame::none()
        .fill(theme::panel())
        .stroke(Stroke::new(1.0_f32, theme::border()))
        .rounding(Rounding::same(8.0))
        .inner_margin(Margin::symmetric(12.0, 6.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                for (index, (label, value, hint, color)) in metrics.iter().enumerate() {
                    if index > 0 {
                        ui.add_space(12.0);
                        let (divider, _) =
                            ui.allocate_exact_size(Vec2::new(1.0, 14.0), Sense::hover());
                        ui.painter()
                            .rect_filled(divider, 0.0, theme::border());
                        ui.add_space(12.0);
                    }
                    let (dot, _) =
                        ui.allocate_exact_size(Vec2::new(9.0, 9.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 2.2, *color);
                    let label_response = ui.label(
                        RichText::new(*label)
                            .size(10.2)
                            .color(theme::muted()),
                    );
                    if !hint.is_empty() {
                        label_response.on_hover_text(*hint);
                    }
                    ui.label(
                        RichText::new(*value)
                            .font(theme::heading_font(14.5))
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
    p.text(
        Pos2::new(rect.left() + 22.0, rect.top() + 28.0),
        Align2::LEFT_CENTER,
        title,
        theme::heading_font(20.0),
        theme::text(),
    );
    p.text(
        Pos2::new(rect.left() + 22.0, rect.top() + 53.0),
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
    if response.hovered() {
        p.rect_filled(close_rect, Rounding::same(6.0), theme::hover_bg());
    }
    p.text(
        close_rect.center(),
        Align2::CENTER_CENTER,
        "×",
        FontId::proportional(19.0),
        if response.hovered() {
            theme::text()
        } else {
            theme::muted()
        },
    );
    response.on_hover_text(i18n::tr("关闭 (Esc)")).clicked()
}

/// Rounded search box used by the resource-center pages and workspace sidebar.
pub fn search_box(ui: &mut Ui, value: &mut String, hint: &str) -> Response {
    egui::Frame::none()
        .fill(theme::input_bg())
        .stroke(Stroke::new(1.0_f32, theme::border()))
        .rounding(Rounding::same(8.0))
        .inner_margin(Margin::symmetric(9.0, 6.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let _ = search_icon(ui, theme::faint());
                ui.add(
                    egui::TextEdit::singleline(value)
                        .frame(false)
                        .hint_text(RichText::new(hint).color(theme::faint()))
                        .font(theme::body_font(11.0))
                        .margin(Margin::symmetric(0.0, 0.0))
                        .desired_width(f32::INFINITY),
                )
            })
            .inner
        })
        .inner
}

pub fn modal<R>(ctx: &egui::Context, id: &str, width: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new((id, "overlay")))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let _ = ui.allocate_rect(screen, Sense::click());
            // Dialogs use a light neutral veil so the workspace stays present
            // behind them instead of feeling like a separate dark app.
            let veil = if theme::is_light() {
                Color32::from_rgba_premultiplied(0, 0, 0, 96)
            } else {
                theme::overlay()
            };
            ui.painter()
                .rect_filled(screen, Rounding::same(0.0), veil);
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
                .rounding(Rounding::same(12.0))
                .shadow(shadow)
                .show(ui, |ui| {
                    ui.set_width(width);
                    add(ui)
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
                .rounding(Rounding::same(12.0))
                .shadow(shadow)
                .show(ui, |ui| {
                    ui.set_width(width);
                    add(ui)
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
pub fn window_button(ui: &mut Ui, glyph: &str, close: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(34.0, 30.0), Sense::click());
    let hovered = response.hovered();
    if hovered {
        let fill = if close {
            theme::alpha(theme::danger(), 36)
        } else {
            theme::hover_bg()
        };
        ui.painter().rect_filled(rect, Rounding::same(4.0), fill);
    }
    let color = if hovered && close {
        theme::danger()
    } else if hovered {
        theme::text()
    } else {
        theme::muted()
    };
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(17.0),
        color,
    );
    response
}
