//! Standard-library platform adapters for Arang.
//!
//! Koleksi implementasi standar (std) dari trait PAL yang didefinisikan di
//! `arang_core::pal`. Crate ini adalah titik kumpul adaptor siap-pakai untuk
//! build standar (Linux/macOS/Windows). Target non-std dapat menyediakan
//! implementasi PAL sendiri tanpa mengubah `arang-core`.

pub use arang_core::pal::{
    Clock, Fs, Input, KeyEvent, Resource, StdClock, StdFs, StdInput, StdResource, StdTerminal,
    Terminal,
};

/// Paket adaptor standar lengkap: sistem berkas, jam, dan sumber daya bawaan std.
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
