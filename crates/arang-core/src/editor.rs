//! The editor state machine: a list of buffers, options, messages, prompts and
//! selections. No terminal or Lua code lives here.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::buffer::{Buffer, Cursor};
use crate::pal::{Clock, Fs, StdClock, StdFs};
use crate::transaction::CommitKind;
use crate::value::Value;
use crate::{Error, ResourceBudget, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageLevel {
    Info,
    Warn,
    Error,
}

#[derive(Clone, Debug)]
pub struct Message {
    pub text: String,
    pub level: MessageLevel,
}

#[derive(Clone, Debug)]
pub struct Prompt {
    pub tag: String,
    pub label: String,
    pub input: String,
    /// Character index into `input`.
    pub cursor: usize,
}

#[derive(Clone, Debug)]
pub enum PromptEvent {
    Submit { tag: String, input: String },
    Cancel { tag: String },
    Change { tag: String, input: String },
}

pub struct Editor {
    buffers: Vec<Buffer>,
    active: usize,
    next_id: u64,
    quit: bool,
    exit_code: i32,
    message: Option<Message>,
    clipboard: String,
    options: HashMap<String, Value>,
    /// Visual mode anchor; the other end is the buffer cursor.
    selection: Option<Cursor>,
    prompt: Option<Prompt>,
    prompt_events: Vec<PromptEvent>,
    revision: u64,
    pub cwd: PathBuf,
    pub last_search: Option<String>,
    fs: Box<dyn Fs>,
    clock: Box<dyn Clock>,
    budget: ResourceBudget,
}

impl Editor {
    pub fn new() -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        Self::with(cwd, Box::new(StdFs), Box::new(StdClock::default()))
    }

    /// Build an editor with an explicit working directory and injected platform
    /// adapters. Use this to control file access and time (e.g. in tests or
    /// non-standard targets) instead of relying on the standard library.
    pub fn with(cwd: PathBuf, fs: Box<dyn Fs>, clock: Box<dyn Clock>) -> Self {
        let mut options = HashMap::new();
        options.insert("tab_width".into(), Value::Int(4));
        options.insert("line_numbers".into(), Value::Bool(true));
        options.insert("relative_numbers".into(), Value::Bool(false));
        options.insert("scroll_margin".into(), Value::Int(3));
        options.insert("wrap".into(), Value::Bool(false));
        let mut editor = Self {
            buffers: Vec::new(),
            active: 0,
            next_id: 1,
            quit: false,
            exit_code: 0,
            message: None,
            clipboard: String::new(),
            options,
            selection: None,
            prompt: None,
            prompt_events: Vec::new(),
            revision: 1,
            cwd,
            last_search: None,
            fs,
            clock,
            budget: ResourceBudget::default(),
        };
        editor.new_buffer(None);
        editor
    }

    /// Apply a resource budget from the active build profile. Existing
    /// buffers receive the new history limit; no buffer is evicted.
    pub fn set_budget(&mut self, budget: ResourceBudget) {
        self.budget = budget;
        for buffer in &mut self.buffers {
            buffer.set_history_limit(budget.history_limit);
        }
    }

    pub fn budget(&self) -> ResourceBudget {
        self.budget
    }

    fn ensure_buffer_capacity(&self) -> Result<()> {
        if self.buffers.len() >= self.budget.max_buffers {
            return Err(Error::invalid(format!(
                "resource budget: at most {} buffers for this profile",
                self.budget.max_buffers
            )));
        }
        Ok(())
    }

    fn budget_new_buffer(&self, buffer: &mut Buffer) {
        buffer.set_history_limit(self.budget.history_limit);
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Sum of buffer content versions. Changes only when text changes.
    pub fn content_revision(&self) -> u64 {
        self.buffers
            .iter()
            .fold(0u64, |acc, buffer| acc.wrapping_add(buffer.version))
    }

    pub fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    // ------------------------------------------------------------------ quit

    pub fn quit(&mut self, code: i32) {
        self.quit = true;
        self.exit_code = code;
    }

    pub fn should_quit(&self) -> bool {
        self.quit
    }

    pub fn exit_code(&self) -> i32 {
        self.exit_code
    }

    // --------------------------------------------------------------- buffers

    pub fn buffers(&self) -> &[Buffer] {
        &self.buffers
    }

    pub fn buffer_count(&self) -> usize {
        self.buffers.len()
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    pub fn active_id(&self) -> u64 {
        self.buffers[self.active].id
    }

    pub fn active_buffer(&self) -> &Buffer {
        &self.buffers[self.active]
    }

    pub fn active_buffer_mut(&mut self) -> &mut Buffer {
        &mut self.buffers[self.active]
    }

    pub fn index_of(&self, id: u64) -> Option<usize> {
        self.buffers.iter().position(|buffer| buffer.id == id)
    }

    pub fn buffer(&self, id: u64) -> Option<&Buffer> {
        self.buffers.iter().find(|buffer| buffer.id == id)
    }

    pub fn buffer_mut(&mut self, id: u64) -> Option<&mut Buffer> {
        self.buffers.iter_mut().find(|buffer| buffer.id == id)
    }

    pub fn focus(&mut self, id: u64) -> bool {
        if let Some(index) = self.index_of(id) {
            if index != self.active {
                self.active = index;
                self.selection = None;
                self.touch();
            }
            true
        } else {
            false
        }
    }

    pub fn cycle(&mut self, delta: isize) -> u64 {
        if self.buffers.len() > 1 {
            let len = self.buffers.len() as isize;
            self.active = ((self.active as isize + delta).rem_euclid(len)) as usize;
            self.selection = None;
            self.touch();
        }
        self.active_id()
    }

    pub fn new_buffer(&mut self, name: Option<String>) -> u64 {
        if self.buffers.len() >= self.budget.max_buffers {
            self.set_message(
                format!(
                    "resource budget: at most {} buffers for this profile",
                    self.budget.max_buffers
                ),
                MessageLevel::Warn,
            );
            return self.active_id();
        }
        let id = self.next_id;
        self.next_id += 1;
        let mut buffer = match name {
            Some(name) => Buffer::named(id, name),
            None => Buffer::new(id),
        };
        self.budget_new_buffer(&mut buffer);
        self.buffers.push(buffer);
        self.active = self.buffers.len() - 1;
        self.selection = None;
        self.touch();
        id
    }

    pub fn open_path(&mut self, path: impl AsRef<Path>) -> Result<u64> {
        let path = path.as_ref();
        if let Some(buffer) = self
            .buffers
            .iter()
            .find(|buffer| buffer.path.as_deref() == Some(path))
        {
            let id = buffer.id;
            self.focus(id);
            return Ok(id);
        }
        self.ensure_buffer_capacity()?;
        let id = self.next_id;
        let mut buffer = Buffer::from_file_with_fs(id, path, &*self.fs)?;
        self.budget_new_buffer(&mut buffer);
        self.next_id += 1;
        self.buffers.push(buffer);
        self.active = self.buffers.len() - 1;
        self.selection = None;
        self.touch();
        Ok(id)
    }

    /// Like [`Editor::open_path`], but a missing path becomes an empty buffer
    /// that is already associated with the file, ready to be saved.
    pub fn open_or_create_path(&mut self, path: impl AsRef<Path>) -> Result<u64> {
        let path = path.as_ref();
        if self.fs.exists(path) {
            return self.open_path(path);
        }
        if let Some(buffer) = self
            .buffers
            .iter()
            .find(|buffer| buffer.path.as_deref() == Some(path))
        {
            let id = buffer.id;
            self.focus(id);
            return Ok(id);
        }
        self.ensure_buffer_capacity()?;
        let id = self.next_id;
        let mut buffer = Buffer::named(id, crate::buffer::display_name(path));
        buffer.path = Some(path.to_path_buf());
        buffer.filetype = crate::buffer::detect_filetype(path).map(str::to_string);
        self.budget_new_buffer(&mut buffer);
        self.next_id += 1;
        self.buffers.push(buffer);
        self.active = self.buffers.len() - 1;
        self.selection = None;
        self.touch();
        Ok(id)
    }

    pub fn save(&mut self, id: Option<u64>, path: Option<PathBuf>) -> Result<PathBuf> {
        let id = match id {
            Some(id) => id,
            None => self.active_id(),
        };
        let buffer = self
            .buffers
            .iter_mut()
            .find(|buffer| buffer.id == id)
            .ok_or_else(|| Error::not_found(format!("no buffer with id {id}")))?;
        let saved = buffer.save_with_fs(path, &*self.fs)?;
        self.touch();
        Ok(saved)
    }

    /// Reload a buffer from its associated path using the injected filesystem.
    ///
    /// Returns `false` when the buffer is modified and `force` is false, so a
    /// caller can warn the user instead of silently discarding edits. A forced
    /// reload clears history and marks the buffer clean.
    pub fn reload_buffer(&mut self, id: u64, force: bool) -> Result<bool> {
        let Some(index) = self.index_of(id) else {
            return Err(Error::not_found(format!("no buffer with id {id}")));
        };
        let path = self.buffers[index]
            .path
            .clone()
            .ok_or_else(|| Error::msg("buffer has no file path (use :saveas <path>)"))?;
        if !force && self.buffers[index].modified {
            return Ok(false);
        }
        let bytes = self.fs.read(&path)?;
        let text = String::from_utf8(bytes)
            .map_err(|error| Error::msg(format!("{}: invalid UTF-8: {error}", path.display())))?;
        self.buffers[index].set_text_clean(&text);
        self.selection = None;
        self.touch();
        Ok(true)
    }

    /// Returns `false` when the buffer is modified and `force` is false.
    pub fn close_buffer(&mut self, id: u64, force: bool) -> bool {
        let Some(index) = self.index_of(id) else {
            return true;
        };
        if !force && self.buffers[index].modified {
            return false;
        }
        self.buffers.remove(index);
        if self.buffers.is_empty() {
            self.new_buffer(None);
        } else if self.active >= self.buffers.len() {
            self.active = self.buffers.len() - 1;
        } else if index < self.active {
            self.active -= 1;
        }
        self.selection = None;
        self.touch();
        true
    }

    pub fn modified_ids(&self) -> Vec<u64> {
        self.buffers
            .iter()
            .filter(|buffer| buffer.modified)
            .map(|buffer| buffer.id)
            .collect()
    }

    // ------------------------------------------------------------------ text

    pub fn text(&self, id: Option<u64>) -> Result<String> {
        let buffer = self.resolve(id)?;
        Ok(buffer.text())
    }

    pub fn lines(&self, id: Option<u64>) -> Result<Vec<String>> {
        let buffer = self.resolve(id)?;
        Ok((0..buffer.line_count()).map(|i| buffer.line(i)).collect())
    }

    pub fn replace_text(&mut self, id: Option<u64>, text: &str) -> Result<()> {
        let now_ms = self.clock.now_ms();
        let buffer = self.resolve_mut(id)?;
        buffer.replace_text(text, now_ms);
        self.touch();
        Ok(())
    }

    pub fn insert_text(&mut self, id: Option<u64>, text: &str) -> Result<()> {
        let now_ms = self.clock.now_ms();
        let buffer = self.resolve_mut(id)?;
        buffer.insert_text(text, now_ms);
        self.touch();
        Ok(())
    }

    pub fn insert_at(&mut self, id: Option<u64>, at: Cursor, text: &str) -> Result<()> {
        let now_ms = self.clock.now_ms();
        let buffer = self.resolve_mut(id)?;
        buffer.insert_at(at, text, now_ms);
        self.touch();
        Ok(())
    }

    pub fn delete_range(&mut self, id: Option<u64>, start: Cursor, end: Cursor) -> Result<String> {
        let now_ms = self.clock.now_ms();
        let buffer = self.resolve_mut(id)?;
        let removed = buffer.delete_range(start, end, now_ms);
        self.touch();
        Ok(removed)
    }

    pub fn delete_line(&mut self, id: Option<u64>, line: usize) -> Result<()> {
        let now_ms = self.clock.now_ms();
        let buffer = self.resolve_mut(id)?;
        buffer.delete_line(line, now_ms);
        self.touch();
        Ok(())
    }

    pub fn delete_forward(&mut self, id: Option<u64>, count: usize) -> Result<()> {
        let now_ms = self.clock.now_ms();
        let buffer = self.resolve_mut(id)?;
        buffer.delete_forward(count, now_ms);
        self.touch();
        Ok(())
    }

    pub fn delete_backward(&mut self, id: Option<u64>, count: usize) -> Result<()> {
        let now_ms = self.clock.now_ms();
        let buffer = self.resolve_mut(id)?;
        buffer.delete_backward(count, now_ms);
        self.touch();
        Ok(())
    }

    pub fn undo(&mut self, id: Option<u64>) -> Result<bool> {
        let buffer = self.resolve_mut(id)?;
        let changed = buffer.undo();
        if changed {
            self.touch();
        }
        Ok(changed)
    }

    pub fn redo(&mut self, id: Option<u64>) -> Result<bool> {
        let buffer = self.resolve_mut(id)?;
        let changed = buffer.redo();
        if changed {
            self.touch();
        }
        Ok(changed)
    }

    pub fn cursor(&self, id: Option<u64>) -> Result<Cursor> {
        Ok(self.resolve(id)?.cursor)
    }

    pub fn set_cursor(&mut self, id: Option<u64>, at: Cursor) -> Result<Cursor> {
        let buffer = self.resolve_mut(id)?;
        let clamped = buffer.clamp_cursor(at);
        if buffer.cursor != clamped {
            buffer.cursor = clamped;
            self.touch();
        }
        Ok(clamped)
    }

    pub fn set_cursor_line_col(
        &mut self,
        id: Option<u64>,
        line: usize,
        col: usize,
    ) -> Result<Cursor> {
        self.set_cursor(id, Cursor::new(line, col))
    }

    /// Replace the text of a single line (newlines in `text` become spaces).
    pub fn set_line(&mut self, id: Option<u64>, line: usize, text: &str) -> Result<()> {
        let now_ms = self.clock.now_ms();
        let buffer = self.resolve_mut(id)?;
        let line = line.min(buffer.line_count() - 1);
        let text = text.replace(['\n', '\r'], " ");
        let start_char = buffer.cursor_to_char(Cursor::new(line, 0));
        let len = buffer.line_char_len(line);
        {
            let mut tx = buffer.begin_transaction(CommitKind::Command, now_ms);
            tx.replace(start_char, len, &text)?;
            tx.commit()?;
        }
        self.touch();
        Ok(())
    }

    pub fn begin_buffer_transaction(&mut self, id: Option<u64>, kind: CommitKind) -> Result<()> {
        let now_ms = self.clock.now_ms();
        let buffer = self.resolve_mut(id)?;
        buffer.begin_group(kind, now_ms)
    }

    pub fn commit_buffer_transaction(&mut self, id: Option<u64>) -> Result<Option<u64>> {
        let buffer = self.resolve_mut(id)?;
        let id = buffer.commit_group()?;
        if id.is_some() {
            self.touch();
        }
        Ok(id)
    }

    pub fn abort_buffer_transaction(&mut self, id: Option<u64>) -> Result<()> {
        let buffer = self.resolve_mut(id)?;
        buffer.abort_group()?;
        self.touch();
        Ok(())
    }

    // ------------------------------------------------------------- selection

    pub fn selection(&self) -> Option<Cursor> {
        self.selection
    }

    pub fn set_selection(&mut self, anchor: Cursor) {
        self.selection = Some(anchor);
        self.touch();
    }

    pub fn clear_selection(&mut self) {
        if self.selection.take().is_some() {
            self.touch();
        }
    }

    /// Normalised (start, end) selection range, if any.
    pub fn selection_range(&self) -> Option<(Cursor, Cursor)> {
        let anchor = self.selection?;
        let cursor = self.active_buffer().cursor;
        if anchor <= cursor {
            Some((anchor, cursor))
        } else {
            Some((cursor, anchor))
        }
    }

    // --------------------------------------------------------------- message

    pub fn message(&self) -> Option<&Message> {
        self.message.as_ref()
    }

    pub fn set_message(&mut self, text: impl Into<String>, level: MessageLevel) {
        self.message = Some(Message {
            text: text.into(),
            level,
        });
        self.touch();
    }

    pub fn clear_message(&mut self) {
        if self.message.take().is_some() {
            self.touch();
        }
    }

    // ------------------------------------------------------------- clipboard

    pub fn clipboard(&self) -> &str {
        &self.clipboard
    }

    pub fn set_clipboard(&mut self, text: impl Into<String>) {
        self.clipboard = text.into();
    }

    // --------------------------------------------------------------- options

    pub fn option(&self, name: &str) -> Option<&Value> {
        self.options.get(name)
    }

    pub fn options(&self) -> &HashMap<String, Value> {
        &self.options
    }

    pub fn set_option(&mut self, name: impl Into<String>, value: Value) {
        self.options.insert(name.into(), value);
        self.touch();
    }

    pub fn option_bool(&self, name: &str, default: bool) -> bool {
        self.options
            .get(name)
            .and_then(Value::as_bool)
            .unwrap_or(default)
    }

    pub fn option_int(&self, name: &str, default: i64) -> i64 {
        self.options
            .get(name)
            .and_then(Value::as_int)
            .unwrap_or(default)
    }

    pub fn option_string(&self, name: &str) -> Option<String> {
        self.options
            .get(name)
            .and_then(Value::as_str)
            .map(str::to_string)
    }

    pub fn tab_width(&self) -> usize {
        self.option_int("tab_width", 4).clamp(1, 16) as usize
    }

    pub fn scroll_margin(&self) -> usize {
        self.option_int("scroll_margin", 3).max(0) as usize
    }

    // ---------------------------------------------------------------- prompt

    pub fn start_prompt(
        &mut self,
        tag: impl Into<String>,
        label: impl Into<String>,
        initial: impl Into<String>,
    ) {
        let input = initial.into();
        let cursor = input.chars().count();
        self.prompt = Some(Prompt {
            tag: tag.into(),
            label: label.into(),
            input,
            cursor,
        });
        self.touch();
    }

    pub fn prompt(&self) -> Option<&Prompt> {
        self.prompt.as_ref()
    }

    pub fn cancel_prompt(&mut self) {
        if let Some(prompt) = self.prompt.take() {
            self.prompt_events
                .push(PromptEvent::Cancel { tag: prompt.tag });
            self.touch();
        }
    }

    pub fn drain_prompt_events(&mut self) -> Vec<PromptEvent> {
        core::mem::take(&mut self.prompt_events)
    }

    /// Insert a chunk of text into the active prompt (used for pastes).
    pub fn prompt_insert_text(&mut self, text: &str) -> bool {
        let Some(prompt) = self.prompt.as_mut() else {
            return false;
        };

        let cleaned = text.replace(['\n', '\r'], " ");
        if cleaned.is_empty() {
            return true;
        }
        let index = byte_index(&prompt.input, prompt.cursor);
        prompt.input.insert_str(index, &cleaned);
        prompt.cursor += cleaned.chars().count();
        let tag = prompt.tag.clone();
        let input = prompt.input.clone();
        self.prompt_events.push(PromptEvent::Change { tag, input });
        self.touch();
        true
    }

    /// Returns true when the key was consumed by the prompt.
    pub fn handle_prompt_key(&mut self, key: &str) -> bool {
        let Some(prompt) = self.prompt.as_mut() else {
            return false;
        };

        let mut changed = false;
        match key {
            "Esc" => {
                let tag = prompt.tag.clone();
                self.prompt = None;
                self.prompt_events.push(PromptEvent::Cancel { tag });
                self.touch();
                return true;
            }
            "Enter" => {
                let prompt = self.prompt.take().expect("prompt exists");
                self.prompt_events.push(PromptEvent::Submit {
                    tag: prompt.tag,
                    input: prompt.input,
                });
                self.touch();
                return true;
            }
            "BSpace" => {
                if prompt.cursor > 0 {
                    let start = byte_index(&prompt.input, prompt.cursor - 1);
                    let end = byte_index(&prompt.input, prompt.cursor);
                    prompt.input.replace_range(start..end, "");
                    prompt.cursor -= 1;
                    changed = true;
                }
            }
            "Del" => {
                if prompt.cursor < prompt.input.chars().count() {
                    let start = byte_index(&prompt.input, prompt.cursor);
                    let end = byte_index(&prompt.input, prompt.cursor + 1);
                    prompt.input.replace_range(start..end, "");
                    changed = true;
                }
            }
            "Left" => {
                if prompt.cursor > 0 {
                    prompt.cursor -= 1;
                }
            }
            "Right" => {
                if prompt.cursor < prompt.input.chars().count() {
                    prompt.cursor += 1;
                }
            }
            "Home" | "C-a" => prompt.cursor = 0,
            "End" | "C-e" => prompt.cursor = prompt.input.chars().count(),
            "C-u" => {
                if prompt.cursor > 0 {
                    let end = byte_index(&prompt.input, prompt.cursor);
                    prompt.input.replace_range(0..end, "");
                    prompt.cursor = 0;
                    changed = true;
                }
            }
            "C-w" => {
                let chars: Vec<char> = prompt.input.chars().collect();
                let mut start = prompt.cursor;
                while start > 0 && chars[start - 1].is_whitespace() {
                    start -= 1;
                }
                while start > 0 && !chars[start - 1].is_whitespace() {
                    start -= 1;
                }
                if start < prompt.cursor {
                    let begin = byte_index(&prompt.input, start);
                    let end = byte_index(&prompt.input, prompt.cursor);
                    prompt.input.replace_range(begin..end, "");
                    prompt.cursor = start;
                    changed = true;
                }
            }
            "Space" => {
                insert_char(prompt, ' ');
                changed = true;
            }
            "Tab" => return false,
            _ => {
                let mut chars = key.chars();
                match (chars.next(), chars.next()) {
                    (Some(ch), None) if !ch.is_control() => {
                        insert_char(prompt, ch);
                        changed = true;
                    }
                    (Some(_), None) => {}
                    _ => return false,
                }
            }
        }

        if changed {
            let tag = prompt.tag.clone();
            let input = prompt.input.clone();
            self.prompt_events.push(PromptEvent::Change { tag, input });
            self.touch();
        }
        true
    }

    fn resolve(&self, id: Option<u64>) -> Result<&Buffer> {
        match id {
            Some(id) => self
                .buffer(id)
                .ok_or_else(|| Error::not_found(format!("no buffer with id {id}"))),
            None => Ok(self.active_buffer()),
        }
    }

    fn resolve_mut(&mut self, id: Option<u64>) -> Result<&mut Buffer> {
        match id {
            Some(id) => self
                .buffer_mut(id)
                .ok_or_else(|| Error::not_found(format!("no buffer with id {id}"))),
            None => Ok(self.active_buffer_mut()),
        }
    }
}

fn byte_index(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map(|(i, _)| i)
        .unwrap_or(text.len())
}

fn insert_char(prompt: &mut Prompt, ch: char) {
    let index = byte_index(&prompt.input, prompt.cursor);
    prompt.input.insert(index, ch);
    prompt.cursor += 1;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_focus_close() {
        let mut editor = Editor::new();
        let id = editor.open_path("Cargo.toml").unwrap();
        assert!(editor.focus(id));
        assert!(editor.close_buffer(id, false) || editor.close_buffer(id, true));
    }

    #[test]
    fn prompt_editing() {
        let mut editor = Editor::new();
        editor.start_prompt("t", "label", "");
        editor.prompt_insert_text("a");
        assert_eq!(editor.prompt().unwrap().input, "a");
    }

    #[test]
    fn selection_is_normalised() {
        let mut editor = Editor::new();
        editor.new_buffer(None);
        let id = editor.active_id();
        editor.insert_text(Some(id), "hello world").unwrap();
        editor.set_selection(Cursor::new(0, 4));
        editor.active_buffer_mut().cursor = Cursor::new(0, 1);
        assert_eq!(
            editor.selection_range(),
            Some((Cursor::new(0, 1), Cursor::new(0, 4)))
        );
    }

    #[test]
    fn new_buffer_and_text() {
        let mut editor = Editor::new();
        let id = editor.new_buffer(Some("a".into()));
        editor.insert_text(Some(id), "hello").unwrap();
        assert_eq!(editor.text(Some(id)).unwrap(), "hello");
    }

    #[test]
    fn undo_redo() {
        let mut editor = Editor::new();
        editor.insert_text(None, "hello").unwrap();
        assert!(editor.undo(None).unwrap());
        assert_eq!(editor.text(None).unwrap(), "");
        assert!(editor.redo(None).unwrap());
        assert_eq!(editor.text(None).unwrap(), "hello");
    }

    #[test]
    fn focus_unknown_buffer_is_noop() {
        let mut editor = Editor::new();
        assert!(!editor.focus(999));
    }

    #[test]
    fn set_line_is_one_undo_step() {
        let mut editor = Editor::new();
        let id = editor.active_id();
        editor.insert_text(Some(id), "abc").unwrap();
        // insert_text "abc" may coalesce as typing; force a boundary
        editor.insert_text(Some(id), "\n").unwrap();
        // buffer is "abc\n", cursor on line 1
        editor.set_line(Some(id), 0, "xyz").unwrap();
        assert_eq!(editor.text(Some(id)).unwrap(), "xyz\n");
        assert!(editor.undo(Some(id)).unwrap());
        assert_eq!(editor.text(Some(id)).unwrap(), "abc\n");
    }

    #[test]
    fn set_line_undo_with_fake_clock() {
        use crate::pal::Clock;
        use std::cell::Cell;

        struct FakeClock(Cell<u64>);
        impl Clock for FakeClock {
            fn now_ms(&self) -> u64 {
                self.0.get()
            }
        }

        let mut editor = Editor::with(
            std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")),
            Box::new(crate::pal::StdFs),
            Box::new(FakeClock(Cell::new(100))),
        );
        let id = editor.active_id();
        editor.replace_text(Some(id), "hello").unwrap();
        editor.set_line(Some(id), 0, "world").unwrap();
        assert_eq!(editor.text(Some(id)).unwrap(), "world");
        assert!(editor.undo(Some(id)).unwrap());
        assert_eq!(editor.text(Some(id)).unwrap(), "hello");
    }
}
