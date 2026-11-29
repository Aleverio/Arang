# ADR-0001 — Layer Boundaries (Arang Phase 0)

## Status
Accepted (draft review).

## Context
Before creating a new crate, the layer boundaries must be made explicit to avoid cross-dependencies and prevent Ratatui/Lua from leaking into the kernel. The audit was performed on the Phase 0 worktree.

## Evidence: `arang-core` is free of `ratatui`, `crossterm`, `mlua`
- Search `grep -rn "ratatui|crossterm|mlua" crates/arang-core/` → **0 results**.
- `crates/arang-core/Cargo.toml` dependencies are only `ropey` and `unicode-width`.
- `crates/arang-lua/Cargo.toml` depends on `arang-core` + `mlua`; `crates/arang-tui/Cargo.toml` depends on `arang-core` + `arang-lua` + `ratatui` + `crossterm`.

## Contract for 5 layers (a contract, not yet required to be crates)
1. **Kernel** — core editor logic: buffer, cursor, selection, keymap, history, transaction, event contract, command action. Free of direct UI/runtime/FS access.
2. **Platform Abstraction (PAL)** — abstraction of FS, clock, terminal/input, threading, resource. The kernel depends on PAL traits, not on OS implementations.
3. **Runtime** — Lua (and alternatives via contract) for behavior: mode, keymap, command, plugin, config. Depends on Kernel + PAL, not the other way around.
4. **Component** — LSP, Tree-sitter, search, file explorer, git, etc. Optional, loaded as needed, not required by default.
5. **Interface** — render/input frontend: Ratatui first, with GUI/remote/embedded possible. Depends on a neutral render contract.

## Mapping of the current 4 crates to layers
| Crate | Main layer | Notes |
|---|---|---|
| `arang-core` | Kernel | Free of ratatui/crossterm/mlua; does it contain FS? audit A2. |
| `arang-lua` | Runtime | Holds `ViewData`/`DrawOp`/`Segment` (render.rs) → coupling to Interface. |
| `arang-tui` | Interface | Calls `Host::prepare_view` directly. |
| `arang` (bin) | Composition root | Composes core+lua+tui. |

## Recorded coupling risks
- The `ViewData` render contract is still owned by `arang-lua` (`crates/arang-lua/src/render.rs:47-109`).
- The TUI calls `Host::prepare_view` directly (`crates/arang-tui/src/app.rs:55-59`).
- Consequence: the frontend cannot be swapped without touching the Lua crate; the render contract is not neutral.

## Recommended new crates for Phase 1 (max. 3)
1. `arang-render` (or module `arang-core::view`): move `ViewData`/`DrawOp`/`Segment` to a neutral contract outside Lua. High priority because it breaks the Interface↔Runtime coupling.
2. `arang-pal`: minimal PAL traits (fs, clock, terminal/input, resource) so `arang-core` stays free of direct FS access.
3. `arang-event` (optional, can be deferred): typed event + subscription lifecycle. May be merged into core if the boundary is not yet clear.

Do not create 21 crates at once; a new crate is justified only when the responsibility boundary is clear and it provides a real benefit.

## Verification checklist for the 10 PRD acceptance criteria
1. Editor can be installed and used immediately → smoke run binary `ar` + test build.
2. Kernel has a clear separation of responsibilities → this ADR + Cargo dependency graph.
3. Text engine passes integrity testing → buffer test suite (see A4/A10).
4. Undo/redo is consistent → property test (A5/A10).
5. Lua controls behavior via the API → runtime integration test (11 tests).
6. Ratatui is not a dependency of the whole kernel → `arang-core` Cargo.toml does not include ratatui.
7. Optional components are not required to load → build profile / feature flags (A2/A7).
8. Architecture allows extension → manifest + capability (A3/A9).
9. Interoperability specification is documented → `docs/specifications/*` (A9).
10. Performance is measurable via reproducible benchmark → spec A4 + bench harness A10.