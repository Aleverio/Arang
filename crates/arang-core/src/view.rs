//! Render data exchanged between the core editor, the Lua host and the TUI.
//! Kept free of ratatui types so plugins never depend on the frontend.

use crate::{Cursor, StyleSpec};

#[derive(Clone, Debug)]
pub struct CharSpan {
    pub start: usize,
    pub end: usize,
    pub style: StyleSpec,
}

#[derive(Clone, Debug)]
pub struct RenderLine {
    pub number: usize,
    pub text: String,
    pub spans: Vec<CharSpan>,
    /// Character range selected in visual mode.
    pub selection: Option<(usize, usize)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Right,
}

#[derive(Clone, Debug)]
pub struct Segment {
    pub text: String,
    pub style: StyleSpec,
    pub align: Align,
}

impl Segment {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: StyleSpec::default(),
            align: Align::Left,
        }
    }
}

#[derive(Clone, Debug)]
pub enum DrawOp {
    Text {
        x: i64,
        y: i64,
        text: String,
        style: StyleSpec,
    },
    Fill {
        x: i64,
        y: i64,
        w: i64,
        h: i64,
        ch: Option<char>,
        style: StyleSpec,
    },
    Box {
        x: i64,
        y: i64,
        w: i64,
        h: i64,
        title: Option<String>,
        style: StyleSpec,
        border: StyleSpec,
    },
    Cursor {
        x: i64,
        y: i64,
    },
}

#[derive(Clone, Debug)]
pub struct PromptView {
    pub label: String,
    pub input: String,
    pub cursor: usize,
}

/// Everything the TUI needs to paint one frame.
#[derive(Clone, Debug, Default)]
pub struct ViewData {
    pub width: u16,
    pub height: u16,
    pub main_height: u16,
    pub gutter_width: u16,
    pub text_width: u16,
    pub tab_width: usize,
    pub scroll_top: usize,
    pub scroll_left: usize,
    pub gutter: Vec<String>,
    pub lines: Vec<RenderLine>,
    pub cursor: Option<(u16, u16)>,
    pub overlay_cursor: Option<(u16, u16)>,
    pub statusline: Vec<Segment>,
    pub cmdline: Vec<Segment>,
    pub overlays: Vec<DrawOp>,
    pub prompt: Option<PromptView>,
    pub message: Option<String>,
    pub buf_name: String,
    pub cursor_line: usize,
    pub cursor_col: usize,
    pub total_lines: usize,
    pub modified: bool,
}

/// Byte span as produced by a Lua highlighter. 1-based, inclusive, exactly
/// like `string.find` returns.
#[derive(Clone, Debug)]
pub struct ByteSpan {
    pub start: usize,
    pub end: usize,
    pub style: StyleSpec,
}

/// Marker used by the cursor helper in Lua draw callbacks.
pub fn cursor_tuple(x: i64, y: i64) -> Option<(u16, u16)> {
    if x < 0 || y < 0 || x > u16::MAX as i64 || y > u16::MAX as i64 {
        None
    } else {
        Some((x as u16, y as u16))
    }
}

pub fn cursor_from_pair(cursor: Cursor) -> (usize, usize) {
    (cursor.line, cursor.col)
}
