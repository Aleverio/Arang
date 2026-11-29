# Job & Workspace Contract — Arang Phase 0 (A7)

**Task:** `a7-job-workspace-contract`\
**Deliverable:** `docs/architecture/job-workspace-contract.md`\
**Phase:** Phase 0 — Architecture Audit + Feasibility Validation (document/spec, not a refactor or full implementation).\
**Status:** draft for orchestrator review. Everything newly changed is a **contract**; no changes to existing editor behavior, no new dependencies, no 21 crates at once.\
**Language:** plain English; code identifiers (structs, functions, constants) are written in English.

---

## 0. Summary

Currently Arang runs entirely on a single thread: the TUI event loop (`poll(100ms)`), one mlua `Lua` instance, and `Rc<RefCell<...>>` for `Editor`/`Keymaps`. There is no threading, no channel, no cancel token, and no task separation across threads. The workspace is also simple: one `cwd` captured once at startup, one `config_dir`, one plugin directory, with no multi-root, no project root detection, and no file discovery service.

This document defines two contracts:

1. **Job Contract** — background job/cancellation: spawn, status, cancel token, scheduling, result delivery, resource limit.
2. **Workspace Contract** — project root, multi-root, file discovery, state; replacing the single `cwd: PathBuf`.

Both are designed as *contract first*: types and behavior are defined here, executor/PAL implementation comes in Phase 1 (incrementally). Migration phase A stays single-threaded; threads/channels are introduced only when genuinely needed (see Chapter 4).

Directly related to:
- **A1** (layer boundaries: `arang-core` free of `ratatui`/`crossterm`/`mlua`),
- **A2** (feasibility of `no_std`/PAL traits),
- **A3** (threat model & external capability),
- **A5** (transactions/history: every mutation must go through a transaction, not a free-running job mutating `Editor`),
- **A6** (typed event & command discovery),
- **A9** (manifest module; `arang-job` and `arang-workspace` can be modules registered through the manifest).

---

## 1. Current state (problem) — with file:line evidence

### 1.1 Synchronous event loop `poll(100ms)` (`crates/arang-tui/src/app.rs:40-83`)

`run()` → `event_loop(&mut terminal, &mut host)` at `:40-83`. Each iteration:

1. Check `host.should_quit()` (`:48-50`).
2. If `dirty || revision != last_revision`, run `terminal.draw(|frame| host_ref.prepare_view(area.width, area.height))` at `:55-59` and read `host.revision()` at `:52`, `:60`.
3. `event::poll(Duration::from_millis(100))` at `:64`, then `event::read()` at `:65`; `host.handle_key(&name)` at `:72`, `host.handle_paste(&text)` at `:75`; `Event::Resize` at `:76` is ignored.

Implications:

- **No background work.** All Lua execution (runtime, plugins, commands, hooks) runs on the UI thread within `host.handle_key`/`handle_paste`/`host.eval`. Long-running Lua (e.g. `arang.fs.walk` over many files, large formatting, a project scanner) freezes input and rendering at once.
- **`poll(100ms)` only backs input; it is not a background "tick".** There is no timer, no ticker, and no way to run a task alongside the UI without freezing the loop.
- **Rendering tied to `revision`.** Redraw is triggered by `dirty || revision != last_revision` (`:53`), and `revision` is a `u64` from `Editor.revision()` (`crates/arang-core/src/editor.rs:87`, called at `crates/arang-lua/src/host.rs:257`). Text content also has `content_revision()` (`editor.rs:91-96`). Can rendering be triggered from outside the UI thread? No — `Host` is owned solely by `run`, there is no `Send`, and no incoming channel.
- **String emit is reentrant and synchronous.** `host.emit` (`host.rs:288-301`) calls `__arang.emit_args` → `__arang.emit` (`prelude.rs:65-79`) with a recursion limit of 16 (`prelude.rs:66`) and `__arang.safe` via `xpcall` (`prelude.rs:32-38`). Hook errors are handled once per name (`report_hook_error`, `host.rs:442-447`, `hook_errors: RefCell<HashSet<String>>` at `:63`). This is **error containment** (A3), not security containment: Lua recursion is bounded, but a Rust `RefCell::borrow_mut` escaping a cut call will still panic.

### 1.2 `Rc<RefCell<...>>` + one `Lua`, not `Send`

- `crates/arang-lua/src/shared.rs:12-21` — `Shared { editor: Rc<RefCell<Editor>>, keymaps: Rc<RefCell<Keymaps>>, size: Cell<(u16,u16)>, log_path: RefCell<Option<PathBuf>>, config_dir, config_file, runtime_dir }`. `Shared::new` returns `Rc<Self>` (`:23-39`), and all fields are wrapped in `Rc::new` (`:30`). `Rc`/`Cell`/`RefCell` are not `Send`/`Sync`.
- `crates/arang-lua/src/host.rs:57-64` — `Host { lua: Lua, shared: Rc<Shared>, runtime_dir, load_errors, config_files, hook_errors: RefCell<HashSet<String>> }`. `Lua::new()` at `:74`; `api::install(&lua, &shared)` at `:75`. `mlua = { version = "0.12", features = ["lua54", "vendored"] }` (root `Cargo.toml:15`) — without the `send` feature, `Lua` is `!Send`.
- `host.editor()` returns a clone of `Rc<RefCell<Editor>>` (`host.rs:249-251`). `host.revision()` (`:257`) and `host.prepare_view` (`:562`) are `&mut self` / `&self` relying on `borrow()`/`borrow_mut()` on `shared.editor` — not safe to call in parallel, and `Rc` cannot be sent across threads.
- **Zero concurrency anywhere in the tree.** `grep` across all `.rs` files in `crates/`: no `std::thread`, `thread::spawn`, `mpsc::`, `crossbeam`, `tokio`, `async fn`, `Arc<`, `Mutex`, `RwLock`, or `AtomicBool`. The host interface (`crates/arang-lua/src/api.rs`) is exclusively synchronous; no `arang.job`, no `arang.fs.watch`, no timer.
- `arang-core` itself still touches `std::fs` (`crates/arang-core/src/buffer.rs:3`, `:98`, `:384` for `fs::read`/`fs::write`), `std::env::current_dir` (`crates/arang-core/src/editor.rs:59-60`), and `std::time::Instant` (`crates/arang-core/src/buffer.rs:5`). This contradicts the RULES ("`arang-core` is free of direct filesystem access") — this note is for A1/A2, and the contracts below **do not add** any new `arang-core` dependency on `std::fs`.

### 1.3 Current workspace state

- A single `pub cwd: PathBuf` in `Editor` (`crates/arang-core/src/editor.rs:54`), populated once in `Editor::new()` from `std::env::current_dir()` (`editor.rs:59-60`), **never updated again**.
- `arang.cwd` returns `editor.cwd` (`crates/arang-lua/src/api.rs:257-258`). But `arang.fs.cwd` (`api.rs:813-819`) and `arang.fs.chdir` (`api.rs:822-829`) operate on `std::env::current_dir` / `set_current_dir` — the **process cwd**, not `editor.cwd`. The two cwds can diverge; a relative path in Lua may resolve against a process cwd different from the editor cwd.
- `arang.fs` (`fs_api`, `api.rs:701-855`) has no path restriction: `read` `:705`, `write` `:713`, `exists` `:721`, `is_dir` `:726`, `list` `:732`, `walk` `:752` (default `limit = 5000`, skipping `node_modules|target|__pycache__|.git|.hg`; hidden files skipped unless `hidden: true`), `cwd` `:813`, `chdir` `:822`, `mkdir` `:831`, `abs` `:840`. All run synchronously on the UI thread; there is no working-directory boundary.
- One `config_dir` (`Shared.config_dir: Option<PathBuf>`, `shared.rs:18`), `config_file` (`:19`), `runtime_dir` (`:20`). `setup_package_path` adds `config_dir`, `config_dir/plugins`, `cwd/.arang` (when `project_config`), and `runtime_dir` to `package.path` (`host.rs:99-119`). `load_configs` loads `config_dir/init.lua`, `cwd/.arang/init.lua`, all `*.lua` files in `plugin_dir` (sorted, `host.rs:161-177`), and the `-c` snippet (`host.rs:131-180`).
- Config directory resolution in the CLI (`crates/arang/src/lib.rs:121-143`): `--config` (parent of the file), or `XDG_CONFIG_HOME/arang`, or `~/.config/arang` (`config_home_dir`, `:332-339`).
- The runtime is extracted to a cache (`XDG_CACHE_HOME` or `~/.cache/arang/runtime/<hash>`) in `extract_runtime` (`:290-318`), `cache_home` (`:341-348`).
- **Absent:** multi-root, project root detection (`.git`/`.arang`), a structured file discovery service, persistent workspace state, or buffers bound to a specific root. `Editor` only knows `Vec<Buffer>` and one `cwd`.

---

## 2. Job Contract (job model)

This contract is defined in **this table/chapter** without an implementation. Code locations: core types in `arang-core` (or a new crate `arang-job` with the `arang-` prefix, see Chapter 7), threading logic in the PAL adapter, and Lua bindings in `arang-lua` (`arang.job.*`). `arang-core` does **not** depend on `mlua`, `ratatui`, or new `std::fs` usage (per RULES).

### 2.1 Core types (schema)

```rust
pub type JobId = u64; // monotonic per session; no reuse

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobStatus { Queued, Running, Succeeded, Failed, Cancelled, TimedOut }

pub struct JobSpec {
    pub kind: JobKind,                 // FileScan | Shell | Format | Lsp | Noop | Custom
    pub payload: JobPayload,           // raw data, may be processed outside the UI thread
    pub scheduling: Scheduling,        // parallel/serial, priority, dependencies
    pub limits: ResourceLimits,        // time, output, memory (best-effort in-process)
    pub deadline: Option<Deadline>,    // hard timeout
    pub on_result: Option<JobCallback>,// called on the UI thread when finished
}

pub struct JobResult {
    pub id: JobId,
    pub status: JobStatus,
    pub output: Vec<u8>,               // standard output (stdout/result file)
    pub error: Option<JobError>,       // contained error; not a panic that tears down
    pub started_at: u64,
    pub finished_at: u64,
    pub usage: ResourceUsage,
    pub seq: u64,                      // completion order for ordering
}

pub struct JobEvent {
    pub id: JobId,
    pub status: JobStatus,
    pub output_chunk: Option<Vec<u8>>, // streaming progress, optional
}
```

`JobPayload` and callbacks **must not** hold references to `Lua` or `Editor` (`mlua::Value`/`Function` are not `Send`). Data that must be read outside the thread is transferred as raw data (`Vec<u8>`, `Arc<str>`, `PathBuf`, `String`); results are applied to the editor only on the UI thread via a transaction (A5).

### 2.2 Spawn

```rust
trait JobSpawner {
    fn spawn(&self, spec: JobSpec, token: CancellationToken) -> Result<JobId, JobError>;
    fn status(&self, id: JobId) -> Option<JobStatus>;
    fn cancel(&self, id: JobId) -> bool; // idempotent
}
```

- `spawn` returns a `JobId` immediately; execution may not have started yet.
- `spawn_blocking` for heavy synchronous tasks (reading large files, scanners); `spawn` for tasks that can be split/checkpointed.
- Each job may declare dependencies `depends_on: Vec<JobId>`; scheduling waits for dependencies to complete before starting.

### 2.3 Status

- `status()` returns the latest snapshot: `Queued`, `Running`, `Succeeded`, `Failed`, `Cancelled`, `TimedOut`.
- `JobResult` is stored after completion (result or error); accessible via `result(id)`.
- `JobEvent` is sent to the UI event queue when the status changes (`job:started`, `job:completed`, `job:failed`, `job:cancelled`, `job:timed_out`).

### 2.4 Cancellation token

```rust
pub struct CancellationToken { ... } // cheap to clone
pub struct CancellationTokenSource { ... }

impl CancellationToken {
    pub fn is_cancelled(&self) -> bool;
    pub fn check(&self) -> Result<(), JobCancelled>; // error when cancelled
}
```

- **Cancellation is cooperative.** A job calls `token.check()` at checkpoint points (every N files, every iteration, before a heavy I/O block). If cancelled, the job returns `Err(JobCancelled)` and its status is `Cancelled`, not `Succeeded`.
- There is no "forced kill" in-process. For blocking tasks (child-process I/O), cancellation stops the child process; for a pure Rust function that never returns, the limit is a timeout (hard deadline) — a forced kill would require process/WASM isolation (A3), not in this phase.
- `cancel(id)` is idempotent; cancelling an already-finished job is a no-op; cancelling a parent must cancel its children (job tree) — defined here, implemented later.

### 2.5 Scheduling

- A `Queued` queue with priorities and dependencies.
- Limit the number of parallel workers (`max_concurrent`); a serial queue for tasks that interfere with each other (e.g. two formatters for the same file).
- The executor runs on a thread separate from the UI thread; the UI thread **does not wait** for jobs — results arrive via a channel into the `JobEvent` queue, which is drained in the main loop on every iteration (non-blocking).

### 2.6 Result delivery

- Results are delivered **once** (exactly-once terminal event) to the UI thread, after the job finishes or is cancelled.
- Ordering: a monotonic `seq` is assigned when the job completes; consumers may choose completion order or delivery order. A result must not arrive before `spawn` returns the `JobId`.
- No reentrancy: workers **never** call `Lua` or mutate `Editor` directly. Results are applied on the UI thread as a transaction (A5).
- Streaming: `output_chunk` for progress (scanning, downloads), separate from the final `JobResult`.

### 2.7 Resource limit

```rust
pub struct ResourceLimits {
    pub wall_ms: u64,           // hard timeout
    pub output_bytes: usize,    // output limit; exceeding it -> truncated/stopped
    pub max_concurrent: usize,  // per job kind or global
    pub memory_bytes: Option<usize>, // best-effort in-process; hard limit requires process isolation (A3)
    pub cpu_ms: Option<u64>,    // cooperative; not enforced in-process
}
```

- In-process limits are cooperative + best-effort. Hard limits (memory/CPU) need a separate process — cross-reference A3 (per-module Lua sandbox / process isolation / WASM). Recommendation: start with `wall_ms` and `output_bytes` only.

### 2.8 Lua API shape (proposed, not yet implemented)

Additive; does not change `arang.on/off/emit`, `arang.cwd`, `arang.fs`, or existing keymaps:

```lua
local id = arang.job.spawn({ kind = "file_scan", path = ".", limit = 5000 })
local status = arang.job.status(id) -- "queued"|"running"|"succeeded"|"failed"|"cancelled"|"timed_out"
local ok = arang.job.cancel(id)
-- results through events "job:completed" / "job:failed" with payload { id, status, ... }
```

### 2.9 Relationship to A3, A5, A6, A9

- **A3 (capability):** `shell.exec` is installed as a job of kind `Shell` with capability `shell.exec` (default deny for ordinary plugins). A job is the execution boundary: capabilities are checked at `spawn`, not inside the worker.
- **A5 (transactions):** workers must not mutate `Editor`; all results that change text are applied as one transaction on the UI thread.
- **A6 (typed event):** `job:*` are classified events with `JobEvent`; the global Lua subscription ID (`prelude.rs:53-83`) applies to `job:*` with unload scope (cleaned up when a plugin is unloaded).
- **A9 (manifest):** `arang-job` / `arang-workspace` may be declared as modules in the manifest with declared capabilities (`fs.read`, `shell.exec`); interoperability: a spec may have alternative implementations.

---

## 3. Workspace Contract

The workspace replaces the single `pub cwd: PathBuf` (`editor.rs:54`) with an explicit folder/project model.

### 3.1 Core types (schema)

```rust
pub struct WorkspaceRoot {
    pub id: WorkspaceRootId,
    pub path: PathBuf,       // absolute, canonical
    pub kind: RootKind,      // Project | Folder | Workspace
    pub detected: bool,      // automatic detection (e.g. .git) or explicit from CLI
}

pub struct Workspace {
    pub roots: Vec<WorkspaceRoot>,       // multi-root; Phase 1: len == 1 (cwd)
    pub active: Option<WorkspaceRootId>, // currently active root
    pub state: WorkspaceState,           // session, recent files, screen, etc.
}
```

- `roots` are ordered; root 0 is the default. `active` can change (switching folder/project).
- `WorkspaceRoot.path` is always absolute; no `std::env::set_current_dir` for resolving relative paths (the process cwd is ignored for separation of responsibility). `arang.fs.chdir` is marked deprecated/replaced by the root API (`arang.workspace.resolve(root, "file")`).

### 3.2 Project root

- Automatic detection walks upward from `cwd` looking for markers (`.git`, `.arang`, `arang.toml`/manifest A9). Opt-in; not forced. If none is found, the root is the opened folder.

### 3.3 Multi-root

- Open several folders in one session; each root has its own config and state (`.arang` inside the root vs the global config directory). Buffers can be bound to a `root_id`; `Editor` knows `Vec<Buffer>` with their associated roots (requires a `Buffer` change — see Chapter 4).

### 3.4 File discovery

- **Service separate from the editor:** `FileDiscovery` runs as a job of kind `FileScan` (Chapter 2). Results stream via `JobEvent`; cancel when the picker is closed.
- Rules: `.gitignore` (when available), `.arangignore`, hidden files, symlinks, built-in excludes (`node_modules`, `target`, `.git`, `.hg`, `__pycache__`), `limit`, and `hidden`. Replace synchronous `arang.fs.walk` for large scans; keep `fs.list`/`fs.read` for small operations.
- Results are cached with invalidation when a file changes (`buffer:change` event from A6).

### 3.5 State & configuration

- **Configuration layers:** global (user config directory) → workspace (root `.arang`) → project. The merge order is defined here; implementation comes later.
- The runtime directory is separate from configuration (currently `runtime_dir` vs `config_dir`, `host.rs:60`, `:18-20`) — unchanged.
- Workspace state (session, last screen, recent files) is stored in the root or global state directory; not required in Phase 1.

### 3.6 Lua API shape (proposed)

```lua
local ws = arang.workspace
local roots = ws.roots() -- [{id, path, kind}]
local abs = ws.resolve(id, "src/main.lua")
-- event: "workspace:root_added" / "workspace:root_removed" / "workspace:active_changed"
```

---

## 4. Incremental migration path

| Phase | What happens | Thread/Channel? | Behavior change? |
|------|-------------------|-----------------|---------------------|
| **A (now → early Phase 1)** | Types `JobId`, `JobStatus`, `JobSpec`, `JobResult`, `CancellationToken`, `Workspace`, `WorkspaceRoot` are defined in `arang-core` (or `arang-job`). `spawn` on the UI thread runs the task inline and immediately produces a `JobResult` (`Succeeded`/`Failed`); `cancel` is a no-op for inline tasks (documented). `Workspace` attaches one root == the old `cwd`. `arang.job.*` / `arang.workspace.*` are callable from Lua but execution stays synchronous. | No. Still one `Host`, one `Lua`, `Rc<RefCell>`. | None. |
| **B** | Real executor: workers on separate threads, a `std::sync::mpsc` result channel, immutable `Arc`-shared input, a real `JobSpawner`. `Shared` is split: parts workers need become `Arc<Mutex<...>>` or are sent as messages to the UI thread; `Lua` stays on the UI thread (mlua without `send`, never shared across threads). File discovery, search, format, and shell become real jobs with `CancellationToken`. | Yes: worker threads + result channel. | None for editor/Lua; background tasks only. |
| **C (later)** | Process/WASM isolation for hard resource limits (A3), the `mlua` `send` feature or one `Lua` per worker with message mapping (never one `Lua` shared across threads), file watcher. | More. | Requires re-testing A3/A5. |

**Always single-threaded (in every phase):** Lua execution, event dispatch, rendering, and `Editor` mutations (always via a transaction on the UI thread).\
**What genuinely needs threads/channels:** heavy I/O, file scanning, formatting, LSP/Tree-sitter, shell — tasks that must not freeze the UI.

---

## 5. Required tests (no new dependencies)

All tests are deterministic, use no `sleep`, and use a fake clock (`Clock`) plus a fake executor caller. Proposed location: `crates/arang-job/tests/` (or `crates/arang-core/tests/job_contract.rs` if there is no new crate yet).

### 5.1 Cancellation

- Cancel before start → status `Cancelled`, no result, `spawn` still returns a `JobId`.
- Cancel while running (checkpoint reachable) → worker stops, status `Cancelled`, no `Succeeded` afterwards.
- Cancel after completion → no-op, status stays `Succeeded`/`Failed`.
- Idempotent: calling `cancel(id)` twice is the same as once.
- Cancel parent → children are cancelled too (job tree).
- Fake clock with no real time: no sleep, no flakiness.

### 5.2 Result ordering

- Results are delivered exactly once (exactly-once terminal event).
- No result arrives before `spawn` returns the `JobId`.
- `seq` is monotonic; completion order is defined (configurable: delivery order or completion order).
- Many workers are queued with fake workers; results arrive on the UI thread in the promised order; no reentrancy into `Lua` from workers.
- `job:*` events are ordered relative to `buffer:change` (A6) — no interleaving that corrupts revisions.

### 5.3 Failure recovery

- Worker returns `Err` → status `Failed`, host stays alive, `Editor` unchanged, error contained (`JobError`, not an unwinding panic).
- Fake worker panics → status `Failed`, executor keeps running, the next worker is still queued.
- A hook error does not poison subsequent workers (dedup like `hook_errors`, `host.rs:442-447`).
- Failure in an `arang.fs` job (unreadable file) → `Failed`, not a crash.
- Recovery after `cancel` + `timeout`: queue is clean, no worker left waiting forever.

Proposed additions (see A10): property-based undo/redo, fuzz `arang.job.spawn` with random payloads, golden render snapshots for `job:*` events, and runtime compatibility tests. No new dependencies for Phase 0; `criterion` is a proposal only (A4).

---

## 6. Technical decisions & trade-offs

| Decision | Reason / trade-off |
|---------|-------------------|
| Contract first, implementation later | Phase 0 is an audit/spec; no risk of breaking the working editor. Trade-off: no code yet, only promises. |
| `arang-core` free of `mlua`/`ratatui`/new `std::fs` | Per RULES; the kernel can be tested without a terminal/Lua. Trade-off: `arang-core` already touches `std::fs` (`buffer.rs:3`, `:98`, `:384`, `editor.rs:60`) — deferred to A1/A2, not worsened here. |
| One `Lua` stays on the UI thread; never shared across threads | `mlua` without the `send` feature (`Cargo.toml:15`); `Rc<RefCell>` is not `Send`. Trade-off: workers cannot hold Lua values; all data is marshalled as raw data. |
| Cooperative cancellation, no forced kill | Avoid corrupted state mid-execution. Trade-off: a non-terminating Rust function can only be stopped via timeout; a hard kill needs process isolation (A3). |
| Absolute `Workspace.root`, no `set_current_dir` | The process cwd is fragile global state (currently `arang.fs.chdir` mutates it, `api.rs:822`). Trade-off: legacy `arang.fs.cwd`/`chdir` behavior remains for compatibility, but is discouraged for workspace separation. |
| New crate only with real benefit | Start in `arang-core` (job/workspace modules); split into `arang-job`/`arang-workspace` if the executor grows. No 21 crates at once (RULES). |

---

## 7. Non-goals (Phase 0)

- No real executor, threads, or channels are implemented.
- No changes to existing `Editor`, `Host`, event loop, or `arang.fs` behavior.
- No in-process hard resource limits (memory/CPU); only `wall_ms` and `output_bytes` as proposals.
- No external sandbox, process isolation, or WASM (A3).
- No file watcher or active multi-root (can be enabled later without changing the contract).
- No package manager; `arang-job`/`arang-workspace` are options, not requirements (PRD §8.4).

---

## Appendix A — file:line evidence (verified against the worktree)

| Aspect | File:line | Content |
|-------|--------------|-----|
| Event loop | `crates/arang-tui/src/app.rs:40-83` | `event_loop`, `poll(100ms)` `:64`, redraw `:53`, `handle_key` `:72` |
| Render via `prepare_view` | `crates/arang-tui/src/app.rs:55-59` | `terminal.draw` calls `host_ref.prepare_view` |
| `Shared` | `crates/arang-lua/src/shared.rs:12-21` | `Rc<RefCell<Editor>>`, `Rc<RefCell<Keymaps>>`, `Cell`, `RefCell`, `Rc<Self>` |
| `Host` | `crates/arang-lua/src/host.rs:57-64` | `lua: Lua`, `shared: Rc<Shared>`, `hook_errors: RefCell<...>` |
| `Lua::new` | `crates/arang-lua/src/host.rs:74` | one Lua state, mlua without the `send` feature |
| `host.editor()` | `crates/arang-lua/src/host.rs:249-251` | clone of `Rc<RefCell<Editor>>` |
| `host.revision()` | `crates/arang-lua/src/host.rs:257` | `shared.editor.borrow().revision()` |
| `host.emit` | `crates/arang-lua/src/host.rs:288-301` | string emit into `__arang.emit_args` |
| `after_call` + `buffer:change` | `crates/arang-lua/src/host.rs:411-419` | emit after Lua returns |
| `report_hook_error` | `crates/arang-lua/src/host.rs:442-447` | error throttling per hook name |
| `setup_package_path` | `crates/arang-lua/src/host.rs:99-119` | `config_dir`, `plugins`, `.arang`, `runtime_dir` into `package.path` |
| `load_configs` | `crates/arang-lua/src/host.rs:131-180` | config, project config, plugin scan, `-c` |
| Plugin scan | `crates/arang-lua/src/host.rs:161-177` | `fs.read_dir`, filter `*.lua`, sorted |
| `arang.on/off/emit` | `crates/arang-lua/src/api.rs:27-48` | Lua string events |
| `arang.fs` | `crates/arang-lua/src/api.rs:701-855` | read/write/walk/cwd/chdir/mkdir/abs, no path boundary |
| `arang.cwd` | `crates/arang-lua/src/api.rs:257-258` | `editor.cwd` |
| `arang.fs.chdir` | `crates/arang-lua/src/api.rs:822-829` | `std::env::set_current_dir` (process cwd) |
| `Editor.cwd` | `crates/arang-core/src/editor.rs:54`, `:59-60` | one `cwd`, populated once from `std::env::current_dir` |
| `revision` / `content_revision` | `crates/arang-core/src/editor.rs:87`, `:91-96` | editor and content revisions |
| `__arang.emit` / `safe` / `next` | `crates/arang-lua/src/prelude.rs:65-79`, `:32-38`, `:13,17` | recursion limit 16, `xpcall`, monotonic IDs |
| `Action` / `Outcome` | `crates/arang-core/src/keymap.rs:9-42` | kernel commands, no capability |
| No concurrency | `grep` across all `crates/**/*.rs` | no `thread`, `mpsc`, `tokio`, `Arc`, `Mutex`, `async` |

---

## Appendix B — crate & layer recommendations (for integration)

Per RULES and PRD §11:

- Job/workspace types: `arang-core` (modules) or new crates `arang-job` / `arang-workspace` with the `arang-` prefix; not 21 crates at once.
- `arang-core` stays free of `ratatui`, `crossterm`, `mlua`, and new direct filesystem access. FS/clock/terminal abstractions live in the PAL adapter (A2), not the kernel.
- Lua remains the primary runtime for behavior; the kernel does not depend on Lua. Bindings `arang.job.*` / `arang.workspace.*` live in `arang-lua`.
- Every new public API returns the existing `arang_core::Result`/`Error`, or a clearly defined new error type in its own crate.
- All new Lua bindings are **additive**; they do not change existing `arang.on/off/emit`, `arang.cwd`, `arang.fs`, keymaps, or `__arang`. This is recorded in the A7 report for orchestrator integration.
