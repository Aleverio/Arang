//! Render data exchanged between the Lua host and the TUI. Kept free of
//! ratatui types so plugins never depend on the frontend.
//!
//! The canonical contract now lives in `arang_core::view`; this module only
//! re-exports it for backward compatibility.

pub use arang_core::view::*;
