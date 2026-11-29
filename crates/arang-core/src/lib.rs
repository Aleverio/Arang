//! Arang core: the editor kernel.
//!
//! The kernel is intentionally small. It provides text buffers, a cursor,
//! viewport scrolling, undo/redo, key sequence resolution and options. It has
//! no notion of modes, commands, plugins or terminals: those are provided by
//! the Lua runtime and the TUI layer.

pub mod buffer;
pub mod editor;
pub mod error;
pub mod keymap;
pub mod pal;
pub mod style;
pub mod transaction;
pub mod util;
pub mod value;
pub mod view;

pub use buffer::{Buffer, Cursor, Scroll};
pub use editor::{Editor, Message, MessageLevel, Prompt, PromptEvent};
pub use error::{Error, Result};
pub use keymap::{Action, Keymaps, Outcome};
pub use pal::{
    Clock, Fs, Input, KeyEvent, Resource, StdClock, StdFs, StdInput, StdResource, StdTerminal,
    Terminal,
};
pub use style::{ColorSpec, StyleSpec};
pub use transaction::{
    AppliedOperation, Commit, CommitId, CommitKind, History, Operation, Snapshot, Tick, Transaction,
};
pub use value::Value;
pub use view::*;
