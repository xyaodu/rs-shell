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

/// Compact, centred empty state used inside panels and tables.
pub fn empty_state(ui: &mut Ui, title: &str, hint: &str) {
    ui.add_space(theme::space::LG);
    ui.vertical_centered(|ui| {
        ui.label(
            egui::RichText::new(title)
                .font(theme::heading_font(12.0))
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
    });
    ui.add_space(theme::space::LG);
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
        .rounding(Rounding::same(theme::radius::LG))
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
                    egui::Label::new(
                        egui::RichText::new(message)
                            .size(11.0)
                            .color(theme::text()),
                    )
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
    fn status_dot_halo_and_core_are_token_coloured() {
        // Colour math is done on the same palette used by painters; this
        // guards against accidental alpha inversion in the shared helper.
        let color = theme::ok();
        assert!(color.a() > 0);
        assert!(theme::alpha(color, 24).a() < color.a());
    }
}
