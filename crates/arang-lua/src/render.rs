//! Render data exchanged between the Lua host and the TUI. Kept free of
//! ratatui types so plugins never depend on the frontend.
//!
//! Kontrak kanonis sekarang ada di `arang_core::view`; modul ini hanya
//! re-export untuk backward compatibility.

pub use arang_core::view::*;
