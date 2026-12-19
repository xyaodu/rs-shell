//! Runtime UI language switching: Simplified Chinese (default) and English.
//!
//! The language is a process-wide setting. The `app.rs` owner must call
//! [`set_language`] from `App::new` (reading `UiSettings::language`) and again
//! whenever the user changes it in settings.
//!
//! To translate a hard-coded Chinese string, call [`tr`] / [`translate`], or
//! swap `use egui::RichText` for `use crate::i18n::RichText` and keep the
//! `egui::RichText` builder chain (`.size(..)`, `.color(..)`, ...) unchanged.

use std::sync::atomic::{AtomicU8, Ordering};

use rs_shell_core::config::UiLanguage;

mod en_ai;
mod en_app;
mod en_common;
mod en_files;

/// Current UI language. `0` = Simplified Chinese (default), `1` = English.
static CURRENT: AtomicU8 = AtomicU8::new(0);

const fn byte(language: UiLanguage) -> u8 {
    match language {
        UiLanguage::ZhCn => 0,
        UiLanguage::En => 1,
    }
}

const fn from_byte(byte: u8) -> UiLanguage {
    match byte {
        1 => UiLanguage::En,
        _ => UiLanguage::ZhCn,
    }
}

/// Set the process-wide UI language.
pub fn set_language(language: UiLanguage) {
    CURRENT.store(byte(language), Ordering::Relaxed);
}

/// Read the current UI language.
pub fn language() -> UiLanguage {
    from_byte(CURRENT.load(Ordering::Relaxed))
}

/// Translate a Chinese source string in place. Under Simplified Chinese the
/// input is returned unchanged; under English the domain dictionaries are
/// consulted in order and the Chinese original is returned when no entry
/// exists (a safe, non-failing fallback).
pub fn tr<'a>(text: &'a str) -> &'a str {
    if language() == UiLanguage::ZhCn {
        return text;
    }
    let found: Option<&'a str> = en_common::lookup(text)
        .or_else(|| en_app::lookup(text))
        .or_else(|| en_ai::lookup(text))
        .or_else(|| en_files::lookup(text));
    found.unwrap_or(text)
}

/// Owned translation (mirror of [`tr`]).
pub fn translate(text: &str) -> String {
    tr(text).to_owned()
}

/// Drop-in wrapper over [`eframe::egui::RichText`] that auto-translates the
/// source text. Only `new` is provided; the returned value is a real
/// [`eframe::egui::RichText`], so callers keep chaining `.size(..)`,
/// `.color(..)`, `.strong()`, and so on.
///
/// Unused until the `app.rs` owner swaps `use eframe::egui::RichText` for
/// `use crate::i18n::RichText`; kept dead-code-silent in the meantime.
#[allow(dead_code)]
pub struct RichText;

#[allow(dead_code)]
impl RichText {
    pub fn new(text: impl Into<String>) -> eframe::egui::RichText {
        eframe::egui::RichText::new(translate(&text.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translate_and_fallback() {
        set_language(UiLanguage::ZhCn);
        assert_eq!(language(), UiLanguage::ZhCn);
        assert_eq!(tr("确定"), "确定");

        set_language(UiLanguage::En);
        assert_eq!(language(), UiLanguage::En);
        assert_eq!(tr("确定"), "OK");
        assert_eq!(tr("取消"), "Cancel");
        assert_eq!(translate("保存"), "Save");
        // Untranslated strings fall back to the Chinese original.
        assert_eq!(tr("某个尚未翻译的界面词"), "某个尚未翻译的界面词");

        set_language(UiLanguage::ZhCn);
    }
}
