# Interface Contract — Arang Phase 0 (A8)

**Goal:** Ratatui remains first-class, but it is not the master contract for rendering.

**Status:** Draft — audit complete, recommendations documented.

---

## 1. Coupling Audit

| Component | Location | What is defined | Consumer |
|---|---|---|---|
| `ViewData` | `crates/arang-lua/src/render.rs:84-109` | Holds the entire render state for one frame: dimensions, lines, gutter, cursor, statusline, overlay, prompt, etc. | `Host::prepare_view()` produces it; the TUI (`app.rs:55-59`) receives it and passes it to `render::draw()`. |
| `DrawOp` | `crates/arang-lua/src/render.rs:47-75` | Enum of drawing operations: `Text`, `Fill`, `Box`, `Cursor`. Designed frontend-agnostic (no ratatui types). | TUI render functions; potential GUI/remote frontends. |
| `Segment` | `crates/arang-lua/src/render.rs:30-44` | Styled text segment: `text`, `style`, `align`. No ratatui dependency. | Statusline, cmdline, and gutter rendering. |
| `Host::prepare_view()` | `crates/arang-lua/src/host.rs:562` | Full logic for querying editor state (buffer, cursor, selection, options), applying highlighting via Lua hooks, computing gutter width, and producing `ViewData`. | The TUI `event_loop()` calls this every frame (`app.rs:55-59`). |

**Key observation:** `ViewData`, `DrawOp`, and `Segment` live in the **Lua** crate (`arang-lua`), not in `arang-core`. The TUI depends on `arang-tui` → `arang-lua` for these types. The contract between the core editor and the frontend is implicitly `Host::prepare_view() → ViewData → draw()`, but those types are tied to the Lua crate's render module.

---

## 2. Proposed Neutral Render Contract

### 2.1. Goals

Extract a **render contract** (a Rust trait or a set of types in `arang-core`) that describes what the frontend must provide, without exposing ratatui or Lua types in the core. The contract must:

- **Frontend-agnostic**: no ratatui, crossterm, or mlua in `arang-core`.
- **Minimal**: only the data the frontend needs to draw a frame.
- **Extendable**: new frontends (GUI, remote, embedded) can implement the contract.

### 2.2. Recommendation: arang-render OR the arang-core::view module

Per ADR-0001, there are two equivalent options:

1. **`arang-render`** (new crate): move `ViewData`/`DrawOp`/`Segment` to a neutral contract outside Lua.
2. **module `arang-core::view`**: place the render contract as a module inside `arang-core`.

**Orchestrator's default choice:** start with the `arang-core::view` module. Split into a separate `arang-render` crate only if the responsibility boundary is already clear and it provides a real benefit. Do not create a new crate if in doubt.

Minimum additions to `arang-core` (or its `view` module):

```rust
// In arang-core: arang-core/src/view.rs (or render_contract.rs)
/// A styled text run that can be drawn.
#[derive(Clone, Debug, Default)]
pub struct Segment {
    pub text: String,
    pub style: StyleSpec,  // already defined in the core
}

/// Neutral drawing operation for any frontend.
#[derive(Clone, Debug, Default)]
pub enum DrawOp {
    Text { x: i64, y: i64, text: String, style: StyleSpec },
    Fill { x: i64, y: i64, w: i64, h: i64, ch: Option<char>, style: StyleSpec },
    Box { x: i64, y: i64, w: i64, h: i64, title: Option<String>, style: StyleSpec, border: StyleSpec },
    Cursor { x: i64, y: i64 },
}

/// Complete frame of render data, frontend-agnostic.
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
```

**Move the types:** Move `ViewData`, `DrawOp`, `Segment` (and `RenderLine`, `CharSpan` if still needed) **out of `arang-lua` into `arang-core`**. The Lua crate keeps re-exports for backward compatibility, but the canonical definitions live in the core.

**Why:** This removes the odd situation where render types live in the Lua crate only because they were placed there initially. The core should own "editing geometry"; the frontend knows how to turn geometry into pixels.

### 2.3. Frontend Trait

Define a trait in `arang-core`:

```rust
pub trait RenderFrontend: Send + Sync {
    fn render(&mut self, data: &ViewData) -> anyhow::Result<()>;
    fn handle_resize(&mut self, width: u16, height: u16);
}
```

Each frontend (ratatui, GUI, remote) implements this trait. The core never depends on a concrete type.

### 2.4. Migration Path

1. **Phase 1**: Move `ViewData`, `DrawOp`, `Segment` from `arang-lua/src/render.rs` to `arang-core`. Update `arang-lua` to re-export or wrap.
2. **Phase 2**: Add the `RenderFrontend` trait to `arang-core`. Implement it for ratatui in `arang-tui`.
3. **Phase 3**: Update `Host::prepare_view()` to return core types (or keep returning `ViewData` from the core, with the Lua crate adjusting).
4. **Phase 4**: Remove the ratatui dependency from `arang-core` (feature-gated or in a separate crate).

---

## 3. Input → Render Pipeline Map

```
Input
│
├─ Key event from crossterm (or an alternative input system)
│   │
│ ├─ `input::key_to_string()` → canonical key name (e.g. "Up", "Ctrl-Q", "Tab")
│   │   └─ Location: crates/arang-tui/src/input.rs
│   │
│ ├─ `host.handle_key(&name)` → Lua-side handling
│   │   └─ `prelude.rs` subscription + command execution
│   │
│ └─ Optional: GUI/remote input bridge → the same canonical key namespace
│
▼
Lua/Host
│
├─ `host.handle_key()` processes the key
│   ├─ May emit a `buffer:change` event
│   ├─ May execute a command (search, delete, etc.)
│   ├─ May update editor state (cursor, selection, undo history)
│   └─ May trigger `ui_hook("highlight")` etc.
│
▼
Core State Update
│
├─ Edit buffer, cursor position, selection, undo history
│   └─ All in `arang-core`; no TUI/Lua types
│
▼
View Data Generation
│
├─ `Host::prepare_view(width, height)` queries core state
│   ├─ Buffer contents, cursor, selection
│   ├─ Highlighting via Lua hooks (returns `Vec<CharSpan>`)
│   ├─ Gutter computation (line numbers, relative number)
│   ├─ Statusline/cmdline construction
│   └─ Returns `ViewData` (currently from arang-lua, will move to the core)
│
▼
Frontend Render
│
├─ Trait: `RenderFrontend::render(&ViewData)`
│   ├─ **Ratatui implementation**: `arang-tui` — uses ratatui widgets, Crossterm backend
│   ├─ **GUI implementation**: hypothetical — e.g. `egui`, `wgpu`, etc.
│   ├─ **Remote implementation**: hypothetical — send `DrawOp` over the wire
│   └─ **Embedded implementation**: hypothetical — possibly no-op or minimal
│
▼
Pixels / Wire
```

**Swap points:** The only boundary that must be swappable is the **render frontend** (step 4). Everything above it — input canonicalization, Lua command execution, core state — must remain unchanged. Contract: the core produces `ViewData`; the frontend consumes `ViewData`.

---

## 4. Guarantees Against Back-Dependency

| Direction | Current state | Target state |
|---|---|---|
| `core → TUI` | Tight: `app.rs` calls `host.prepare_view()` directly; types come from `arang-lua` | Core defines `ViewData`/`DrawOp`/the `RenderFrontend` trait; the TUI implements the trait. The core never calls TUI code. |
| `core → Lua` | Lua hooks exist (`ui_hook`, `call_ui_hook`), but the core does not depend on Lua types | Core defines pure data types (`ViewData`, `DrawOp`); the Lua crate wraps/adapts. The core may have a `no-lua` build. |
| `TUI → core` | TUI calls `host.prepare_view()` and `host.emit()` | TUI calls `frontend.render()` (trait method). Core state is updated by the Lua/job system, not by the TUI. |
| `Lua → core` | Lua scripts can call `arang.fs`, `arang.buffer.edit`, etc. | The Lua API stays, but is backed by core types. No Lua type escapes into the core. |

**Enforcement:** Add `no-default-features` or a feature gate so `arang-core` can be compiled without `ratatui`, `mlua`, or any frontend type. This is also an invariant that can be tested: `cargo build --workspace --features "core-only"` must succeed.

---

## 5. Contract Tests

### 5.1. Golden Render Snapshot

- **What:** Render the state of a known document via `Host::prepare_view()` and compare the resulting `ViewData` with a golden file (`goldens/interface-contract-v0.json` or `.serde`).
- **Why:** Guarantees a stable render data structure and deterministic output from `Host::prepare_view()` for the same editor state.
- **How:**
  1. Write a small test that opens a fixed test file, runs `prepare_view`, and serializes `ViewData` (via serde) to the golden file.
  2. In CI, `cargo test --workspace` fails if the serialized output differs from the golden.
  3. After changes to `prepare_view` or render types, update the golden deliberately.

### 5.2. Key-Translation Regression

- **What:** Ensure every key sequence the TUI handles today still produces the same canonical key name.
- **Why:** Input mapping (`input::key_to_string`) is the gate between raw input and Lua commands. If the mapping changes, all keymaps and commands silently break.
- **How:**
  1. Maintain a `(raw_key, canonical_name)` table.
  2. Write a property-based test (or exhaustive, given the limited key space) that iterates all key events and asserts stable canonical names.
  3. Guard against regressions when `input.rs` is modified.

### 5.3. Feature-Gate Build

- **What:** `cargo build --workspace --no-default-features` (or with the `core-only` feature) must compile without errors.
- **Why:** Verify that `arang-core` truly has no implicit dependency on ratatui, crossterm, or mlua.
- **How:** Add a feature gate to the `Cargo.toml` dependencies and run the build. Fix any breakage.

---

## 6. Files Touched

| Path | Change |
|---|---|
| `docs/architecture/interface-contract.md` | **Created** — this document |
| `arang-core::view` (new module, or `arang-render` later) | Move `ViewData`, `DrawOp`, `Segment` from `arang-lua` to the core; add the `RenderFrontend` trait |
| `crates/arang-lua/src/render.rs` | Re-export or adapt types from the core; preserve backward compatibility |
| `crates/arang-tui/src/app.rs` | Replace the direct `host.prepare_view()` call with `frontend.render(&view_data)` via the trait |
| `crates/arang-core/Cargo.toml` | Put ratatui behind a feature flag (e.g. the `ratatui` feature) or remove it entirely from the core |

---

## 7. Risks & Open Questions

| Risk | Mitigation |
|---|---|
| Moving `ViewData`/`DrawOp`/`Segment` to the core may break Lua plugins that import these types from `arang-lua`. | Keep re-exports from `arang-lua` as `pub use arang_core::{ViewData, DrawOp, Segment};` during the transition. |
| Ratatui-specific code in `prepare_view` (e.g. `CrosstermBackend`, use of `termion`) is embedded there. | The `RenderFrontend` trait isolates ratatui details. Migrate `prepare_view` to produce core types first; the ratatui implementation adjusts. |
| Lua hooks that assemble `ViewData` fragments may depend on the current type layout. | Test with golden snapshots; the hook API stays the same (receives/returns a lua-table); only the Rust return type changes. |
| A feature-gated build may have transitive dependencies that pull in ratatui indirectly. | Use `cargo tree -i ratatui` to detect and resolve. |

---

## 8. A8 Acceptance Criteria

1. `ViewData`, `DrawOp`, `Segment` are defined in `arang-core` (not in `arang-lua`).
2. `arang-lua` re-exports these types from `arang-core` for backward compatibility.
3. The `RenderFrontend` trait exists in `arang-core`; `arang-tui` implements it.
4. `Host::prepare_view()` returns the `ViewData` type from the core.
5. `cargo build --workspace --features "core-only"` compiles successfully (no ratatui/mlua in the core).
6. Golden snapshot test for `ViewData` serialization passes.
7. Key-translation regression test passes.