//! Platform Abstraction Layer (PAL).
//!
//! Traits for platform access (files, clock, input, terminal, resources) used
//! by the kernel. `arang-core` depends on these traits, not on direct OS
//! calls. Standard-library implementations live in this module and are
//! re-exported by the `arang-platform` crate.

use std::path::Path;

/// File access: read, write, and existence checks.
///
/// Standard implementation: [`StdFs`] (on top of `std::fs`).
pub trait Fs {
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>>;
    fn write(&self, path: &Path, contents: &[u8]) -> std::io::Result<()>;
    fn exists(&self, path: &Path) -> bool;
}

/// Monotonic clock in milliseconds, for undo coalescing and internal timestamps.
pub trait Clock {
    fn now_ms(&self) -> u64;
}

/// Input from a terminal / front-end.
pub trait Input {
    fn next_key(&mut self) -> Option<KeyEvent>;
}

/// Output to a terminal / front-end.
pub trait Terminal {
    type Error;
    fn draw(&mut self, bytes: &[u8]) -> Result<(), Self::Error>;
}

/// Resources / build-target limits.
pub trait Resource {
    fn max_history_snapshots(&self) -> usize;
}

/// Temporary headless adapter placeholder for the `Input` trait.
///
/// This is NOT a real terminal implementation; it only exists so the
/// `Input`/`Terminal`/`KeyEvent` surface can be exercised in Phase 1
/// without a TUI front-end. Real terminal adapters live in `arang-tui`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyEvent;

/// `Fs` on top of `std::fs`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StdFs;

impl Fs for StdFs {
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn write(&self, path: &Path, contents: &[u8]) -> std::io::Result<()> {
        std::fs::write(path, contents)
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }
}

/// `Clock` on top of `std::time::Instant` (monotonic).
///
/// Stores the starting `Instant` so elapsed time is measured from
/// construction instead of being ~0 on every call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StdClock {
    start: std::time::Instant,
}

impl Default for StdClock {
    fn default() -> Self {
        Self {
            start: std::time::Instant::now(),
        }
    }
}

impl Clock for StdClock {
    fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
}

/// `Input` that produces no keys (headless adapter, temporary for Phase 1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StdInput;

impl Input for StdInput {
    fn next_key(&mut self) -> Option<KeyEvent> {
        None
    }
}

/// `Terminal` that ignores all drawing (headless adapter, temporary for Phase 1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StdTerminal;

impl Terminal for StdTerminal {
    type Error = std::io::Error;

    fn draw(&mut self, _bytes: &[u8]) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// `Resource` for standard builds: history capped at 500 snapshots
/// (matches `HISTORY_LIMIT` in `buffer.rs`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StdResource;

impl Resource for StdResource {
    fn max_history_snapshots(&self) -> usize {
        500
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn std_fs_roundtrip() {
        let fs = StdFs;
        assert!(!fs.exists(Path::new("does-not-exist-xyz")));

        let tmp = Path::new(".").join("arang-pal-test.tmp");
        assert!(fs.write(&tmp, b"hello").is_ok());
        assert!(fs.exists(&tmp));
        let bytes = fs.read(&tmp).expect("read written file");
        assert_eq!(bytes, b"hello");
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn std_clock_monotonic() {
        let clock = StdClock::default();
        let first = clock.now_ms();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let second = clock.now_ms();
        assert!(second >= first);
    }

    #[test]
    fn std_resource_history_cap() {
        let resource = StdResource;
        assert_eq!(resource.max_history_snapshots(), 500);
    }
}
