use crate::i18n::{self, RichText};
use crate::theme;
use crate::widgets::{self, Btn};
use eframe::egui::{
    self, Color32, FontId, PointerButton, Pos2, Rect, Sense, Stroke, TextFormat, Vec2,
};
use rs_shell_core::config::UiLanguage;
use rs_shell_core::terminal::TerminalBuffer;
use unicode_width::UnicodeWidthStr;

const PAD: f32 = 14.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellPos {
    pub row: u16,
    pub col: u16,
}

#[derive(Debug, Clone, Copy)]
struct Selection {
    anchor: CellPos,
    head: CellPos,
    dragging: bool,
}

#[derive(Clone, Copy)]
struct SearchMatch {
    /// Absolute line index: scrollback first, active screen last.
    line: usize,
    col: u16,
    len: u16,
}

pub struct TerminalView {
    selection: Option<Selection>,
    pub font_size: f32,
    /// Set when the app switches to this terminal so the next frame can take
    /// keyboard focus without requiring an extra click.
    focus_pending: bool,
    search_open: bool,
    search_query: String,
    search_last_query: String,
    search_generation: u64,
    search_matches: Vec<SearchMatch>,
    search_index: usize,
    search_focus_pending: bool,
}

impl Default for TerminalView {
    fn default() -> Self {
        Self {
            selection: None,
            font_size: 14.0,
            focus_pending: false,
            search_open: false,
            search_query: String::new(),
            search_last_query: String::new(),
            search_generation: 0,
            search_matches: Vec::new(),
            search_index: 0,
            search_focus_pending: false,
        }
    }
}

impl TerminalView {
    pub fn selected_text(&self, buffer: &TerminalBuffer) -> Option<String> {
        self.selection.map(|sel| {
            buffer.selection_text(
                (sel.anchor.row, sel.anchor.col),
                (sel.head.row, sel.head.col),
            )
        })
    }

    pub fn request_focus(&mut self) {
        self.focus_pending = true;
    }

    pub fn search_open(&self) -> bool {
        self.search_open
    }

    pub fn toggle_search(&mut self) {
        self.search_open = !self.search_open;
        if self.search_open {
            self.search_focus_pending = true;
        } else {
            self.focus_pending = true;
        }
    }

    fn update_search(&mut self, buffer: &mut TerminalBuffer) {
        if self.search_last_query == self.search_query
            && self.search_generation == buffer.generation
        {
            return;
        }
        self.search_last_query = self.search_query.clone();
        self.search_generation = buffer.generation;
        self.search_matches.clear();
        if !self.search_query.is_empty() {
            let lines = buffer.lines_with_scrollback();
            let width = UnicodeWidthStr::width(self.search_query.as_str()).max(1) as u16;
            for (line_index, line) in lines.iter().enumerate() {
                for (byte_index, _) in line.match_indices(&self.search_query) {
                    self.search_matches.push(SearchMatch {
                        line: line_index,
                        col: UnicodeWidthStr::width(&line[..byte_index]) as u16,
                        len: width,
                    });
                }
            }
        }
        if self.search_matches.is_empty() {
            self.search_index = 0;
        } else {
            self.search_index %= self.search_matches.len();
        }
    }

    fn jump_to_current_match(&mut self, buffer: &mut TerminalBuffer) {
        let Some(found) = self.search_matches.get(self.search_index).copied() else {
            return;
        };
        let (_, rows) = buffer.size();
        let rows = rows as usize;
        let max = buffer.scrollback_len();
        let desired_start = found.line.saturating_sub(rows / 2).min(max);
        let offset = max.saturating_sub(desired_start);
        buffer.set_scroll(offset);
    }

    fn step_match(&mut self, buffer: &mut TerminalBuffer, backwards: bool) {
        let dirty = self.search_last_query != self.search_query
            || self.search_generation != buffer.generation;
        self.update_search(buffer);
        let total = self.search_matches.len();
        if total == 0 {
            return;
        }
        if !dirty {
            if backwards {
                self.search_index = (self.search_index + total - 1) % total;
            } else {
                self.search_index = (self.search_index + 1) % total;
            }
        }
        self.jump_to_current_match(buffer);
    }
}

/// Inline terminal find bar. Clicking the toolbar search button or pressing
/// Ctrl+F inside the terminal opens it.
pub fn search_bar(ui: &mut egui::Ui, buffer: &mut TerminalBuffer, state: &mut TerminalView) {
    if !state.search_open {
        return;
    }
    let search_id = ui.make_persistent_id("terminal-search-input");
    let had_focus = ui.memory(|memory| memory.focused()) == Some(search_id);
    let mut go_previous = false;
    let mut go_next = false;
    let mut close = false;
    egui::Frame::none()
        .fill(theme::panel_alt())
        .inner_margin(egui::Margin::symmetric(12.0, 5.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let bar_width = ui.available_width();
            ui.horizontal(|ui| {
                ui.label(RichText::new("查找").size(11.0).color(theme::text_dim()));
                let field_response = egui::Frame::none()
                    .fill(theme::input_bg())
                    .stroke(egui::Stroke::new(1.0_f32, theme::border_strong()))
                    .rounding(egui::Rounding::same(8.0))
                    .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.search_query)
                                .id(search_id)
                                .frame(false)
                                .hint_text(
                                    RichText::new("搜索终端输出（含回滚）").color(theme::faint()),
                                )
                                .font(theme::body_font(11.5))
                                .margin(egui::Margin::symmetric(0.0, 0.0))
                                .desired_width((bar_width - 330.0).clamp(110.0, 230.0)),
                        )
                    })
                    .inner;
                if state.search_focus_pending {
                    field_response.request_focus();
                    state.search_focus_pending = false;
                }
                let enter = had_focus && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let escape = had_focus && ui.input(|i| i.key_pressed(egui::Key::Escape));
                let shift = ui.input(|i| i.modifiers.shift);
                if enter {
                    if shift {
                        go_previous = true;
                    } else {
                        go_next = true;
                    }
                }
                if escape {
                    close = true;
                }
                state.update_search(buffer);
                let total = state.search_matches.len();
                let current = if total == 0 {
                    0
                } else {
                    state.search_index + 1
                };
                ui.label(
                    RichText::new(format!("{current} / {total}"))
                        .font(theme::mono_font(10.5))
                        .color(if total > 0 {
                            theme::accent_text()
                        } else {
                            theme::faint()
                        }),
                );
                if ui
                    .add_enabled_ui(total > 0, |ui| {
                        widgets::small_button(ui, i18n::tr("上一个"), Btn::Subtle)
                    })
                    .inner
                    .clicked()
                {
                    go_previous = true;
                }
                if ui
                    .add_enabled_ui(total > 0, |ui| {
                        widgets::small_button(ui, i18n::tr("下一个"), Btn::Subtle)
                    })
                    .inner
                    .clicked()
                {
                    go_next = true;
                }
                if widgets::small_button(ui, i18n::tr("关闭"), Btn::Ghost).clicked() {
                    close = true;
                }
                if bar_width > 760.0 {
                    ui.label(
                        RichText::new("Enter 下一个 · Shift+Enter 上一个 · Esc 关闭")
                            .size(10.0)
                            .color(theme::faint()),
                    );
                }
            });
        });
    if go_previous {
        state.step_match(buffer, true);
    } else if go_next {
        state.step_match(buffer, false);
    }
    if close {
        state.search_open = false;
        state.focus_pending = true;
    }
}

#[derive(Default)]
pub struct TerminalOutput {
    pub keys: Vec<u8>,
    pub finished_selection: Option<String>,
    pub copy_text: Option<String>,
    pub new_size: Option<(u16, u16)>,
    pub scrolled: bool,
    /// The terminal surface was clicked this frame (used by split view to
    /// make that tab the active AI/status/perf context).
    pub clicked: bool,
}

fn cell_at(pos: Pos2, origin: Pos2, char_w: f32, line_h: f32, cols: u16, rows: u16) -> CellPos {
    let col = ((pos.x - origin.x) / char_w).floor();
    let row = ((pos.y - origin.y) / line_h).floor();
    CellPos {
        row: row.clamp(0.0, (rows.saturating_sub(1)) as f32) as u16,
        col: col.clamp(0.0, (cols.saturating_sub(1)) as f32) as u16,
    }
}

fn in_selection(sel: &Selection, row: u16, col: u16) -> bool {
    let (start, end) = if (sel.anchor.row, sel.anchor.col) <= (sel.head.row, sel.head.col) {
        (sel.anchor, sel.head)
    } else {
        (sel.head, sel.anchor)
    };
    let p = (row, col);
    let s = (start.row, start.col);
    let e = (end.row, end.col);
    p >= s && p <= e
}

fn key_to_bytes(key: egui::Key, modifiers: egui::Modifiers) -> Option<Vec<u8>> {
    use egui::Key::*;

    if modifiers.ctrl && !modifiers.alt {
        let name = key.name();
        if name.len() == 1 {
            let ch = name.chars().next().unwrap();
            if ch.is_ascii_alphabetic() {
                let code = (ch.to_ascii_uppercase() as u8) - b'A' + 1;
                return Some(vec![code]);
            }
        }
        if key == Space {
            return Some(vec![0]);
        }
    }

    let bytes: Vec<u8> = match key {
        Enter => b"\r".to_vec(),
        Tab if modifiers.shift => b"\x1b[Z".to_vec(),
        Tab => b"\t".to_vec(),
        Backspace => vec![0x7f],
        Escape => vec![0x1b],
        Delete => b"\x1b[3~".to_vec(),
        Insert => b"\x1b[2~".to_vec(),
        ArrowUp => b"\x1b[A".to_vec(),
        ArrowDown => b"\x1b[B".to_vec(),
        ArrowRight => b"\x1b[C".to_vec(),
        ArrowLeft => b"\x1b[D".to_vec(),
        Home => b"\x1b[H".to_vec(),
        End => b"\x1b[F".to_vec(),
        PageUp => b"\x1b[5~".to_vec(),
        PageDown => b"\x1b[6~".to_vec(),
        _ => return None,
    };
    Some(bytes)
}

pub fn show(
    ui: &mut egui::Ui,
    buffer: &mut TerminalBuffer,
    state: &mut TerminalView,
    font_size: f32,
    enabled: bool,
    rounded: bool,
) -> TerminalOutput {
    let mut out = TerminalOutput::default();
    state.font_size = font_size;

    let font_id = FontId::monospace(font_size);
    let (char_w, line_h) = ui.fonts(|f| {
        let width = f
            .layout_no_wrap("M".to_owned(), font_id.clone(), Color32::WHITE)
            .size()
            .x
            .max(1.0);
        (width, f.row_height(&font_id))
    });

    let available = ui.available_size();
    let cols = (((available.x - PAD * 2.0) / char_w).floor() as i32).clamp(20, 400) as u16;
    let rows = (((available.y - PAD * 2.0) / line_h).floor() as i32).clamp(5, 200) as u16;
    if buffer.resize(cols, rows) {
        out.new_size = Some((cols, rows));
    }

    let desired = Vec2::new(
        available.x.max(cols as f32 * char_w + PAD * 2.0),
        available.y.max(rows as f32 * line_h + PAD * 2.0),
    );
    let (response, painter) = ui.allocate_painter(desired, Sense::click_and_drag());
    let rect = response.rect;
    // The single terminal is one rounded dark canvas in both themes: the 46px
    // terminal bar paints the top corners and joins flush to this body, which
    // paints the bottom ones. Split panes stay square inside their own tile.
    let terminal_rounding = if rounded {
        egui::Rounding {
            nw: 0.0,
            ne: 0.0,
            sw: 12.0,
            se: 12.0,
        }
    } else {
        egui::Rounding::ZERO
    };
    painter.rect_filled(rect, terminal_rounding, theme::terminal_bg());
    let origin = Pos2::new(rect.left() + PAD, rect.top() + PAD);

    if state.focus_pending {
        response.request_focus();
        state.focus_pending = false;
    }
    let clicked = response.clicked() || response.drag_started_by(PointerButton::Primary);
    if clicked {
        response.request_focus();
    }
    out.clicked = clicked;
    let focused = response.has_focus();

    // Selection dragging.
    if let Some(pos) = response.interact_pointer_pos() {
        let cell = cell_at(pos, origin, char_w, line_h, cols, rows);
        if response.drag_started_by(PointerButton::Primary) {
            state.selection = Some(Selection {
                anchor: cell,
                head: cell,
                dragging: true,
            });
        } else if response.dragged_by(PointerButton::Primary) {
            if let Some(sel) = state.selection.as_mut() {
                sel.head = cell;
                sel.dragging = true;
            }
        }
    }
    if response.drag_stopped_by(PointerButton::Primary) {
        if let Some(sel) = state.selection.as_mut() {
            sel.dragging = false;
            if sel.anchor == sel.head {
                state.selection = None;
            }
        }
        if let Some(text) = state.selected_text(buffer) {
            if !text.trim().is_empty() {
                out.finished_selection = Some(text);
            }
        }
    }

    // Right-click menu: copy/paste/select-all without
    // needing to remember terminal key chords.
    let mut menu_copy = false;
    let mut menu_paste = false;
    let mut menu_select_all = false;
    let mut menu_bottom = false;
    response.context_menu(|ui| {
        let has_selection = state
            .selected_text(buffer)
            .map(|text| !text.is_empty())
            .unwrap_or(false);
        if ui
            .add_enabled(has_selection, egui::Button::new(i18n::tr("复制")))
            .clicked()
        {
            menu_copy = true;
            ui.close_menu();
        }
        if ui.button(i18n::tr("粘贴")).clicked() {
            menu_paste = true;
            ui.close_menu();
        }
        ui.separator();
        if ui.button(i18n::tr("全选屏幕")).clicked() {
            menu_select_all = true;
            ui.close_menu();
        }
        if ui.button(i18n::tr("回到底部")).clicked() {
            menu_bottom = true;
            ui.close_menu();
        }
    });
    if menu_copy {
        if let Some(text) = state.selected_text(buffer) {
            if !text.is_empty() {
                out.copy_text = Some(text);
            }
        }
    }
    if menu_paste {
        if let Some(text) = clipboard_text() {
            if !text.is_empty() {
                out.keys.extend_from_slice(text.as_bytes());
                buffer.scroll_to_bottom();
            }
        }
    }
    if menu_select_all {
        state.selection = Some(Selection {
            anchor: CellPos { row: 0, col: 0 },
            head: CellPos {
                row: rows.saturating_sub(1),
                col: cols.saturating_sub(1),
            },
            dragging: false,
        });
    }
    if menu_bottom {
        buffer.scroll_to_bottom();
    }

    if response.double_clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            let cell = cell_at(pos, origin, char_w, line_h, cols, rows);
            let line: String = (0..cols)
                .filter_map(|c| buffer.screen().cell(cell.row, c))
                .map(|c| c.contents().to_string())
                .collect();
            let chars: Vec<char> = line.chars().collect();
            let idx = cell.col as usize;
            if idx < chars.len() {
                let is_word = |c: char| c.is_alphanumeric() || "-_./:".contains(c);
                let mut start = idx;
                while start > 0 && is_word(chars[start - 1]) {
                    start -= 1;
                }
                let mut end = idx;
                while end + 1 < chars.len() && is_word(chars[end + 1]) {
                    end += 1;
                }
                let sel = Selection {
                    anchor: CellPos {
                        row: cell.row,
                        col: start as u16,
                    },
                    head: CellPos {
                        row: cell.row,
                        col: end as u16,
                    },
                    dragging: false,
                };
                state.selection = Some(sel);
                if let Some(text) = state.selected_text(buffer) {
                    out.finished_selection = Some(text);
                }
            }
        }
    }

    if state.search_open {
        state.update_search(buffer);
    }
    let screen = buffer.screen();
    let (cursor_row, cursor_col) = screen.cursor_position();
    let search_scrollback = buffer.scrollback_len();
    let search_visible_start = search_scrollback.saturating_sub(buffer.scroll());

    // Backgrounds for every cell (including blanks).
    for row in 0..rows {
        for col in 0..cols {
            let Some(cell) = screen.cell(row, col) else {
                continue;
            };
            let mut bg = theme::vt_color(cell.bgcolor(), theme::terminal_bg());
            if cell.inverse() {
                bg = theme::vt_color(cell.fgcolor(), theme::terminal_fg());
            }
            if bg != theme::terminal_bg() {
                let r = Rect::from_min_size(
                    Pos2::new(
                        origin.x + col as f32 * char_w,
                        origin.y + row as f32 * line_h,
                    ),
                    Vec2::new(char_w, line_h),
                );
                painter.rect_filled(r, 0.0, bg);
            }
        }
    }

    // Selection highlight (drawn under text, over the terminal background).
    if let Some(sel) = state.selection {
        for row in 0..rows {
            let mut start_col: Option<u16> = None;
            for col in 0..=cols {
                let on = col < cols && in_selection(&sel, row, col);
                match (on, start_col) {
                    (true, None) => start_col = Some(col),
                    (false, Some(s)) => {
                        let r = Rect::from_min_size(
                            Pos2::new(origin.x + s as f32 * char_w, origin.y + row as f32 * line_h),
                            Vec2::new((col - s) as f32 * char_w, line_h),
                        );
                        painter.rect_filled(r, 0.0, theme::terminal_selection());
                        start_col = None;
                    }
                    _ => {}
                }
            }
        }
    }

    // Search hit highlights sit above cell backgrounds and below the glyphs.
    if state.search_open && !state.search_matches.is_empty() {
        for (index, found) in state.search_matches.iter().enumerate() {
            if found.line < search_visible_start
                || found.line >= search_visible_start + rows as usize
            {
                continue;
            }
            let row = (found.line - search_visible_start) as u16;
            if row >= rows || found.col >= cols {
                continue;
            }
            let col_end = (found.col as usize + found.len as usize).min(cols as usize) as u16;
            let rect = Rect::from_min_max(
                Pos2::new(
                    origin.x + found.col as f32 * char_w,
                    origin.y + row as f32 * line_h,
                ),
                Pos2::new(
                    origin.x + col_end as f32 * char_w,
                    origin.y + (row as f32 + 1.0) * line_h,
                ),
            );
            let current = index == state.search_index;
            painter.rect_filled(
                rect,
                1.0,
                if current {
                    theme::alpha(theme::accent_bright(), 95)
                } else {
                    theme::alpha(theme::warn(), 62)
                },
            );
            if current {
                painter.rect_stroke(rect, 1.0, Stroke::new(1.0_f32, theme::accent()));
            }
        }
    }

    // Text, row by row.
    for row in 0..rows {
        let mut job = egui::text::LayoutJob::default();
        let mut skip_next = false;
        for col in 0..cols {
            let Some(cell) = screen.cell(row, col) else {
                continue;
            };
            if skip_next {
                skip_next = false;
                continue;
            }
            let mut fg = theme::vt_fg_color(cell.fgcolor(), theme::terminal_fg());
            if cell.inverse() {
                fg = theme::vt_color(cell.bgcolor(), theme::terminal_bg());
            }
            let text = cell.contents();
            let mut piece = if text.is_empty() {
                " ".to_string()
            } else {
                text.to_string()
            };
            let width = UnicodeWidthStr::width(piece.as_str());
            if width == 0 {
                piece.push(' ');
            } else if width > 1 {
                piece.push_str(&" ".repeat(width - 1));
                skip_next = true;
            }
            let mut format = TextFormat {
                font_id: font_id.clone(),
                color: fg,
                ..Default::default()
            };
            if cell.underline() {
                format.underline = Stroke::new(1.0_f32, fg);
            }
            if cell.italic() {
                format.italics = true;
            }
            job.append(&piece, 0.0, format);
        }
        if job.text.is_empty() {
            continue;
        }
        let galley = painter.layout_job(job);
        painter.galley(
            Pos2::new(origin.x, origin.y + row as f32 * line_h),
            galley,
            theme::terminal_fg(),
        );
    }

    // Cursor.
    if enabled && !screen.hide_cursor() {
        let time = ui.input(|i| i.time);
        let visible = (time * 2.0) as i64 % 2 == 0;
        if cursor_row < rows && cursor_col < cols && (visible || !focused) {
            let r = Rect::from_min_size(
                Pos2::new(
                    origin.x + cursor_col as f32 * char_w,
                    origin.y + cursor_row as f32 * line_h,
                ),
                Vec2::new(char_w, line_h),
            );
            if focused {
                painter.rect_filled(r, 1.0, theme::terminal_cursor().gamma_multiply(0.9));
            } else {
                painter.rect_stroke(
                    r.shrink(0.5),
                    1.0,
                    Stroke::new(1.0_f32, theme::terminal_cursor().gamma_multiply(0.7)),
                );
            }
            if focused {
                if let Some(cell) = screen.cell(cursor_row, cursor_col) {
                painter.text(
                    r.left_top(),
                    egui::Align2::LEFT_TOP,
                    cell.contents(),
                    font_id.clone(),
                    theme::terminal_bg(),
                );
                }
            }
        }
        if focused {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(500));
        }
    }

    // Scrollback.
    if response.hovered() {
        let delta = ui.input(|i| i.smooth_scroll_delta.y);
        if delta.abs() > 0.5 {
            let steps = ((delta.abs() / line_h).round() as usize).max(1);
            if delta > 0.0 {
                buffer.scroll_up(steps);
            } else {
                buffer.scroll_down(steps);
            }
            state.selection = None;
            out.scrolled = true;
        }
    }

    // Keyboard input, only when this terminal owns focus (the compose box and
    // AI input take it away naturally).
    if focused && enabled {
        let events = ui.input(|i| i.events.clone());
        let modifiers = ui.input(|i| i.modifiers);
        for event in events {
            match event {
                egui::Event::Text(text) => {
                    if !text.is_empty() && !modifiers.ctrl {
                        out.keys.extend_from_slice(text.as_bytes());
                        buffer.scroll_to_bottom();
                    }
                }
                egui::Event::Paste(text) => {
                    out.keys.extend_from_slice(text.as_bytes());
                    buffer.scroll_to_bottom();
                }
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    // Copy selection: Ctrl+Shift+C.
                    if modifiers.ctrl && modifiers.shift && matches!(key, egui::Key::C) {
                        if let Some(text) = state.selected_text(buffer) {
                            if !text.is_empty() {
                                out.copy_text = Some(text);
                            }
                        }
                        continue;
                    }
                    // Shift+PageUp/Down is local scrollback, not shell input.
                    if modifiers.shift && matches!(key, egui::Key::PageUp) {
                        buffer.scroll_up((rows / 2).max(1) as usize);
                        continue;
                    }
                    if modifiers.shift && matches!(key, egui::Key::PageDown) {
                        buffer.scroll_down((rows / 2).max(1) as usize);
                        continue;
                    }
                    if modifiers.shift && matches!(key, egui::Key::Home) {
                        buffer.set_scroll(buffer.scrollback_len());
                        continue;
                    }
                    if modifiers.shift && matches!(key, egui::Key::End) {
                        buffer.scroll_to_bottom();
                        continue;
                    }
                    // Ctrl+F opens the terminal find bar. It is consumed here
                    // so it never reaches the remote shell as ^F.
                    if modifiers.ctrl && !modifiers.alt && matches!(key, egui::Key::F) {
                        state.search_open = true;
                        state.search_focus_pending = true;
                        state.focus_pending = false;
                        continue;
                    }
                    if let Some(bytes) = key_to_bytes(key, modifiers) {
                        out.keys.extend_from_slice(&bytes);
                        buffer.scroll_to_bottom();
                    }
                }
                _ => {}
            }
        }
    }

    if buffer.scroll() > 0 {
        let label = scrolled_back_label(buffer.scroll());
        let galley = painter.layout_no_wrap(
            label,
            FontId::proportional(11.0),
            theme::warn(),
        );
        let pill = Rect::from_min_size(
            Pos2::new(rect.right() - galley.size().x - 20.0, rect.top() + 6.0),
            Vec2::new(galley.size().x + 12.0, galley.size().y + 6.0),
        );
        painter.rect_filled(
            pill,
            egui::Rounding::same(999.0),
            theme::alpha(theme::terminal_bg(), 210),
        );
        painter.rect_stroke(
            pill,
            egui::Rounding::same(999.0),
            Stroke::new(1.0_f32, theme::alpha(theme::warn(), 90)),
        );
        painter.galley(pill.min + Vec2::new(6.0, 3.0), galley, theme::warn());
    }

    response.on_hover_cursor(egui::CursorIcon::Text);
    out
}

/// Scrollback offset indicator painted in the terminal's top-right corner.
fn scrolled_back_label(lines: usize) -> String {
    scrolled_back_label_in(i18n::language(), lines)
}

fn scrolled_back_label_in(lang: UiLanguage, lines: usize) -> String {
    match lang {
        UiLanguage::En => format!(
            "Scrolled back {lines} {}",
            if lines == 1 { "line" } else { "lines" }
        ),
        UiLanguage::ZhCn => format!("已回滚 {lines} 行"),
    }
}

/// Read the system clipboard through the same crate egui uses for its own
/// clipboard integration. Returns `None` when the clipboard is unavailable.
pub fn clipboard_text() -> Option<String> {
    arboard::Clipboard::new()
        .ok()
        .and_then(|mut clipboard| clipboard.get_text().ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};

    fn frame(
        ctx: &egui::Context,
        buffer: &mut TerminalBuffer,
        view: &mut TerminalView,
        events: Vec<Event>,
    ) -> TerminalOutput {
        let mut input = RawInput::default();
        input.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 600.0)));
        input.events = events;
        let mut out = TerminalOutput::default();
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                out = show(ui, buffer, view, 14.0, true, true);
            });
        });
        out
    }

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn renders_and_types_only_after_click_focus() {
        let ctx = egui::Context::default();
        let mut buffer = TerminalBuffer::new(80, 24, 100);
        buffer.feed(b"$ echo hi\r\nhi\r\n");
        let mut view = TerminalView::default();

        frame(&ctx, &mut buffer, &mut view, vec![]);
        let unfocused = frame(
            &ctx,
            &mut buffer,
            &mut view,
            vec![Event::Text("x".into()), key(Key::Enter)],
        );
        assert!(
            unfocused.keys.is_empty(),
            "unfocused terminal must not consume keystrokes"
        );

        let pos = Pos2::new(100.0, 100.0);
        frame(&ctx, &mut buffer, &mut view, vec![Event::PointerMoved(pos)]);
        frame(
            &ctx,
            &mut buffer,
            &mut view,
            vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        frame(
            &ctx,
            &mut buffer,
            &mut view,
            vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        let focused = frame(
            &ctx,
            &mut buffer,
            &mut view,
            vec![Event::Text("x".into()), key(Key::Enter)],
        );
        assert_eq!(focused.keys, b"x\r".to_vec());
    }

    #[test]
    fn fits_requested_grid_and_resizes_buffer() {
        let ctx = egui::Context::default();
        let mut buffer = TerminalBuffer::new(80, 24, 100);
        let mut view = TerminalView::default();
        let first = frame(&ctx, &mut buffer, &mut view, vec![]);
        let (cols, rows) = first
            .new_size
            .expect("terminal resizes buffer to its widget");
        assert!(cols >= 20 && rows >= 5);
        assert_eq!(buffer.size(), (cols, rows));
    }

    #[test]
    fn requested_focus_accepts_typing_without_a_click() {
        let ctx = egui::Context::default();
        let mut buffer = TerminalBuffer::new(80, 24, 100);
        let mut view = TerminalView::default();
        view.request_focus();
        frame(&ctx, &mut buffer, &mut view, vec![]);
        let typed = frame(&ctx, &mut buffer, &mut view, vec![Event::Text("y".into())]);
        assert_eq!(typed.keys, b"y".to_vec());
    }

    #[test]
    fn terminal_search_finds_scrollback_text_and_cycles_matches() {
        let mut buffer = TerminalBuffer::new(40, 4, 100);
        for index in 0..10 {
            let word = if index == 2 || index == 8 {
                "needle"
            } else {
                "other"
            };
            buffer.feed(format!("row-{index} {word}\r\n").as_bytes());
        }
        let mut view = TerminalView::default();
        view.search_open = true;
        view.search_query = "needle".into();
        view.update_search(&mut buffer);
        assert_eq!(view.search_matches.len(), 2);
        assert_eq!(view.search_index, 0);
        view.step_match(&mut buffer, false);
        assert_eq!(view.search_index, 1);
        view.step_match(&mut buffer, true);
        assert_eq!(view.search_index, 0);
    }

    #[test]
    fn scrollback_indicator_localizes_english_and_keeps_chinese_default() {
        assert_eq!(scrolled_back_label_in(UiLanguage::ZhCn, 3), "已回滚 3 行");
        assert_eq!(
            scrolled_back_label_in(UiLanguage::En, 1),
            "Scrolled back 1 line"
        );
        assert_eq!(
            scrolled_back_label_in(UiLanguage::En, 3),
            "Scrolled back 3 lines"
        );
    }
}
