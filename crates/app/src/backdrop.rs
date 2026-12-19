//! Application wallpaper support.
//!
//! Images are decoded once into a GPU texture and painted on egui's lowest
//! layer. Panels become translucent while a wallpaper is active, so the image
//! is visible behind the workspace without reducing text contrast.

use crate::i18n;
use crate::theme;
use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, TextureHandle, TextureOptions};
use rs_shell_core::config::{BackgroundFit, UiLanguage, UiSettings};

const MAX_TEXTURE_DIM: u32 = 2560;

#[derive(Default)]
pub struct Backdrop {
    path: Option<String>,
    texture: Option<TextureHandle>,
    size: [usize; 2],
}

fn load_color_image(path: &str) -> Result<ColorImage, String> {
    let mut image = image::open(path)
        .map_err(|error| background_read_error(error, i18n::language() == UiLanguage::En))?;
    let (width, height) = (image.width(), image.height());
    if width == 0 || height == 0 {
        return Err(i18n::tr("背景图尺寸为 0").into());
    }
    if width > MAX_TEXTURE_DIM || height > MAX_TEXTURE_DIM {
        let scale = MAX_TEXTURE_DIM as f32 / width.max(height) as f32;
        let target_w = ((width as f32 * scale).round() as u32).max(1);
        let target_h = ((height as f32 * scale).round() as u32).max(1);
        image = image.resize(target_w, target_h, image::imageops::FilterType::Triangle);
    }
    let rgba = image.to_rgba8();
    let (width, height) = (rgba.width() as usize, rgba.height() as usize);
    Ok(ColorImage::from_rgba_unmultiplied(
        [width, height],
        rgba.as_raw(),
    ))
}

fn background_read_error(error: impl std::fmt::Display, english: bool) -> String {
    if english {
        format!("Could not read the background image: {error}")
    } else {
        format!("无法读取背景图：{error}")
    }
}

pub fn is_supported_image_path(path: &std::path::Path) -> bool {
    matches!(
        path.extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.to_ascii_lowercase())
            .as_deref(),
        Some("png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp")
    )
}

impl Backdrop {
    /// Reload the texture when the selected background file changes.
    pub fn sync(&mut self, ctx: &egui::Context, ui: &UiSettings) {
        let active = ui.active_background().map(str::to_string);
        if active == self.path {
            return;
        }
        self.path = active;
        self.texture = None;
        self.size = [0, 0];
        let Some(path) = self.path.as_deref() else {
            return;
        };
        match load_color_image(path) {
            Ok(image) => {
                self.size = [image.size[0], image.size[1]];
                self.texture = Some(ctx.load_texture(
                    format!("rs-shell-background:{path}"),
                    image,
                    TextureOptions::LINEAR,
                ));
            }
            Err(_) => {}
        }
    }

    pub fn paint(&self, ctx: &egui::Context, ui: &UiSettings) {
        let rect = ctx.screen_rect();
        // Panels paint into egui's shared background layer. Adding our shapes
        // first (before panels are built this frame) puts the wallpaper under
        // every panel while keeping translucent surfaces above it.
        let painter = ctx.layer_painter(egui::LayerId::background());
        painter.rect_filled(rect, 0.0, theme::canvas());
        let Some(texture) = &self.texture else {
            return;
        };
        if ui.active_background().is_none() {
            return;
        }
        let opacity = if ui.background_opacity.is_finite() {
            ui.background_opacity.clamp(0.0, 1.0)
        } else {
            0.4
        };
        if opacity <= 0.002 || self.size[0] == 0 || self.size[1] == 0 {
            return;
        }
        let tint = Color32::from_white_alpha((opacity * 255.0).round() as u8);
        let full_uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let size = [self.size[0] as f32, self.size[1] as f32];
        match ui.background_fit {
            BackgroundFit::Cover => {
                let uv = cover_uv(size, [rect.width(), rect.height()]);
                painter.image(texture.id(), rect, uv, tint);
            }
            BackgroundFit::Contain => {
                let scale = (rect.width() / size[0])
                    .min(rect.height() / size[1])
                    .max(0.0001);
                let dest = Rect::from_center_size(
                    rect.center(),
                    egui::vec2(size[0] * scale, size[1] * scale),
                );
                painter.image(texture.id(), dest, full_uv, tint);
            }
            BackgroundFit::Stretch => {
                painter.image(texture.id(), rect, full_uv, tint);
            }
            BackgroundFit::Center => {
                let dest = Rect::from_center_size(rect.center(), egui::vec2(size[0], size[1]));
                painter.image(texture.id(), dest, full_uv, tint);
            }
            BackgroundFit::Tile => {
                // Keep pathological images from allocating thousands of quads.
                let mut drawn = 0usize;
                let mut y = rect.top();
                while y < rect.bottom() && drawn < 512 {
                    let mut x = rect.left();
                    while x < rect.right() && drawn < 512 {
                        let tile =
                            Rect::from_min_size(Pos2::new(x, y), egui::vec2(size[0], size[1]));
                        // Let egui's clip rect crop the partial edge tile; using
                        // tile.intersect(rect) would squeeze the full texture
                        // into the remaining sliver and visibly distort it.
                        painter.image(texture.id(), tile, full_uv, tint);
                        x += size[0].max(8.0);
                        drawn += 1;
                    }
                    y += size[1].max(8.0);
                }
            }
        }
    }
}

/// UV rectangle for "cover" fitting: crop the source evenly on the long axis.
fn cover_uv(image: [f32; 2], view: [f32; 2]) -> Rect {
    let image_aspect = image[0] / image[1];
    let view_aspect = view[0] / view[1];
    let (min_x, min_y, max_x, max_y) = if image_aspect > view_aspect {
        let used = view_aspect / image_aspect;
        let margin = (1.0 - used) * 0.5;
        (margin, 0.0, 1.0 - margin, 1.0)
    } else {
        let used = image_aspect / view_aspect;
        let margin = (1.0 - used) * 0.5;
        (0.0, margin, 1.0, 1.0 - margin)
    };
    Rect::from_min_max(Pos2::new(min_x, min_y), Pos2::new(max_x, max_y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_crops_only_the_long_axis() {
        let wide = cover_uv([2000.0, 1000.0], [1000.0, 1000.0]);
        assert_eq!(wide.min.x, 0.25);
        assert_eq!(wide.max.x, 0.75);
        assert_eq!(wide.min.y, 0.0);
        let tall = cover_uv([1000.0, 2000.0], [1000.0, 1000.0]);
        assert_eq!(tall.min.y, 0.25);
        assert_eq!(tall.max.y, 0.75);
        assert_eq!(tall.min.x, 0.0);
    }

    #[test]
    fn common_image_extensions_are_supported_case_insensitively() {
        for path in ["a.png", "b.JPG", "c.jpeg", "d.webp", "e.gif", "f.bmp"] {
            assert!(is_supported_image_path(std::path::Path::new(path)));
        }
        assert!(!is_supported_image_path(std::path::Path::new("notes.txt")));
        assert!(!is_supported_image_path(std::path::Path::new(
            "no-extension"
        )));
    }

    #[test]
    fn background_read_errors_follow_the_ui_language() {
        assert_eq!(
            background_read_error("unsupported format", false),
            "无法读取背景图：unsupported format"
        );
        assert_eq!(
            background_read_error("unsupported format", true),
            "Could not read the background image: unsupported format"
        );
    }
}
