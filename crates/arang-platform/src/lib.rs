//! Standard-library platform adapters for Arang.
//!
//! Standard-library implementations of the PAL traits defined in
//! `arang_core::pal`. This crate collects ready-to-use adapters for standard
//! builds (Linux/macOS/Windows). Non-std targets can provide their own PAL
//! implementations without changing `arang-core`.

pub use arang_core::pal::{
    Clock, Fs, Input, KeyEvent, Resource, StdClock, StdFs, StdInput, StdResource, StdTerminal,
    Terminal,
};

/// Complete standard adapter bundle: filesystem, clock, and std-backed resources.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StdPlatform {
    pub fs: StdFs,
    pub clock: StdClock,
}

impl StdPlatform {
    pub fn new() -> Self {
        Self {
            fs: StdFs,
            clock: StdClock::default(),
        }
    }
}
