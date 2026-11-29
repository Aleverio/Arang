# Security & Extension Isolation — Arang Phase 0

| Metadata | Value |
|---|---|
| Document | `docs/architecture/security-extension-isolation.md` |
| Task | `a3-extension-isolation` |
| Status | Draft audit (Phase 0) |
| Date | 2026-11-29 |
| Scope | Plugin threat model, capability scheme, lifecycle, isolation boundary comparison |

## 1. Summary

Arang currently runs all editor behavior in a single Lua runtime executed directly by the Rust `Host`. Plugins/config are loaded from system files without a sandbox, and the `arang.fs` API allows unrestricted path access across the whole system. This means community-targeted extensions (which are not necessarily trusted) have full power over files, processes (via chdir/cwd/loadfile), and other editor state. This document records threats based on the current implementation, formulates a capability scheme with default deny, defines the load→activate→suspend→unload lifecycle, compares 3 isolation boundary options, and distinguishes error containment from security containment.

## 2. Scope and assumptions

- Source of truth: the code in this worktree (`crates/arang-lua/src/`, `runtime/arang/mode.lua`), not assumptions about what Phase 1+ may plan.
- Plugin = a `.lua` file loaded by the host from plugin directories (config/plugins, project `.arang`, runtime, and the `plugin_dir` option).
- "Ordinary plugin" = a third-party extension run by the user without a code audit.
- No code changes to the repo in this task; this is an audit/spec document only.
- Report language: plain English.

## 3. Threat model (based on the current implementation)

### 3.1 Exposed surfaces

| Threat | Code location | Description |
|---|---|---|
| Plugins loaded automatically from system directories | `crates/arang-lua/src/host.rs:161-177` | `plugin_dir` is scanned and every `.lua` file is run via `load_file` without signature/verification. |
| `package.path` covers many directories | `crates/arang-lua/src/host.rs:99-119` | Config dir, `config/plugins`, `.arang` in cwd, and runtime dir. A plugin can `require` modules from these directories without restriction. |
| Arbitrary Lua execution via CLI/runtime | `runtime/arang/mode.lua:781-800` | Commands `:lua <chunk>` and `:source <file>` run `load`/`loadfile` + `pcall`. Anyone who can type a command can run arbitrary code in the editor process. |
| Filesystem API with no path boundary | `crates/arang-lua/src/api.rs:701-855` | `arang.fs.read/write/exists/is_dir/list/walk/cwd/chdir/mkdir/abs` call `std::fs`/`std::env` directly, with no path sandbox, allowlist, or working-root check. |
| Global command registration without capability | `crates/arang-lua/src/api.rs:977-1044` | `arang.cmd.register` adds a Lua function to the global command table; any plugin can register a command under any name and then run it. |
| Single global hook/event bus | `crates/arang-lua/src/prelude.rs:40-51`, `crates/arang-lua/src/host.rs:411-418` | One global hooks table; `buffer:change` and other events are emitted to all subscribers with no per-plugin scope. |
| Single Lua state, not `Send` | `crates/arang-lua/src/shared.rs:12-21`, `crates/arang-lua/src/host.rs:57-64` | One `Lua` instance wrapped in `Rc<RefCell<...>>`; no isolation between plugins in the process. |

### 3.2 Impact if a plugin is compromised

Because there is no boundary between plugins, the host, and the editor:

1. **Files**: read/write any path (`arang.fs.read`, `arang.fs.write`), including system configuration, SSH keys, and other editors' files.
2. **Process/working directory**: `arang.fs.chdir` + `arang.fs.cwd` change the process cwd for the whole editor, affecting relative path resolution for every component.
3. **Editor**: overwrite built-in commands, capture all buffer/key events, add overlays, modify keymaps, inject arbitrary buffer content.
4. **Host process**: arbitrary Lua chunk execution via `:lua`/`:source` means executing code with the same power as the host process itself (no process sandbox).
5. **Cross-plugin data harm**: because state is shared, one plugin can interfere with another plugin's state, commands, or overlays.

## 4. Capability scheme

Each capability has an ID, a description, and a default for ordinary plugins (default deny). Capabilities are listed per plugin through the manifest (see A9) and selected at activation.

| Capability | Ordinary plugin default | Description |
|---|---|---|
| `fs.read:<prefix>` | Deny | Read files only under the allowed prefix. |
| `fs.write:<prefix>` | Deny | Write files only under the allowed prefix. |
| `fs.list:<prefix>` | Deny | List directories only under the allowed prefix. |
| `fs.cwd` | Deny | Read/change the process working directory. |
| `buffer.edit` | Allow (limited to plugin-owned buffers) | Edit buffers; buffers owned by other editors require their own capability. |
| `command.register` | Allow (prefixed namespace) | Register a command with id `plugin.nama`; must not override built-in commands without explicit permission. |
| `ui.overlay` | Allow | Add UI overlays; bounded by duration/screen zone. |
| `shell.exec` | Deny | Run external processes (no API yet, but planned). |
| `event.emit:*` | Allow (own events) | Emit events with the plugin prefix; system events require permission. |
| `event.subscribe:*` | Allow (own events) | Subscribe to events; system events require permission. |
| `runtime.load` | Deny | Load additional Lua runtime/modules. |
| `config.write` | Deny | Write editor configuration. |

**Default deny rule**: any capability not explicitly allowed in the plugin manifest is rejected at activation. Plugins requesting risky capabilities must show a warning at install/activation time.

## 5. Plugin lifecycle

Every plugin goes through the following stages. State allocated at each stage must be cleaned up when leaving that stage on unload/suspend.

```
load → activate → suspend → (resume) → unload
```

| Stage | What happens | What must be cleaned up on exit |
|---|---|---|
| **load** | Read the `.lua` file, validate the manifest, sandbox/compile. No editor side effects. | — |
| **activate** | Register hooks, commands, overlays, keymaps, timers; load an initial buffer if needed. | On suspend/unload: remove all registered hooks (IDs), commands (IDs/names), overlays (IDs), keymaps, and cancel timers. |
| **suspend** | Temporarily disable without discarding code. | — |
| **resume** | Restore hooks/commands/overlays that were previously removed. | — |
| **unload** | Discard all plugin-related state from `__arang` (commands, hooks, overlays, prompts, ui hooks). | Everything: hooks, commands, overlays, keymaps, timers, prompts, plugin-owned buffers. No orphan references to discarded functions/plugins. |

Example cleanup that must be implemented when unloading plugin `X`:

- `__arang.remove_hook(id)` for every registered hook.
- `__arang.commands[X.<cmd>] = nil` / `arang.cmd.remove`.
- `__arang.remove_overlay(id)`.
- Remove keymap entries owned by the plugin.
- Cancel timers/intervals owned by the plugin.
- Remove pending prompts owned by the plugin.
- If the plugin holds references to other buffers, release those references.

## 6. Isolation boundary options compared

| Option | How it works | Advantages | Disadvantages | Phase 1 recommendation |
|---|---|---|---|---|
| **A. Per-module Lua sandbox** | One Lua process, each plugin runs with `setfenv`/a separate table environment, capabilities checked at the Rust API layer before an action executes. | Easy to implement, low overhead, one event loop, compatible with the current Lua runtime. | Does not protect against Lua that escapes the environment (`_G`, `debug`), does not prevent excessive CPU/memory use, one panic/error can take down the whole process. | **Recommended for Phase 1** as a first step: capability checks in the API + a separate environment per plugin. |
| **B. Process isolation** | Each plugin runs in a separate process, communicating with the host via socket/stdio/JSON-RPC. | Real process isolation (the OS creates the boundary), a plugin crash does not kill the editor, resources can be limited by the OS. | Startup/memory overhead, slower communication, high IPC complexity, single-process Rust `mlua` is hard to split without significant rewriting. | Research for Phase 2+, not Phase 1. |
| **C. WASM** | Plugins are compiled to WASM and run in a WASM runtime with limited host capabilities. | Strong memory sandbox, portable, plugin language is unrestricted (not only Lua). | Requires a new WASM runtime in Rust, the host API must be redesigned, the current Lua ecosystem is not directly compatible. | Long-term research; not for Phase 1. |

**Recommendation**: start with **A (per-module Lua sandbox + capability checks in the Rust API)** for Phase 1 because it has the lowest migration cost and directly covers the main threats (unrestricted fs access, unbounded commands). Options B and C are recorded as research, not implemented now.

## 7. Error containment is not security containment

The current implementation already has error containment mechanisms, which are often mistaken for security isolation:

- **Recursion limit 16** on `__arang.emit` (`crates/arang-lua/src/prelude.rs:65-79`): prevents infinite event loops, but only bounds emit depth; it does not stop a plugin from stealing files.
- **`xpcall` + traceback** on `__arang.safe` (`crates/arang-lua/src/prelude.rs:32-38`): catches Lua errors so the editor does not crash, but the caught error stays inside the same process.
- **Hook error dedup** (`crates/arang-lua/src/host.rs:431-447`): `report_hook_error` logs each hook only once to avoid flooding the log; it does not restrict plugin access.

Conclusion: the mechanisms above keep the editor running when a plugin errors, **but they do not prevent a plugin from doing harm**. Security isolation requires a capability boundary (sections 4 and 6), not just error handling.

## 8. Testing implications

The following must be verified before capability enforcement is applied:

1. A plugin cannot read files outside the allowed prefix (`arang.fs.read` with `../` path traversal).
2. A plugin cannot write outside the allowed prefix.
3. A plugin cannot override built-in editor commands without explicit permission.
4. Plugin unload cleans up all registered hooks/commands/overlays/timers (no orphans).
5. The event recursion limit is still active after the capability layer is added.
6. One erroring plugin does not stop other plugins' events (xpcall still works).

These tests use Lua scenarios inside a single process; no new dependencies are needed.

## 9. Risks and open items

- No capability enforcement is implemented in code yet; this document is only a spec and threat model.
- There is no official plugin manifest format (depends on A9).
- No signature/verification of plugin files at load time.
- `package.path` still covers broad directories; restricting `require` per plugin requires changing `package.path` per Lua environment.
- Process/WASM boundaries are not technically specified in detail yet.

## 10. Recommendations for the orchestrator

1. Accept the capability scheme (section 4) as the contract for the Phase 1 plugin API.
2. Choose option A (per-module Lua sandbox + capability checks in the Rust API) for Phase 1; record B and C as research.
3. Apply default deny for `fs.read`/`fs.write`/`fs.cwd`/`shell.exec` before community plugins are enabled by default.
4. Ensure the unload lifecycle cleans up all plugin state (section 5) so no orphan references remain.
5. Do not treat recursion limit/xpcall as security isolation (section 7).

## 11. Files touched (new document)

- `docs/architecture/security-extension-isolation.md` (new) — deliverable a3.

No source code was changed in this task.
