//! Shared presentation primitives for the Graphite workbench.
//!
//! Components here are stateless and receive resolved values/colours from the
//! caller. They never read an `App`, `AiPanel` or approval state, and they never
//! send requests. Host code maps domain state into these calls.

use crate::theme;
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Response, Rounding, Stroke, Ui, Vec2};

/// Two-layer status dot: a soft halo plus a crisp centre. The text label is
/// always rendered separately so colour is never the only state signal.
pub fn paint_status_dot(painter: &Painter, center: Pos2, color: Color32, radius: f32) {
    painter.circle_filled(center, radius * 2.0, theme::alpha(color, 24));
    painter.circle_filled(center, radius, color);
}

/// 2px keyboard focus ring with a one-pixel visual gap around the control.
pub fn focus_ring(painter: &Painter, rect: Rect, rounding: Rounding) {
    painter.rect_stroke(
        rect.expand(2.0),
        rounding,
        Stroke::new(2.0_f32, theme::focus_ring()),
    );
}

/// A full-width clickable row with tokenised hover/selected fill and focus
/// treatment. Used by navigation and picker rows that are not built on egui's
/// stock selectable label.
pub fn row_background(ui: &mut Ui, selected: bool, height: f32) -> (Rect, Response) {
    let width = ui.available_width().max(0.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click());
    if selected {
        ui.painter()
            .rect_filled(rect, Rounding::same(theme::radius::SM), theme::selection());
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, Rounding::same(theme::radius::SM), theme::hover_bg());
    }
    if response.has_focus() {
        focus_ring(ui.painter(), rect, Rounding::same(theme::radius::SM));
    }
    (rect, response)
}

/// Line-drawn inbox glyph for empty states: one stroke weight, no fill,
/// so every empty page shares the same quiet illustration style.
fn paint_empty_icon(painter: &Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.5_f32, color);
    let (w, h) = (44.0, 32.0);
    let tray = Rect::from_center_size(center, Vec2::new(w, h));
    // Tray body with a notched top edge.
    let notch = 9.0;
    let points = vec![
        Pos2::new(tray.left(), tray.top() + 8.0),
        Pos2::new(center.x - notch, tray.top() + 8.0),
        Pos2::new(center.x - notch + 4.0, tray.top() + 14.0),
        Pos2::new(center.x + notch - 4.0, tray.top() + 14.0),
        Pos2::new(center.x + notch, tray.top() + 8.0),
        Pos2::new(tray.right(), tray.top() + 8.0),
        Pos2::new(tray.right() - 4.0, tray.bottom()),
        Pos2::new(tray.left() + 4.0, tray.bottom()),
    ];
    painter.add(egui::Shape::closed_line(points, stroke));
    // Lid line above the tray.
    painter.line_segment(
        [
            Pos2::new(tray.left() + 6.0, tray.top()),
            Pos2::new(tray.right() - 6.0, tray.top()),
        ],
        stroke,
    );
}

/// Compact, centred empty state used inside panels and tables: line icon,
/// one sentence, optional hint. Use [`empty_state_action`] when the page
/// offers a primary next step.
pub fn empty_state(ui: &mut Ui, title: &str, hint: &str) {
    let _ = empty_state_action(ui, title, hint, None);
}

/// Empty state with a primary action button. Returns true when the action
/// was clicked. `action_label: None` renders icon + text only.
pub fn empty_state_action(
    ui: &mut Ui,
    title: &str,
    hint: &str,
    action_label: Option<&str>,
) -> bool {
    let mut clicked = false;
    ui.add_space(theme::space::XL);
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(48.0, 36.0), egui::Sense::hover());
        paint_empty_icon(ui.painter(), rect.center(), theme::faint());
        ui.add_space(theme::space::SM);
        ui.label(
            egui::RichText::new(title)
                .font(theme::heading_font(theme::text_size::SUBTITLE))
                .color(theme::text_dim()),
        );
        if !hint.is_empty() {
            ui.add_space(theme::space::XS);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(crate::i18n::tr(hint))
                        .size(theme::text_size::SMALL)
                        .color(theme::muted()),
                )
                .wrap(),
            );
        }
        if let Some(label) = action_label {
            ui.add_space(theme::space::MD);
            clicked = crate::widgets::button(ui, label, crate::widgets::Btn::Primary).clicked();
        }
    });
    ui.add_space(theme::space::XL);
    clicked
}

/// Semantic kind for [`toast`]; colour is the bar + tint, text stays neutral.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Success,
    Warning,
    Danger,
    Info,
}

impl ToastKind {
    fn color(self) -> Color32 {
        match self {
            ToastKind::Success => theme::success(),
            ToastKind::Warning => theme::warning(),
            ToastKind::Danger => theme::danger(),
            ToastKind::Info => theme::info(),
        }
    }
}

/// Bottom-right toast: overlay surface, semantic left bar, message, manual
/// close. The caller owns lifetime (show for ~3s, then stop calling) and
/// stacking (one toast per `id`); returns true when the close button was
/// clicked so the caller can dismiss immediately.
pub fn toast(ctx: &egui::Context, id: &str, kind: ToastKind, message: &str) -> bool {
    let mut closed = false;
    egui::Area::new(egui::Id::new((id, "toast")))
        .order(egui::Order::Foreground)
        .anchor(
            egui::Align2::RIGHT_BOTTOM,
            [-theme::space::LG, -theme::space::LG],
        )
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(theme::bg_overlay())
                .stroke(Stroke::new(1.0_f32, theme::border_subtle()))
                .rounding(Rounding::same(theme::radius::MD))
                .shadow(egui::epaint::Shadow {
                    offset: Vec2::new(0.0, 8.0),
                    blur: 24.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(if theme::is_light() { 28 } else { 90 }),
                })
                .inner_margin(egui::Margin::symmetric(theme::space::MD, theme::space::SM))
                .show(ui, |ui| {
                    ui.set_max_width(360.0);
                    ui.horizontal(|ui| {
                        let (bar, _) =
                            ui.allocate_exact_size(Vec2::new(3.0, 18.0), egui::Sense::hover());
                        ui.painter()
                            .rect_filled(bar, Rounding::same(1.5), kind.color());
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(message)
                                    .size(theme::text_size::BODY)
                                    .color(theme::text_primary()),
                            )
                            .wrap(),
                        );
                        if crate::widgets::icon_button(
                            ui,
                            crate::widgets::ButtonIcon::Close,
                            crate::i18n::tr("关闭"),
                        )
                        .clicked()
                        {
                            closed = true;
                        }
                    });
                });
        });
    closed
}

/// Skeleton placeholder block for loading content (no spinner). Pair with
/// [`skeleton_lines`] for text-shaped loading states.
pub fn skeleton(ui: &mut Ui, width: f32, height: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(width.max(0.0), height.max(0.0)),
        egui::Sense::hover(),
    );
    ui.painter()
        .rect_filled(rect, Rounding::same(theme::radius::XS), theme::soft());
    response
}

/// `lines` skeleton text rows at body line height; the last row is shorter.
pub fn skeleton_lines(ui: &mut Ui, lines: usize) {
    let width = ui.available_width().max(0.0);
    for index in 0..lines {
        let row_width = if index + 1 == lines {
            width * 0.55
        } else {
            width
        };
        skeleton(ui, row_width, theme::text_size::BODY);
        if index + 1 < lines {
            ui.add_space(theme::space::SM);
        }
    }
}

/// Thin (3px) progress bar. `Some(fraction)` clamps to 0..=1; `None` is an
/// indeterminate sliding segment that keeps repainting while shown.
pub fn progress_bar(ui: &mut Ui, fraction: Option<f32>, width: f32) -> Response {
    let width = width.max(0.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 3.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, Rounding::same(1.5), theme::soft());
    let fill = match fraction {
        Some(fraction) => {
            let filled = width * fraction.clamp(0.0, 1.0);
            Rect::from_min_size(rect.min, Vec2::new(filled, rect.height()))
        }
        None => {
            ui.ctx().request_repaint();
            let t = (ui.ctx().input(|input| input.time) % 1.2) / 1.2;
            let segment = width * 0.35;
            let x = rect.left() - segment + (width + segment) * t as f32;
            Rect::from_min_max(
                Pos2::new(x.max(rect.left()), rect.top()),
                Pos2::new((x + segment).min(rect.right()), rect.bottom()),
            )
        }
    };
    if fill.width() > 0.0 {
        ui.painter()
            .rect_filled(fill, Rounding::same(1.5), theme::accent());
    }
    response
}

/// Surface frame used by cards and menus. `overlay` raises the fill and shadow
/// for popovers; decorative hairlines use `theme::border()`.
pub fn card_frame(overlay: bool) -> egui::Frame {
    let mut frame = egui::Frame::none()
        .fill(if overlay {
            theme::modal_bg()
        } else {
            theme::panel()
        })
        .stroke(Stroke::new(1.0_f32, theme::border()))
        .rounding(Rounding::same(theme::radius::MD))
        .inner_margin(egui::Margin::same(theme::space::MD));
    if overlay {
        frame = frame.shadow(egui::epaint::Shadow {
            offset: Vec2::new(0.0, 8.0),
            blur: 24.0,
            spread: 0.0,
            color: Color32::from_black_alpha(if theme::is_light() { 28 } else { 90 }),
        });
    }
    frame
}

/// Inline error with a danger left rule. Returns the row response so callers
/// can attach an optional action button in their own layout.
pub fn inline_error(ui: &mut Ui, message: &str) -> Response {
    let rect = ui.available_rect_before_wrap();
    let width = rect.width();
    egui::Frame::none()
        .fill(theme::alpha(theme::danger(), 14))
        .stroke(Stroke::new(1.0_f32, theme::alpha(theme::danger(), 70)))
        .rounding(Rounding::same(theme::radius::SM))
        .inner_margin(egui::Margin::symmetric(theme::space::MD, theme::space::SM))
        .show(ui, |ui| {
            ui.set_width((width - 24.0).max(80.0));
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new("!")
                        .font(theme::mono_font(11.0))
                        .color(theme::danger()),
                );
                ui.add(
                    egui::Label::new(egui::RichText::new(message).size(11.0).color(theme::text()))
                        .wrap(),
                );
            });
        })
        .response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_empty_skeleton_and_progress_paint() {
        let ctx = egui::Context::default();
        theme::install_fonts(
            &ctx,
            rs_shell_core::config::UiFont::System,
            rs_shell_core::config::TerminalFont::Consolas,
        );
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 480.0))),
            ..Default::default()
        };
        let mut action_clicked = true;
        let mut toast_closed = true;
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                action_clicked =
                    empty_state_action(ui, "暂无连接", "新建一台主机开始使用", Some("新建连接"));
                skeleton_lines(ui, 3);
                progress_bar(ui, Some(0.5), 200.0);
                progress_bar(ui, None, 200.0);
            });
            toast_closed = toast(ctx, "test", ToastKind::Success, "已保存");
        });
        assert!(!action_clicked);
        assert!(!toast_closed);
        assert!(!output.shapes.is_empty());
    }

    #[test]
    fn status_dot_halo_and_core_are_token_coloured() {
        // Colour math is done on the same palette used by painters; this
        // guards against accidental alpha inversion in the shared helper.
        let color = theme::ok();
        assert!(color.a() > 0);
        assert!(theme::alpha(color, 24).a() < color.a());
    }
}
