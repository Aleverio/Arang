//! Text buffers with cursor, viewport and a snapshot based undo history.

use std::path::{Path, PathBuf};

use ropey::Rope;

use crate::pal::{Fs, StdFs};
use crate::util::{display_col, number_width};
use crate::{Error, Result};

/// A cursor position. Both fields are 0-based; `col` counts characters, not
/// bytes and not display cells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cursor {
    pub line: usize,
    pub col: usize,
}

impl Cursor {
    pub const fn new(line: usize, col: usize) -> Self {
        Self { line, col }
    }
}

/// Per-buffer scroll offset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scroll {
    pub top: usize,
    /// Horizontal offset in display cells.
    pub left: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditKind {
    Insert,
    Delete,
    Other,
}

#[derive(Clone)]
struct Snapshot {
    rope: Rope,
    cursor: Cursor,
    modified: bool,
}

const HISTORY_LIMIT: usize = 500;
const COALESCE_MS: u64 = 400;

pub struct Buffer {
    pub id: u64,
    pub rope: Rope,
    pub path: Option<PathBuf>,
    pub name: String,
    pub filetype: Option<String>,
    pub cursor: Cursor,
    pub scroll: Scroll,
    pub modified: bool,
    /// Monotonic counter bumped on every content edit. Used by the host to
    /// emit `buffer:change` once per input, without firing on cursor moves.
    pub version: u64,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last_kind: Option<EditKind>,
    /// Last edit time in milliseconds (from the injected `Clock`).
    last_edit: Option<u64>,
}

impl Buffer {
    pub fn new(id: u64) -> Self {
        Self::from_text(id, "[No Name]", "")
    }

    pub fn named(id: u64, name: impl Into<String>) -> Self {
        Self::from_text(id, name, "")
    }

    pub fn from_text(id: u64, name: impl Into<String>, text: &str) -> Self {
        Self {
            id,
            rope: Rope::from_str(&normalize_newlines(text)),
            path: None,
            name: name.into(),
            filetype: None,
            cursor: Cursor::default(),
            scroll: Scroll::default(),
            modified: false,
            version: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            last_kind: None,
            last_edit: None,
        }
    }

    pub fn from_file(id: u64, path: impl AsRef<Path>) -> Result<Self> {
        Self::from_file_with_fs(id, path, &StdFs)
    }

    pub fn from_file_with_fs(id: u64, path: impl AsRef<Path>, fs: &dyn Fs) -> Result<Self> {
        let path = path.as_ref();
        let bytes = fs.read(path)?;
        let text = String::from_utf8(bytes)
            .map_err(|_| Error::msg(format!("{} is not valid UTF-8", path.display())))?;
        let mut buffer = Self::from_text(id, display_name(path), &text);
        buffer.path = Some(path.to_path_buf());
        buffer.filetype = detect_filetype(path).map(str::to_string);
        Ok(buffer)
    }

    // ----------------------------------------------------------------- text

    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    pub fn line_count(&self) -> usize {
        self.rope.len_lines().max(1)
    }

    /// The contents of a line without its trailing newline.
    pub fn line(&self, index: usize) -> String {
        if index >= self.line_count() {
            return String::new();
        }
        let mut text = self.rope.line(index).to_string();
        while text.ends_with('\n') || text.ends_with('\r') {
            text.pop();
        }
        text
    }

    pub fn line_char_len(&self, index: usize) -> usize {
        self.line(index).chars().count()
    }

    pub fn char_at(&self, line: usize, col: usize) -> Option<char> {
        self.line(line).chars().nth(col)
    }

    pub fn cursor_to_char(&self, at: Cursor) -> usize {
        let line = at.line.min(self.line_count() - 1);
        let start = self.rope.line_to_char(line);
        start + at.col.min(self.line_char_len(line))
    }

    pub fn char_to_cursor(&self, index: usize) -> Cursor {
        let len = self.rope.len_chars();
        let index = index.min(len);
        if len == 0 {
            return Cursor::default();
        }
        if index == len && self.rope.char(len - 1) == '\n' {
            return Cursor::new(self.rope.len_lines() - 1, 0);
        }
        let probe = index.min(len - 1);
        let line = self.rope.char_to_line(probe);
        let col = index - self.rope.line_to_char(line);
        Cursor::new(line, col)
    }

    pub fn clamp_cursor(&self, at: Cursor) -> Cursor {
        let line = at.line.min(self.line_count() - 1);
        Cursor::new(line, at.col.min(self.line_char_len(line)))
    }

    pub fn set_cursor(&mut self, at: Cursor) {
        self.cursor = self.clamp_cursor(at);
    }

    // ----------------------------------------------------------------- edits

    pub fn replace_text(&mut self, text: &str, now_ms: u64) {
        self.push_history(EditKind::Other, now_ms);
        self.rope = Rope::from_str(&normalize_newlines(text));
        self.cursor = self.clamp_cursor(self.cursor);
        self.modified = true;
    }

    pub fn insert_text(&mut self, text: &str, now_ms: u64) {
        self.insert_at(self.cursor, text, now_ms);
    }

    pub fn insert_at(&mut self, at: Cursor, text: &str, now_ms: u64) {
        let text = normalize_newlines(text);
        if text.is_empty() {
            return;
        }
        let kind = if text.contains('\n') {
            EditKind::Other
        } else {
            EditKind::Insert
        };
        self.push_history(kind, now_ms);
        let index = self.cursor_to_char(at);
        self.rope.insert(index, &text);
        self.cursor = self.char_to_cursor(index + text.chars().count());
        self.modified = true;
    }

    /// Delete the range `start..end` (order does not matter) and return it.
    pub fn delete_range(&mut self, start: Cursor, end: Cursor, now_ms: u64) -> String {
        let (start, end) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        let start_index = self.cursor_to_char(start);
        let end_index = self.cursor_to_char(end);
        if start_index == end_index {
            return String::new();
        }
        let removed = self.rope.slice(start_index..end_index).to_string();
        let kind = if removed.contains('\n') {
            EditKind::Other
        } else {
            EditKind::Delete
        };
        self.push_history(kind, now_ms);
        self.rope.remove(start_index..end_index);
        self.cursor = self.char_to_cursor(start_index);
        self.modified = true;
        removed
    }

    pub fn delete_forward(&mut self, count: usize, now_ms: u64) {
        if count == 0 {
            return;
        }
        let start = self.cursor_to_char(self.cursor);
        let end = (start + count).min(self.rope.len_chars());
        if end > start {
            let end_cursor = self.char_to_cursor(end);
            self.delete_range(self.cursor, end_cursor, now_ms);
        }
    }

    pub fn delete_backward(&mut self, count: usize, now_ms: u64) {
        if count == 0 {
            return;
        }
        let end = self.cursor_to_char(self.cursor);
        let start = end.saturating_sub(count);
        if start < end {
            let start_cursor = self.char_to_cursor(start);
            self.delete_range(start_cursor, self.cursor, now_ms);
        }
    }

    pub fn delete_line(&mut self, line: usize, now_ms: u64) {
        let count = self.line_count();
        let line = line.min(count - 1);
        let start = Cursor::new(line, 0);
        let end = if line + 1 < count {
            Cursor::new(line + 1, 0)
        } else {
            self.char_to_cursor(self.rope.len_chars())
        };
        if start == end {
            if count > 1 {
                let previous_len = self.line_char_len(line - 1);
                self.delete_range(
                    Cursor::new(line - 1, previous_len),
                    Cursor::new(line, 0),
                    now_ms,
                );
            }
            return;
        }
        self.delete_range(start, end, now_ms);
    }

    // ---------------------------------------------------------------- history

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            rope: self.rope.clone(),
            cursor: self.cursor,
            modified: self.modified,
        }
    }

    fn push_history(&mut self, kind: EditKind, now_ms: u64) {
        self.version = self.version.wrapping_add(1);
        let coalesce = self.last_kind == Some(kind)
            && kind != EditKind::Other
            && self
                .last_edit
                .is_some_and(|last| now_ms.saturating_sub(last) < COALESCE_MS);
        if !coalesce {
            self.undo.push(self.snapshot());
            if self.undo.len() > HISTORY_LIMIT {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last_kind = Some(kind);
        self.last_edit = Some(now_ms);
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.rope = snapshot.rope;
        self.cursor = self.clamp_cursor(snapshot.cursor);
        self.modified = snapshot.modified;
        self.version = self.version.wrapping_add(1);
        self.last_kind = None;
        self.last_edit = None;
    }

    pub fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some(snapshot) => {
                self.redo.push(self.snapshot());
                self.restore(snapshot);
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        match self.redo.pop() {
            Some(snapshot) => {
                self.undo.push(self.snapshot());
                self.restore(snapshot);
                true
            }
            None => false,
        }
    }

    // ------------------------------------------------------------------- view

    pub fn ensure_visible(
        &mut self,
        height: usize,
        text_width: usize,
        tab_width: usize,
        gutter_width: usize,
        margin: usize,
    ) {
        if height == 0 || text_width == 0 {
            return;
        }
        let cursor_line = self.cursor.line;
        let margin = margin.min(height.saturating_sub(1));

        if cursor_line < self.scroll.top + margin {
            self.scroll.top = cursor_line.saturating_sub(margin);
        } else if cursor_line >= self.scroll.top + height - margin {
            self.scroll.top = cursor_line + margin + 1 - height;
        }
        let max_top = self.line_count().saturating_sub(height);
        self.scroll.top = self.scroll.top.min(max_top);

        let line = self.line(cursor_line);
        let col = display_col(&line, self.cursor.col, tab_width);
        let horizontal_margin = 2.min(text_width.saturating_sub(1));
        if col < self.scroll.left + horizontal_margin {
            self.scroll.left = col.saturating_sub(horizontal_margin);
        } else if col >= self.scroll.left + text_width - horizontal_margin {
            self.scroll.left = col + horizontal_margin + 1 - text_width;
        }
        let _ = gutter_width;
    }

    pub fn gutter_width(&self, line_numbers: bool, override_width: Option<usize>) -> usize {
        if let Some(width) = override_width {
            return width;
        }
        if line_numbers {
            number_width(self.line_count()) + 1
        } else {
            0
        }
    }

    // ------------------------------------------------------------------- disk

    pub fn save(&mut self, path: Option<PathBuf>) -> Result<PathBuf> {
        self.save_with_fs(path, &StdFs)
    }

    pub fn save_with_fs(&mut self, path: Option<PathBuf>, fs: &dyn Fs) -> Result<PathBuf> {
        let target = match path.or_else(|| self.path.clone()) {
            Some(path) => path,
            None => return Err(Error::msg("buffer has no file name (use :w <path>)")),
        };
        let mut text = self.rope.to_string();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
            self.rope = Rope::from_str(&text);
            self.cursor = self.clamp_cursor(self.cursor);
        }
        fs.write(&target, text.as_bytes())?;
        self.name = display_name(&target);
        self.filetype = detect_filetype(&target).map(str::to_string);
        self.path = Some(target.clone());
        self.modified = false;
        Ok(target)
    }

    pub fn mark_clean(&mut self) {
        self.modified = false;
    }

    pub fn set_text_clean(&mut self, text: &str) {
        self.rope = Rope::from_str(&normalize_newlines(text));
        self.cursor = self.clamp_cursor(self.cursor);
        self.modified = false;
        self.undo.clear();
        self.redo.clear();
    }
}

fn normalize_newlines(text: &str) -> String {
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        text.to_string()
    }
}

pub fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string())
}

pub fn detect_filetype(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    let name = match extension.as_str() {
        "rs" => "rust",
        "lua" => "lua",
        "md" | "markdown" => "markdown",
        "json" | "jsonc" => "json",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "py" => "python",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "ts" | "mts" | "cts" | "tsx" => "typescript",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" => "cpp",
        "go" => "go",
        "sh" | "bash" | "zsh" => "sh",
        "css" => "css",
        "html" | "htm" => "html",
        "xml" => "xml",
        "sql" => "sql",
        "nix" => "nix",
        "zig" => "zig",
        "java" => "java",
        "rb" => "ruby",
        "php" => "php",
        "txt" | "text" => "text",
        _ => return None,
    };
    Some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_and_cursor() {
        let mut buffer = Buffer::new(1);
        buffer.insert_text("hello\nworld", 0);
        assert_eq!(buffer.text(), "hello\nworld");
        assert_eq!(buffer.cursor, Cursor::new(1, 5));
        assert_eq!(buffer.line_count(), 2);
        assert_eq!(buffer.line(0), "hello");
    }

    #[test]
    fn delete_ranges_across_lines() {
        let mut buffer = Buffer::from_text(1, "t", "one\ntwo\nthree");
        buffer.delete_range(Cursor::new(0, 1), Cursor::new(1, 2), 0);
        assert_eq!(buffer.text(), "oo\nthree");
        assert_eq!(buffer.cursor, Cursor::new(0, 1));
    }

    #[test]
    fn undo_coalesces_typing() {
        let mut buffer = Buffer::new(1);
        buffer.insert_text("a", 0);
        buffer.insert_text("b", 0);
        buffer.insert_text("c", 0);
        assert!(buffer.undo());
        assert_eq!(buffer.text(), "");
    }

    #[test]
    fn undo_redo_roundtrip() {
        let mut buffer = Buffer::new(1);
        buffer.insert_text("hello", 0);
        buffer.insert_text("\nworld", 0);
        assert!(buffer.undo());
        assert_eq!(buffer.text(), "hello");
        assert!(buffer.redo());
        assert_eq!(buffer.text(), "hello\nworld");
    }

    #[test]
    fn cursor_at_end_of_trailing_newline() {
        let buffer = Buffer::from_text(1, "t", "a\n");
        assert_eq!(buffer.char_to_cursor(2), Cursor::new(1, 0));
        assert_eq!(buffer.line_count(), 2);
    }

    #[test]
    fn delete_last_line_keeps_one_line() {
        let mut buffer = Buffer::from_text(1, "t", "a");
        buffer.delete_line(0, 0);
        assert_eq!(buffer.text(), "");
        assert_eq!(buffer.line_count(), 1);
    }

    #[test]
    fn display_name_and_filetype() {
        assert_eq!(detect_filetype(Path::new("x.rs")), Some("rust"));
        assert_eq!(display_name(Path::new("/tmp/a.txt")), "a.txt");
    }
}
