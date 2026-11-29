# Feasibility `no_std` — Arang `arang-core`

**Task:** `a2-no-std-feasibility` (model: seaglass-alpha-free)\
**Worktree:** `/tmp/opencode/arang-orchestration/wt/a2`\
**Tried on:** `crates/arang-core` (Rust edition 2021, `rustc 1.100.0`, `cargo 1.100.0`)\
**Status:** draft — Phase 0 audit document, not an implementation. All lines refer to the working snapshot in this worktree.

---

## 1. Short conclusion (read this first)

`arang-core` **cannot yet** be compiled to a `no_std` target at present. There is no `#![no_std]`, no explicit `alloc` crate, and the core still holds direct file access (`std::fs`), system time (`std::env::current_dir`, `std::time::Instant`), and `std::io::Error` in the public `Error`. Its dependency `ropey` is also not `no_std`/`alloc-only`.

**Conclusion:** **Not feasible** for a `no_std` compile spike from the current code. Minimum prerequisites before running the spike:

1. `#![no_std]` + `extern crate alloc;` in `arang-core`, then replace all small `std::` usages with `core`/`alloc`.
2. Move all file I/O (`Buffer::from_file`, `Buffer::save`, `Editor::open_path/open_or_create_path/save`, `path.exists()`) to a PAL adapter (not in the core; see RULES.md #19 in full).
3. Replace `std::time::Instant::now()` with `Clock` (PAL trait) or an injected monotonic `u64` ms counter; undo coalescing must be deterministic (see A5).
4. Replace `HashMap<String, Value>` (`editor.rs:48`) with `alloc::collections::BTreeMap` or `hashbrown` (without `RandomState`, which needs the OS).
5. `std::error::Error` → `core::error::Error` (stable since Rust 1.81; rustc 1.100 has it), `std::fmt` → `core::fmt`, `std::mem` → `core::mem`, `std::result` → `core::result`.
6. `ropey` needs a fork/patch for `no_std`+`alloc` (or a different text engine) before MCU/bare-metal targets.
7. `unicode-width` 0.2.0 already has `#![no_std` without `alloc` — safe.

After (1)–(5), `no_std`+`alloc` on a Linux/PC-class target (e.g. `x86_64-unknown-none` + a custom global allocator) can be attempted. Arduino/MCU/bare-metal targets without atomic CAS remain long-term research (PRD §9.1), because `ropey` needs `Arc` and `alloc` is not guaranteed to be available.

---

## 2. Audit scope

Files read in `crates/arang-core/src/`:

| File | Responsibility |
|---|---|
| `lib.rs` | kernel root, re-exports |
| `buffer.rs` | text buffer, undo/redo, file load/save, filetype |
| `editor.rs` | buffer list, options, cwd, prompt, clipboard |
| `error.rs` | kernel `Error`, `Result` |
| `keymap.rs` | key sequence resolution |
| `style.rs` | `ColorSpec`, `StyleSpec`, colors |
| `util.rs` | character display width |
| `value.rs` | `Value` (its options) |

Out of scope: `arang-lua`, `arang-tui`, `arang` (Lua, TUI, CLI). Note: `ropey` (text engine) and `unicode-width` (character width) are the only external dependencies of `arang-core`.

---

## 3. Inventory of `std` usage in `arang-core`

### 3.1 `std::fs`

| file:line | line | description |
|---|---|---|
| `buffer.rs:3` | `use std::fs;` | import |
| `buffer.rs:98` | `let bytes = fs::read(path)?;` | `Buffer::from_file` — read file |
| `buffer.rs:384` | `fs::write(&target, text)?;` | `Buffer::save` — write file |

There is no other `std::fs` in `keymap.rs`, `style.rs`, `util.rs`, `value.rs`, `lib.rs`.

### 3.2 `std::env`

| file:line | line | description |
|---|---|---|
| `editor.rs:60` | `let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));` | `Editor::new()` — initial cwd from the OS |

`std::env` does not appear in `buffer.rs` or elsewhere.

### 3.3 `std::io`

| file:line | line | description |
|---|---|---|
| `error.rs:6` | `Io(std::io::Error),` | public `Error::Io` variant |
| `error.rs:46-50` | `impl From<std::io::Error> for Error` | conversion |

There is no direct `std::io::{Read, Write}` in `arang-core` (only via `ropey`: `Rope::from_reader`/`write_to`, see §5).

### 3.4 `std::time`

| file:line | line | description |
|---|---|---|
| `buffer.rs:5` | `use std::time::{Duration, Instant};` | import |
| `buffer.rs:49` | `const COALESCE: Duration = Duration::from_millis(400);` | undo coalescing limit |
| `buffer.rs:66` | `last_edit: Option<Instant>,` | `Buffer` field |
| `buffer.rs:277` | `let now = Instant::now();` | `push_history` — system time, **non-deterministic** (see A5) |
| `buffer.rs:282` | `now.duration_since(last) < COALESCE` | compare times |

`Duration` itself is in `core::time::Duration`; only `Instant::now()` needs the OS.

### 3.5 `HashMap`

| file:line | line | description |
|---|---|---|
| `editor.rs:4` | `use std::collections::HashMap;` | import |
| `editor.rs:48` | `options: HashMap<String, Value>,` | `Editor.options` field |
| `editor.rs:61` | `let mut options = HashMap::new();` | `Editor::new()` initialization |
| `editor.rs:462-464` | `pub fn options(&self) -> &HashMap<String, Value>` | public API |

`std::collections::HashMap` needs `RandomState` (randomness from the OS); in `no_std` it must be replaced with `alloc::collections::BTreeMap` or `hashbrown` with a fixed hasher. (Note: `keymap.rs:7` uses `BTreeMap` — that is `std::collections::BTreeMap`, available as `alloc::collections::BTreeMap`.)

### 3.6 Other `std::` occurrences in `arang-core`

| crate | file:line | `std::` | description |
|---|---|---|---|
| arang-core | `buffer.rs:4` | `std::path::{Path, PathBuf}` | file paths, no `core` equivalent |
| arang-core | `buffer.rs:102` | `path.to_path_buf()` | `PathBuf` |
| arang-core | `buffer.rs:414` | `path.file_name()` | `Path::file_name` |
| arang-core | `buffer.rs:420` | `path.extension()` | `Path::extension` |
| arang-core | `editor.rs:54` | `pub cwd: PathBuf` | public field |
| arang-core | `editor.rs:217` | `path.exists()` | file syscall via `std::path` |
| arang-core | `editor.rs:231` | `path.to_path_buf()` | `PathBuf` |
| arang-core | `editor.rs:532` | `std::mem::take(...)` | → `core::mem::take` |
| arang-core | `error.rs:1` | `std::fmt` | → `core::fmt` |
| arang-core | `error.rs:37` | `std::error::Error` | → `core::error::Error` (Rust ≥1.81) |
| arang-core | `error.rs:52` | `std::result::Result` | → `core::result::Result` |

All heap allocations (`String`, `Vec`, `format!`, `to_string()`, `Cow`) need `alloc` even when they are not direct `std`; `no_std` + `alloc` is still required because of `Value::Str(String)`, `Buffer.text()`/`line()` (`buffer.rs:109-127`), `normalize_newlines` (`buffer.rs:405-411`), `display_name` (`buffer.rs:413-417`), and `options`.

Not found: `std::thread`, `std::process`, `std::net`, `std::os`, `std::panic`, or the macros `print!`/`println!`/`eprintln!` in `arang-core`.

---

## 4. Code paths that hold `std` directly

1. `Editor::new()` (`editor.rs:60`): `std::env::current_dir()` → `cwd: PathBuf`.
2. `Editor::open_path()` (`editor.rs:192-211`): → `Buffer::from_file` → `fs::read` (`buffer.rs:98`).
3. `Editor::open_or_create_path()` (`editor.rs:215-239`): `path.exists()` (`editor.rs:217` — syscall!).
4. `Editor::save()` (`editor.rs:241-252`): → `Buffer::save()` → `fs::write` (`buffer.rs:384`).
5. `push_history()` (`buffer.rs:275-292`): `Instant::now()` (`buffer.rs:277`) for undo coalescing.
6. `Error::Io(std::io::Error)` (`error.rs:6`, `:46-50`) — I/O error appears in the core's public API.

All of these must leave the core before `#![no_std]`.

---

## 5. Verifying `ropey` and `unicode-width` from the local registry

Read directly from `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/` (not installed, no `cargo update`).

### `ropey` 1.6.1

- Location: `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/ropey-1.6.1/`
- `Cargo.toml` features: `default = ["unicode_lines", "simd"]`, other features `cr_lines`, `small_chunks`, `simd`. **There is no `no_std` or `alloc` feature.**
- Code (`src/lib.rs`, `src/rope.rs`, `src/iter.rs`): **not** `#![no_std]`.
- Relevant `std` usage in `ropey` itself:
  - `src/rope.rs:2` `use std::sync::Arc;` → needs `alloc::sync::Arc` (only if the target has atomic CAS; simple MCUs often do not).
  - `src/rope.rs:129`, `:216` `Rope::from_reader`/`write_to` → `std::io::{Read, Write}` — std-only, needs feature gating or removal.
  - `src/lib.rs:287-298` `impl std::error::Error for Error` (+ outdated `cause`) → `core::error::Error` (1.81+).
  - `src/lib.rs:303-304`, `:369-370`, `src/rope.rs:2074-2086` → `std::fmt`, `std::hash` (bring in from `core`).
  - `src/rope.rs:3317+` `use std::borrow::Cow;` → `alloc::borrow::Cow`.
- `str_indices` 0.4.4 and `smallvec` 1.16.6 are both `#![no_std]` (verified from source), so the tree under `ropey` is safe; what is not safe is the `ropey` crate itself.

**`ropey` verdict:** **No `alloc`-only / `no_std` mode.** For `no_std`, a fork/patch of `ropey` is required (remove `std::io`, replace `Arc` with `alloc::sync::Arc` or `Rc`, replace the error trait), or replace the text engine (e.g. `crop`, `jumprope`, or a custom implementation). PRD note §6.1: the Rope vs Piece Table decision is not final, so swapping engines is still reasonable in Phase 1.

### `unicode-width` 0.2.0

- Location: `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/unicode-width-0.2.0/`
- `src/lib.rs:176`: **`#![no_std]`**. It does not need `alloc` at all (`UnicodeWidthChar::width` is a pure static table).
- Features: `cjk` (default), `no_std`, `rustc-dep-of-std`. The `no_std` feature is largely a compatibility measure; the crate is already `no_std` by default.
- `arang-core` uses `unicode-width = "0.2"` via the workspace → resolved `0.2.0` (see `Cargo.lock`). `util.rs:4` uses `unicode_width::UnicodeWidthChar`.

**`unicode-width` verdict:** **Safe for `no_std`+`alloc` (even without `alloc`).** Set `default_features = false` if you want to save CJK data, but it is not required.

`cargo tree -p arang-core --offline`:
```
arang-core v0.1.1
├── ropey v1.6.1
│   ├── smallvec v1.16.6
│   └── str_indices v0.4.4
└── unicode-width v0.2.0
```

`cargo test -p arang-core --offline`: **19 passed, 0 failed** (current baseline, no code changed).

---

## 6. Problem analysis for `no_std`

| Problem | Location | `no_std` impact | Resolution |
|---|---|---|---|
| `fs::read`/`fs::write` | `buffer.rs:98`, `:384` | `std::fs` does not exist in `no_std` | Move to the `Fs` trait in the PAL adapter; core only processes `&[u8]`/`String` |
| `path.exists()` | `editor.rs:217` | file syscall | Move to `Fs::exists` |
| `std::env::current_dir()` | `editor.rs:60` | `std::env` does not exist | Inject `cwd` from PAL at construction |
| `Path`/`PathBuf` | `buffer.rs:4`, `editor.rs:5` | `std::path` does not exist | Custom path type or `&str`/`Utf8Path` in PAL; core keeps plain strings |
| `Instant::now()` | `buffer.rs:277` | `std::time::Instant` does not exist | `Clock` trait (see §7) or `u64` ms counter |
| `std::io::Error` | `error.rs:6`, `:46-50` | `std::io` does not exist | Remove the `Io` variant from the core `Error`; wrap in the adapter |
| `HashMap` | `editor.rs:48` | `RandomState` needs the OS | `BTreeMap` or `hashbrown` |
| `std::mem::take` | `editor.rs:532` | available in `core::mem` | change import |
| `std::fmt` / `std::error::Error` | `error.rs:1`, `:37` | available in `core` (Rust ≥1.81) | change import |
| `ropey` | `Cargo.toml` | not `no_std` | fork/patch or replace engine (see §5) |
| Allocations (`String`, `Vec`, `format!`) | many | need `alloc` | `#![no_std] + extern crate alloc;` |
| `Duration::from_millis` | `buffer.rs:49` | `core::time::Duration` is safe | no change needed |

`no_std` + `alloc` is the lowest realistic assumption for `arang-core` (the heap is still used by `String`/`Vec`/`Rope`). `no_std` without `alloc` (pure `core` subset, e.g. very small MCUs) requires a major rewrite of `Buffer`/`Editor` without `String`/`Vec` — outside Phase 1.

Additional concern: `push_history` uses `Instant::now()` for coalescing. This is not only a `no_std` issue, but **non-deterministic** (depends on wall-clock/real time) — A5 already flagged it for design work on group/commit. For `no_std`, use an injected `Clock::now_ms()` so coalescing can be re-tested and deterministic.

---

## 7. Proposed minimal PAL traits

The PAL (Platform Abstraction Layer, PRD §5.2) is placed outside `arang-core` (per RULES.md: the FS abstraction belongs in the platform adapter, not the core). The following trait proportions are sufficient for a `no_std` spike:

```rust
// In arang-core::pal (traits only, no std impl), or a new `arang-platform` crate.

/// File access: implemented in the PAL adapter (std: std::fs; embedded: flash/SD).
pub trait Fs {
    type Error;
    fn read(&self, path: &PathRef) -> Result<Vec<u8>, Self::Error>;
    fn write(&self, path: &PathRef, contents: &[u8]) -> Result<(), Self::Error>;
    fn exists(&self, path: &PathRef) -> bool;
}

/// Monotonic clock for undo coalescing and internal timestamps.
pub trait Clock {
    fn now_ms(&self) -> u64;
}

/// Terminal/input: received by the frontend (TUI/GUI/remote), not owned by the core directly.
pub trait Input {
    fn next_key(&mut self) -> Option<KeyEvent>;
}
pub trait Terminal {
    fn draw(&mut self, ops: &[DrawOp]) -> Result<(), TerminalError>;
}

/// Allocation source / resource limits for constrained targets.
pub trait Allocator {
    fn available_heap(&self) -> Option<usize>;
}
pub trait Resource {
    fn max_history_snapshots(&self) -> usize; // e.g. 500 on full, smaller on constrained
}
```

`PathRef` is a neutral path type (not `std::path::Path`), e.g. a wrapper over UTF-8 `&str`, so the core does not depend on `std::path`.

In short: the core receives `Clock` and `Fs` via constructor parameters / trait objects, and **never** calls `std::fs`/`std::env`/`std::time::Instant` directly. `Editor::new()` (std-only) may remain on the std adapter side, while `Editor::new_with(cwd, clock, fs)` is the `no_std` version.

---

## 8. Profile matrix (PRD §10)

| Profile | Target | Realistic in Phase 1? | Reason |
|---|---|---|---|
| **Full** | Linux/macOS/Windows, std + Lua + ratatui TUI | ✅ Yes | Same as today; Phase 1 baseline |
| **Minimal** | Linux/PC, std, without optional components (LSP, Tree-sitter, debug) | ✅ Yes | Just disable components; core still uses std |
| **Lightweight** | Low-end laptop, std, selected components, smaller history | ✅ Yes | Build configuration, no `no_std` needed |
| **Development** | Developers, std + all test harnesses + debug asserts | ✅ Yes | Suitable for Phase 1 CI (`cargo test --workspace`) |
| **Embedded Experiment** | Raspberry Pi / MCU / bare metal, `no_std`+`alloc` subset | ❌ Not yet | Needs (1)-(6) in §1 + `ropey` fork + PAL adapter + global allocator; Phase 5 research per PRD §9.1 |

**Recommendation:** Phase 1 targets only `std` (Full/Minimal/Lightweight/Development). `no_std`+`alloc` is attempted as a separate spike after §1–(6) are complete; Arduino/MCU/bare-metal targets without `alloc` are flagged as long-term research, not a Phase 1 commitment (PRD §17 non-goal: "forcing all devices to have the same kernel", "all embedded targets at once").

---

## 9. Conclusion

`arang-core` is currently **not feasible** to compile for `no_std`. Main blockers: `std::fs` (file read/write), `std::env::current_dir()`, `std::time::Instant::now()`, `std::io::Error` in the public API, `HashMap`, and `std::path`, plus `ropey` which is not `no_std`. `unicode-width` is already safe.

Minimum prerequisites before running the `no_std` spike: complete (1)–(6) in §1, then try compiling to a `no_std`+`alloc` target with `#[global_allocator]` and a minimal PAL adapter (`Fs`, `Clock`). There is no need to wait for the final Rope vs Piece Table decision (PRD §6.1), but `ropey` must be forked/replaced before targeting MCUs.

---

## 10. Verification performed (no code changed)

- `grep -rn 'std::' crates/arang-core/src` → full list in §3.
- `cargo tree -p arang-core --offline` → dependency graph in §5.
- `cargo test -p arang-core --offline` → 19 passed, 0 failed (baseline).
- Read local registry sources: `ropey-1.6.1`, `unicode-width-0.2.0`, `str_indices-0.4.4`, `smallvec-1.16.6` in `~/.cargo/registry/src` → §5.

No new dependencies installed, no `cargo update`, no scripts from the internet.
