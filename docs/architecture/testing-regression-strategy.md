# Arang Testing & Regression Strategy

Version: living document (Phase 6 stabilization update). The Phase 0 audit
below is kept as the historical baseline; counts and paths in sections 2–7 are
not the current inventory.

This document describes strategy. Current enforcement lives in
`bash scripts/stability-check.sh` (formatting, tests, benchmark, whitespace) and
`crates/arang-lua/tests/api_surface.rs` (published Lua surface). API tiers are
defined in `docs/architecture/api-stability.md`.

---

## 0. Current state (Phase 6)

- The workspace test suite is the source of truth for the current test count;
  run `bash scripts/stability-check.sh` to get a concise pass/fail summary.
- Implemented: deterministic core text/history tests, recorded runtime Lua
  scenarios, file-workflow smoke tests through the `ar` binary, capability and
  owner isolation tests, typed event/command contract tests, module lifecycle
  tests, resource-profile tests, and the published Lua surface regression.
- Implemented: the reproducible text benchmark (`text_bench` example) with p50,
  p95, throughput, and peak RSS output. No criterion/fuzz dependency was added.
- Still open: golden render snapshots, fuzz/property generators beyond the
  existing deterministic history regression, on-hardware Raspberry Pi smoke
  runs, and non-Linux runtime tests in CI. These remain proposals, not gate
  requirements.

## 1. Summary

Arang currently has **32 tests**, all small unit/integration tests, with no property-based tests, fuzz, golden snapshots, performance testing, runtime-compat, platform-specific, or failure-recovery tests. CI only runs `cargo fmt --check` + `cargo test --workspace` on Linux GNU, with a release build matrix for GNU/musl, macOS, and Windows.

Strategy for this phase: **add no new dependencies**; use std + existing crates (`ropey`, `unicode-width`, `mlua`, `ratatui`, `crossterm`). Priority order: (1) deterministic kernel text/history tests, (2) recorded key-sequence regression harness, (3) golden render + key-translation, then property/fuzz/perf in Phase 1.

---

## 2. Current test inventory

Total: **32 tests**, 0 failures, all in this worktree.

| Crate / file | Count | Type | Coverage |
|---|---:|---|---|
| `crates/arang-core/src/buffer.rs` | 7 | unit | insert/delete cursor, undo coalescing, undo/redo roundtrip, trailing newline, delete last line, filetype/display name |
| `crates/arang-core/src/editor.rs` | 3 | unit | open/focus/close buffer, prompt editing, selection normalization |
| `crates/arang-core/src/keymap.rs` | 6 | unit | single key, long pending sequence, replay of a shorter binding, unhandled, Esc, keymap replacement |
| `crates/arang-core/src/style.rs` | 1 | unit | style |
| `crates/arang-core/src/util.rs` | 2 | unit | display column, line-number width |
| **`crates/arang-core` total** | **19** | | |
| `crates/arang-lua/tests/runtime.rs` | 11 | runtime integration | load runtime, edit text, enter/backspace, delete+paste, operator-motion, repeat motion, visual delete, undo, search prompt, write file, load config (`:47-174`) |
| `crates/arang-tui/src/input.rs` | 1 | unit | canonical key name mapping |
| `crates/arang/src/update.rs` | 1 | unit | self-update target platform detection (`detect_target`) |
| **Total** | **32** | | |

Important notes from the code audit:

- `buffer.rs:3-5` uses `std::fs`, `std::path`, `std::time` directly — the kernel core already depends on std, it is not free `no_std`.
- `buffer.rs:48-49`: `HISTORY_LIMIT = 500`, `COALESCE = 400ms` via `Instant::now()` — **non-deterministic** (depends on real time), bad for replay regressions.
- `buffer.rs:96-105` (`from_file`) and `buffer.rs:373-390` (`save`) use the filesystem directly.
- `buffer.rs:109-127`: `text()`/`line()` convert the whole rope to `String` — expensive for large files.
- `buffer.rs:267-292`: snapshots clone the whole Rope per edit, `undo.remove(0)` is O(n).
- `editor.rs:4`, `:60`: `HashMap` + `std::env::current_dir()`; one `cwd: PathBuf` (`editor.rs:54`) — no multi-root workspace.
- `editor.rs:386-396`: `set_line` = delete + insert, two separate history steps, not one atomic transaction.
- `error.rs:6`, `:46-50`: the error type `arang_core::Error` already exists (`Io`, `Message`, `Invalid`, `NotFound`); new public APIs should return it or a clearly defined error type of their own.
- `keymap.rs:9-42`, `:132-171`: the kernel only knows `Action{name, args}`; the command registry lives entirely in Lua (`prelude.rs:40-51`, `api.rs:977-1044`).
- Events are still Lua strings (`arang.on/off/emit`, `api.rs:27-48`; host emits `buffer:change`, `host.rs:411-418`; global Lua subscription ID, `prelude.rs:53-83`).
- `runtime.rs:135-174` (`command_prompt_writes_file`, `config_file_is_loaded`) uses `std::env::temp_dir().join(format!("arang-...-{}", std::process::id()))` — PID-based paths collide when tests run in parallel on one machine.

---

## 3. Current CI

From `.github/workflows/build-release.yml`:

- `test` job (ubuntu-latest): `cargo fmt --all --check` (line 33), `cargo test --workspace` (line 36), Rust stable + rustfmt, Swatinem/rust-cache (lines 17-36).
- `build` job: matrix release build `-p arang` for 8 targets: Linux GNU x86_64/aarch64, Linux musl x86_64/aarch64, macOS Intel/Apple Silicon, Windows x64/ARM64 (lines 38-80). No tests in the build matrix — release builds only.
- No clang/musl unit tests, no parallel tests with `--test-threads`, no benchmarks.

---

## 4. What is missing (gaps)

This list becomes the Phase 1 test backlog:

1. Property-based tests (e.g. undo/redo must return to the original text after a number of random operations are reversed).
2. Fuzz (random key input must not panic the kernel/host).
3. Golden snapshot regression (render `ViewData` compared against golden files; detects visual regressions).
4. Performance/benchmark testing (edit latency, peak memory, undo/redo, large-file open) — spec in A4.
5. Runtime-compat tests (several Lua/runtime versions, stable API).
6. Platform-specific tests (musl, Windows case-insensitive paths, `no_std` subset).
7. Failure-recovery tests (plugin load failure, broken config, hook errors must not kill the editor).
8. Recorded key-sequence regression harness (details in section 5).

---

## 5. Proposal: recorded key-sequence regression harness

Problem: `runtime.rs:135-174` writes to a PID-based temp dir, which collides under parallel execution.

Harness design (no new dependencies):

- `tests/regression/recorded.rs`: a list of scenarios, each containing a sequence of canonical keys (e.g. `["i", "h", "e", "l", "l", "o", "Esc", ":w", " ", "path", "Enter"]`) and the expected result (buffer contents, messages, files on disk).
- Each scenario uses a **unique temp dir per scenario** (name derived from a scenario hash + index, not PID), cleaned up afterwards. No two tests write to the same file → safe for multi `--test-threads`.
- Driver: `Host::new` → `HostOptions` with `runtime_dir` pointing to `runtime/`, `config_file = None`, `plugin_dir = None`, `log_path = None`; then `host.handle_key` for each key; assert the result.
- Record: the environment variable `ARANG_RECORD=1` stores actual results into golden files (used when intentionally changing behavior, with review).
- File scheme: `tests/regression/scenarios/*.json` or a static Rust module; start with static Rust to avoid needing a new JSON parser.

Initial coverage: typing text, undo/redo, save/open file, search prompt, mode switching, `:w` command, missing files.

Simplicity first: this harness can be derived from the existing `runtime.rs` without changing editor behavior.

---

## 6. Checklist: 10 PRD acceptance criteria → test/benchmark

| # | Acceptance criteria (PRD §18) | Test/benchmark proving it |
|---|---|---|
| 1 | Editor can be installed and used immediately | `cargo test --workspace` passes; runtime loads without errors (`runtime_loads_cleanly`, `:47-56`) |
| 2 | Kernel has clear separation of responsibilities | `arang-core` free of ratatui/crossterm/mlua (see A1); kernel tests need no terminal |
| 3 | Text engine passes integrity testing | buffer tests (insert/delete/cursor/line), undo/redo roundtrip tests |
| 4 | Undo/redo is consistent | undo/redo tests, coalescing tests, property-based undo back to the initial state |
| 5 | Lua controls editor behavior via the API | 11 runtime tests (`arang.edit`, `arang.buffer.*`, `arang.cmd`, `arang.fs`) |
| 6 | Ratatui is not a dependency of the whole kernel | `arang-core` tests without TUI features; golden render only at the TPI layer |
| 7 | Optional components need not be loaded | host test with `plugin_dir = None`, empty config does not panic |
| 8 | Architecture enables extensions | register/hook/overlay tests via the Lua API, unload cleans up hooks |
| 9 | Interoperability specs are documented | this document + manifest spec (A9) are available and reviewed |
| 10 | Performance measured via reproducible benchmarks | A4 benchmark spec (Rope vs Piece Table), measure p50/p95, memory |

---

## 7. Recommended Phase 1 test addition order (without installing new dependencies)

The order is chosen so each step can be verified with `cargo test --workspace` alone:

1. **Fix determinism in existing tests**: replace the forced time in history coalescing (`buffer.rs:48-49`, `:275-292`) with an injectable/fake clock so undo/redo tests can replay the same instants. This does not change behavior; it only makes tests stable.
2. **Recorded key-sequence harness** (`tests/regression/recorded.rs`) with 5-10 main scenarios from `runtime.rs`; run with multiple `--test-threads` to prove there are no temp path collisions (`runtime.rs:135-174`).
3. **Simple property-based undo/redo** with no new crate: a random key generator using a small `std` LCG with a fixed seed; assert that after N operations + N undos the text returns to the initial state.
4. **Golden render snapshots** for `ViewData` in `arang-lua` (not ratatui); compare `prepare_view` output with golden text files.
5. **Failure recovery**: erroring plugins, broken config, panicking hooks — the editor keeps running and errors are logged (`report_hook_error`, `host.rs:442-447`).
6. Last (needs a proposal first): fuzz, benchmarks (criterion, see A4), platform-specific, `no_std` smoke compile.

Every new test must live in one isolated test file, must not change existing editor behavior, and must pass `cargo fmt --check`.

---

## 8. Environment verification note (not a repo issue)

The local build failed because `~/.local/bin/ar` (a 7.9 MB file, not GNU binutils) shadowed `/usr/bin/ar` on PATH. The build succeeded after `export PATH=/usr/bin:$PATH`. This is a work-environment note; nothing needs to change in the repo. GitHub Actions CI uses the runner's built-in toolchain and is unaffected.

Verification commands run (all passed):

- `cargo test --workspace` → 32 tests passed (19 `arang-core`, 11 `arang-lua` runtime integration, 1 `arang-tui`, 1 `arang`), 0 failures.
- `cargo fmt --all --check` → clean, no changes.

---

## 9. Risks

- Runtime tests write to real files (`command_prompt_writes_file` writes `out.txt`); they must stay isolated from parallel tests or be moved to a unique temp dir.
- `Instant::now()` in coalescing makes history time-dependent; fast parallel tests can produce varying results.
- There are no performance tests yet, so edit-speed regressions go undetected until the A4 benchmark is implemented.
