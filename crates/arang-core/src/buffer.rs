//! Text buffers with cursor, viewport and an inverse-operation undo history.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ropey::Rope;

use crate::pal::{Fs, StdFs};
use crate::transaction::{AppliedOperation, Commit, CommitKind, History, Operation};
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

const HISTORY_LIMIT: usize = 500;
const COALESCE_MS: u64 = 400;

struct ActiveGroup {
    kind: CommitKind,
    tick: u64,
    ops: Vec<AppliedOperation>,
    cursor_before: Cursor,
    modified_before: bool,
}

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
    history: History,
    active_group: Option<ActiveGroup>,
}

impl Buffer {
    /// Apply the active build profile's history budget to this buffer.
    pub fn set_history_limit(&mut self, limit: usize) {
        self.history.set_limit(limit);
    }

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
            history: History::new(HISTORY_LIMIT, COALESCE_MS),
            active_group: None,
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
        let text = normalize_newlines(text);
        let current = self.rope.to_string();
        if current == text {
            return;
        }
        let cursor_before = self.cursor;
        let modified_before = self.modified;
        let inverse_text: Arc<str> = Arc::from(current);
        let forward_text: Arc<str> = Arc::from(text.as_str());
        self.rope = Rope::from_str(&text);
        self.cursor = self.clamp_cursor(self.cursor);
        self.modified = true;
        let op = AppliedOperation {
            forward: Operation::SetText { text: forward_text },
            inverse: Operation::SetText { text: inverse_text },
            cursor_before,
            cursor_after: self.cursor,
        };
        self.commit_single(op, CommitKind::Command, now_ms, modified_before);
    }

    pub fn insert_text(&mut self, text: &str, now_ms: u64) {
        self.insert_at(self.cursor, text, now_ms);
    }

    pub fn insert_at(&mut self, at: Cursor, text: &str, now_ms: u64) {
        let text = normalize_newlines(text);
        if text.is_empty() {
            return;
        }
        let cursor_before = self.cursor;
        let modified_before = self.modified;
        let at_char = self.cursor_to_char(at);
        let char_len = text.chars().count();
        self.rope.insert(at_char, &text);
        self.cursor = self.char_to_cursor(at_char + char_len);
        self.modified = true;
        let kind = if text.contains('\n') {
            CommitKind::Command
        } else {
            CommitKind::Typing
        };
        let op = AppliedOperation {
            forward: Operation::Insert {
                at: at_char,
                text: Arc::from(text.as_str()),
            },
            inverse: Operation::Delete {
                at: at_char,
                len: char_len,
            },
            cursor_before,
            cursor_after: self.cursor,
        };
        self.commit_single(op, kind, now_ms, modified_before);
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
        let cursor_before = self.cursor;
        let modified_before = self.modified;
        let removed = self.rope.slice(start_index..end_index).to_string();
        let removed_len = end_index - start_index;
        self.rope.remove(start_index..end_index);
        self.cursor = self.char_to_cursor(start_index);
        self.modified = true;
        let kind = if removed.contains('\n') {
            CommitKind::Command
        } else {
            CommitKind::Typing
        };
        let op = AppliedOperation {
            forward: Operation::Delete {
                at: start_index,
                len: removed_len,
            },
            inverse: Operation::Insert {
                at: start_index,
                text: Arc::from(removed.as_str()),
            },
            cursor_before,
            cursor_after: self.cursor,
        };
        self.commit_single(op, kind, now_ms, modified_before);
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
            if count > 1 && line > 0 {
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

    // ------------------------------------------------------------ transaction

    fn commit_single(
        &mut self,
        op: AppliedOperation,
        kind: CommitKind,
        tick: u64,
        modified_before: bool,
    ) {
        if let Some(group) = self.active_group.as_mut() {
            group.ops.push(op);
            return;
        }
        self.version = self.version.wrapping_add(1);
        let commit = Commit {
            id: 0,
            kind,
            ops: vec![op.clone()],
            cursor_before: op.cursor_before,
            cursor_after: op.cursor_after,
            modified_before,
            modified_after: self.modified,
            tick,
        };
        self.history.push_commit(commit);
    }

    /// Push a pre-built commit (used by `Transaction`). Bumps version once.
    pub fn push_commit(&mut self, mut commit: Commit) -> u64 {
        if let Some(group) = self.active_group.as_mut() {
            group.ops.append(&mut commit.ops);
            return 0;
        }
        self.version = self.version.wrapping_add(1);
        self.history.push_commit(commit);
        self.history.last_commit_id().unwrap_or(0)
    }

    /// Apply an insert without recording history. Used by `Transaction`.
    pub fn apply_insert_op(&mut self, at: usize, text: &str) -> Result<AppliedOperation> {
        let text = normalize_newlines(text);
        let cursor_before = self.cursor;
        let at = at.min(self.rope.len_chars());
        let char_len = text.chars().count();
        if char_len == 0 {
            return Ok(AppliedOperation {
                forward: Operation::Insert {
                    at,
                    text: Arc::from(""),
                },
                inverse: Operation::Delete { at, len: 0 },
                cursor_before,
                cursor_after: self.cursor,
            });
        }
        self.rope.insert(at, &text);
        self.cursor = self.char_to_cursor(at + char_len);
        self.modified = true;
        Ok(AppliedOperation {
            forward: Operation::Insert {
                at,
                text: Arc::from(text.as_str()),
            },
            inverse: Operation::Delete { at, len: char_len },
            cursor_before,
            cursor_after: self.cursor,
        })
    }

    /// Apply a delete without recording history. Used by `Transaction`.
    pub fn apply_delete_op(&mut self, at: usize, len: usize) -> Result<(AppliedOperation, String)> {
        let cursor_before = self.cursor;
        let at = at.min(self.rope.len_chars());
        let end = at.saturating_add(len).min(self.rope.len_chars());
        let len = end.saturating_sub(at);
        if len == 0 {
            return Ok((
                AppliedOperation {
                    forward: Operation::Delete { at, len: 0 },
                    inverse: Operation::Insert {
                        at,
                        text: Arc::from(""),
                    },
                    cursor_before,
                    cursor_after: self.cursor,
                },
                String::new(),
            ));
        }
        let removed = self.rope.slice(at..end).to_string();
        self.rope.remove(at..end);
        self.cursor = self.char_to_cursor(at);
        self.modified = true;
        Ok((
            AppliedOperation {
                forward: Operation::Delete { at, len },
                inverse: Operation::Insert {
                    at,
                    text: Arc::from(removed.as_str()),
                },
                cursor_before,
                cursor_after: self.cursor,
            },
            removed,
        ))
    }

    /// Apply a replace without recording history. Used by `Transaction`.
    pub fn apply_replace_op(
        &mut self,
        at: usize,
        len: usize,
        text: &str,
    ) -> Result<(AppliedOperation, String)> {
        let text = normalize_newlines(text);
        let cursor_before = self.cursor;
        let at = at.min(self.rope.len_chars());
        let end = at.saturating_add(len).min(self.rope.len_chars());
        let len = end.saturating_sub(at);
        let removed = if len == 0 {
            String::new()
        } else {
            self.rope.slice(at..end).to_string()
        };
        if len > 0 {
            self.rope.remove(at..end);
        }
        let char_len = text.chars().count();
        if char_len > 0 {
            self.rope.insert(at, &text);
        }
        self.cursor = self.char_to_cursor(at + char_len);
        self.modified = true;
        Ok((
            AppliedOperation {
                forward: Operation::Replace {
                    at,
                    len,
                    text: Arc::from(text.as_str()),
                },
                inverse: Operation::Replace {
                    at,
                    len: char_len,
                    text: Arc::from(removed.as_str()),
                },
                cursor_before,
                cursor_after: self.cursor,
            },
            removed,
        ))
    }

    /// Apply an inverse/forward operation directly. Used by undo/redo/rollback.
    pub fn apply_inverse(&mut self, op: &Operation) -> Result<()> {
        match op {
            Operation::Insert { at, text } => {
                let at = (*at).min(self.rope.len_chars());
                let text = normalize_newlines(text);
                if !text.is_empty() {
                    self.rope.insert(at, &text);
                }
            }
            Operation::Delete { at, len } => {
                let at = (*at).min(self.rope.len_chars());
                let end = at.saturating_add(*len).min(self.rope.len_chars());
                if end > at {
                    self.rope.remove(at..end);
                }
            }
            Operation::Replace { at, len, text } => {
                let at = (*at).min(self.rope.len_chars());
                let end = at.saturating_add(*len).min(self.rope.len_chars());
                if end > at {
                    self.rope.remove(at..end);
                }
                let text = normalize_newlines(text);
                if !text.is_empty() {
                    self.rope.insert(at, &text);
                }
            }
            Operation::SetText { text } => {
                self.rope = Rope::from_str(&normalize_newlines(text));
            }
        }
        Ok(())
    }

    // ---------------------------------------------------------------- history

    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn history_mut(&mut self) -> &mut History {
        &mut self.history
    }

    pub fn begin_transaction(
        &mut self,
        kind: CommitKind,
        tick: u64,
    ) -> crate::transaction::Transaction<'_> {
        crate::transaction::Transaction::new(self, kind, tick)
    }

    pub fn begin_group(&mut self, kind: CommitKind, tick: u64) -> Result<()> {
        if self.active_group.is_some() {
            return Err(Error::msg("transaction already active"));
        }
        self.active_group = Some(ActiveGroup {
            kind,
            tick,
            ops: Vec::new(),
            cursor_before: self.cursor,
            modified_before: self.modified,
        });
        Ok(())
    }

    pub fn commit_group(&mut self) -> Result<Option<u64>> {
        let Some(group) = self.active_group.take() else {
            return Err(Error::msg("no active transaction"));
        };
        if group.ops.is_empty() {
            return Ok(None);
        }
        let cursor_after = self.cursor;
        let modified_after = self.modified;
        let commit = Commit {
            id: 0,
            kind: group.kind,
            ops: group.ops,
            cursor_before: group.cursor_before,
            cursor_after,
            modified_before: group.modified_before,
            modified_after,
            tick: group.tick,
        };
        let id = self.push_commit(commit);
        Ok(Some(id))
    }

    pub fn abort_group(&mut self) -> Result<()> {
        let Some(group) = self.active_group.take() else {
            return Err(Error::msg("no active transaction"));
        };
        for op in group.ops.iter().rev() {
            let _ = self.apply_inverse(&op.inverse);
        }
        self.cursor = self.clamp_cursor(group.cursor_before);
        self.modified = group.modified_before;
        Ok(())
    }

    pub fn has_active_group(&self) -> bool {
        self.active_group.is_some()
    }

    pub fn undo(&mut self) -> bool {
        let Some(commit) = self.history.pop_undo() else {
            return false;
        };
        for op in commit.ops.iter().rev() {
            let _ = self.apply_inverse(&op.inverse);
        }
        self.cursor = self.clamp_cursor(commit.cursor_before);
        self.modified = commit.modified_before;
        self.version = self.version.wrapping_add(1);
        self.history.push_redo(commit);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(commit) = self.history.pop_redo() else {
            return false;
        };
        for op in commit.ops.iter() {
            let _ = self.apply_inverse(&op.forward);
        }
        self.cursor = self.clamp_cursor(commit.cursor_after);
        self.modified = commit.modified_after;
        self.version = self.version.wrapping_add(1);
        self.history.push_undo(commit);
        true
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
        self.history.clear();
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
    use crate::pal::Clock;
    use std::cell::Cell;

    struct FakeClock {
        now: Cell<u64>,
    }

    impl FakeClock {
        fn new(start: u64) -> Self {
            Self {
                now: Cell::new(start),
            }
        }
        fn advance(&self, ms: u64) {
            self.now.set(self.now.get() + ms);
        }
        fn now_ms(&self) -> u64 {
            self.now.get()
        }
    }

    impl Clock for FakeClock {
        fn now_ms(&self) -> u64 {
            FakeClock::now_ms(self)
        }
    }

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

    #[test]
    fn coalescing_uses_fake_clock() {
        let clock = FakeClock::new(0);
        let mut buffer = Buffer::new(1);
        buffer.insert_text("a", clock.now_ms());
        clock.advance(100);
        buffer.insert_text("b", clock.now_ms());
        assert!(buffer.undo());
        assert_eq!(buffer.text(), "");

        let clock = FakeClock::new(0);
        let mut buffer = Buffer::new(1);
        buffer.insert_text("a", clock.now_ms());
        clock.advance(500);
        buffer.insert_text("b", clock.now_ms());
        assert!(buffer.undo());
        assert_eq!(buffer.text(), "a");
        assert!(buffer.undo());
        assert_eq!(buffer.text(), "");
    }

    #[test]
    fn history_limit_and_redo_behavior() {
        let mut buffer = Buffer::new(1);
        for i in 0..501u64 {
            // Use Command-kind edits (newline) or spaced ticks to avoid coalescing; easier: replace_text? No, replace_text is Command.
            // Use insert_at with newlines to force Command kind.
            buffer.insert_at(Cursor::new(0, 0), "\n", i * 1000);
        }
        // 501 commits, limit 500 -> oldest evicted
        assert_eq!(buffer.history().undo_len(), 500);
        // undo all 500 should work
        for _ in 0..500 {
            assert!(buffer.undo());
        }
        assert!(!buffer.undo());
        // redo should work and also be bounded by behavior
        for _ in 0..500 {
            assert!(buffer.redo());
        }
        assert!(!buffer.redo());
    }

    #[test]
    fn redo_cleared_on_new_edit() {
        let mut buffer = Buffer::from_text(1, "t", "abc");
        buffer.delete_range(Cursor::new(0, 0), Cursor::new(0, 1), 0);
        assert!(buffer.undo());
        assert_eq!(buffer.text(), "abc");
        buffer.insert_text("z", 1000);
        assert!(!buffer.redo());
    }

    #[test]
    fn transaction_groups_into_one_commit() {
        let mut buffer = Buffer::from_text(1, "t", "abc");
        let tick = 0;
        {
            let mut tx = buffer.begin_transaction(CommitKind::Command, tick);
            tx.delete(0, 3).unwrap();
            tx.insert(0, "xyz").unwrap();
            tx.commit().unwrap();
        }
        assert_eq!(buffer.text(), "xyz");
        assert!(buffer.undo());
        assert_eq!(buffer.text(), "abc");
        assert!(!buffer.undo());
    }
}
