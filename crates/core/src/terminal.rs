//! VT100 screen buffer + scrollback, wrapped so the UI never touches vt100
//! details directly.

#![forbid(unsafe_code)]

use std::num::NonZeroU16;
use vt100::{Parser, Screen};

fn nz(value: u16) -> NonZeroU16 {
    NonZeroU16::new(value.max(1)).expect("non-zero terminal dimension")
}

const RAW_CAP: usize = 2 * 1024 * 1024;

pub struct TerminalBuffer {
    parser: Parser,
    cols: u16,
    rows: u16,
    raw: Vec<u8>,
    /// Bumped on every write/resize; the UI uses it to invalidate its row cache.
    pub generation: u64,
}

impl TerminalBuffer {
    pub fn new(cols: u16, rows: u16, scrollback: usize) -> Self {
        let cols = cols.max(2);
        let rows = rows.max(1);
        Self {
            parser: Parser::new(nz(rows), nz(cols), scrollback),
            cols,
            rows,
            raw: Vec::new(),
            generation: 0,
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.parser.process(bytes);
        self.raw.extend_from_slice(bytes);
        if self.raw.len() > RAW_CAP {
            let overflow = self.raw.len() - RAW_CAP;
            self.raw.drain(..overflow);
        }
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn resize(&mut self, cols: u16, rows: u16) -> bool {
        let cols = cols.max(2);
        let rows = rows.max(1);
        if cols == self.cols && rows == self.rows {
            return false;
        }
        self.cols = cols;
        self.rows = rows;
        self.parser.set_size(nz(rows), nz(cols));
        self.generation = self.generation.wrapping_add(1);
        true
    }

    pub fn size(&self) -> (u16, u16) {
        (self.cols, self.rows)
    }

    pub fn screen(&self) -> &Screen {
        self.parser.screen()
    }

    pub fn screen_text(&self) -> String {
        self.parser.screen().contents()
    }

    /// Every line available to terminal search, oldest scrollback first and
    /// active screen last. The visible scrollback position is restored before
    /// returning, so calling this does not move the user's view.
    pub fn lines_with_scrollback(&mut self) -> Vec<String> {
        let (cols, rows) = self.size();
        let rows = rows as usize;
        let original = self.scroll();
        let max = self.scrollback_len();
        let total = max + rows;
        let mut lines = vec![String::new(); total];
        let mut offset = 0usize;
        loop {
            self.set_scroll(offset);
            let start = max.saturating_sub(offset);
            let visible: Vec<String> = self
                .screen()
                .rows(0, cols)
                .map(|line| line.trim_end().to_string())
                .collect();
            for (index, line) in visible.into_iter().enumerate() {
                if let Some(slot) = lines.get_mut(start + index) {
                    *slot = line;
                }
            }
            if offset >= max {
                break;
            }
            offset = offset.saturating_add(rows.max(1)).min(max);
        }
        self.set_scroll(original);
        lines
    }

    pub fn scrollback_len(&self) -> usize {
        self.parser.screen().scrollback_len()
    }

    pub fn scroll(&self) -> usize {
        self.parser.screen().scrollback()
    }

    pub fn set_scroll(&mut self, rows: usize) {
        let max = self.parser.screen().scrollback_len();
        self.parser.screen_mut().set_scrollback(rows.min(max));
    }

    pub fn scroll_up(&mut self, rows: usize) -> usize {
        let next = (self.scroll() + rows).min(self.scrollback_len());
        self.parser.screen_mut().set_scrollback(next);
        next
    }

    pub fn scroll_down(&mut self, rows: usize) -> usize {
        let next = self.scroll().saturating_sub(rows);
        self.parser.screen_mut().set_scrollback(next);
        next
    }

    pub fn scroll_to_bottom(&mut self) {
        self.parser.screen_mut().set_scrollback(0);
    }

    /// Text between two cell coordinates (inclusive), order-independent.
    pub fn selection_text(&self, mut start: (u16, u16), mut end: (u16, u16)) -> String {
        let (cols, rows) = (self.cols, self.rows);
        let clamp = |p: (u16, u16)| (p.0.min(rows - 1), p.1.min(cols - 1));
        start = clamp(start);
        end = clamp(end);
        if start > end {
            std::mem::swap(&mut start, &mut end);
        }
        let raw =
            self.parser
                .screen()
                .contents_between(start.0, start.1, end.0, (end.1 + 1).min(cols));
        // vt100 pads rows to the full width; trim each line for a clean copy.
        raw.split('\n')
            .map(|line| line.trim_end())
            .collect::<Vec<_>>()
            .join("\n")
            .trim_end()
            .to_string()
    }

    pub fn raw_text(&self) -> String {
        String::from_utf8_lossy(&self.raw).to_string()
    }

    pub fn clear_scrollback(&mut self) {
        self.parser.screen_mut().clear_scrollback();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_plain_text() {
        let mut buf = TerminalBuffer::new(40, 5, 100);
        buf.feed(b"hello\r\nworld");
        assert_eq!(buf.screen().cell(0, 0).unwrap().contents(), "h");
        assert_eq!(buf.screen().cell(1, 0).unwrap().contents(), "w");
        let text = buf.screen_text();
        assert!(text.contains("hello"));
        assert!(text.contains("world"));
    }

    #[test]
    fn resizes_screen() {
        let mut buf = TerminalBuffer::new(40, 5, 100);
        buf.feed(b"abc");
        assert!(buf.resize(100, 30));
        assert_eq!(buf.size(), (100, 30));
        assert!(!buf.resize(100, 30));
        assert_eq!(buf.screen_text().trim_end(), "abc");
    }

    #[test]
    fn selection_across_lines_is_order_independent() {
        let mut buf = TerminalBuffer::new(40, 5, 100);
        buf.feed(b"alpha\r\nbeta\r\ngamma");
        let a = buf.selection_text((0, 0), (1, 3));
        let b = buf.selection_text((1, 3), (0, 0));
        assert_eq!(a, b);
        assert_eq!(a, "alpha\nbeta");
    }

    #[test]
    fn scrollback_can_be_reviewed() {
        let mut buf = TerminalBuffer::new(20, 2, 100);
        for i in 0..5 {
            buf.feed(format!("line{i}\r\n").as_bytes());
        }
        assert!(buf.scrollback_len() > 0);
        buf.scroll_up(1);
        assert_eq!(buf.scroll(), 1);
        buf.scroll_to_bottom();
        assert_eq!(buf.scroll(), 0);
    }

    #[test]
    fn keeps_raw_output_for_export() {
        let mut buf = TerminalBuffer::new(20, 2, 100);
        buf.feed(b"\x1b[31mred\x1b[0m");
        assert!(buf.raw_text().contains("\x1b[31mred"));
    }

    #[test]
    fn search_lines_include_scrollback_and_restore_position() {
        let mut buf = TerminalBuffer::new(20, 3, 100);
        for i in 0..12 {
            buf.feed(format!("line-{i:02}\r\n").as_bytes());
        }
        buf.scroll_up(2);
        let before = buf.scroll();
        let lines = buf.lines_with_scrollback();
        assert_eq!(buf.scroll(), before);
        assert!(lines.iter().any(|line| line == "line-00"));
        assert!(lines.iter().any(|line| line == "line-11"));
        assert_eq!(lines.len(), buf.scrollback_len() + buf.size().1 as usize);
    }
}
