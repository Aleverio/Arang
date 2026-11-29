# Event & Command Contract — Arang

**Task:** A6 — `a6-event-command-contract`\
**Deliverable:** `docs/architecture/event-command-contract.md`\
**Status:** Phase 0 specification, **not an implementation**. Do not implement code based on this document.\
**Language:** code, technical identifiers, and narrative are written in English.

---

## 0. Background

A6 is part of Phase 0 — Architecture Audit (see PRD v0.2 §16 and RULES). This audit traces the current implementation (`arang-core`, `arang-lua`, `arang-tui`, `arang`) and sketches the boundary between the **event system** (PRD §6.5) and the **command system** (PRD §6.6), which are currently still dominated by the Lua side.

Important relationships to keep in mind while reading this document:

- `arang-core` is free of `ratatui`, `crossterm`, `mlua`, and direct filesystem access (RULES §16 contract; reviewed in a1).
- Lua is the runtime for behavior, not a mandatory dependency of the portable core (PRD §7).
- Every new public API returns the existing `arang_core::Result`/`Error`, or a clearly defined new error type in its own crate (RULES §16).
- Integration with A3 (capability/security, `docs/architecture/security-extension-isolation.md`) and A9 (module manifest, `docs/specifications/module-manifest-v0.md`) is explained in section 5, but both are outside the implementation scope of this task.

---

## 1. Current state (audit with file:line evidence)

### 1.1 Events are still Lua strings

`arang.on(event, fn) -> id`, `arang.off(id)`, `arang.emit(event, ...)` are registered at:

- `crates/arang-lua/src/api.rs:27-48` — `arang.on` calls `__arang.add_hook(event, fn)` (Lua `add_hook`), `arang.off(id)` calls `__arang.remove_hook(id)`, `arang.emit(event, ...)` calls `__arang.emit_args` → `__arang.emit`. `event` is always a `String`; the payload is a `Variadic<mlua::Value>` manually packed into an integer-indexed table (`api.rs` function `emit`, around lines 87-102).
- `crates/arang-lua/src/prelude.rs` — pure Lua implementation:
  - `__arang.next_id` global counter (line 12), `__arang.next()` (lines 16-19) produces IDs from one shared counter for hooks, commands (`__fn_N`, lines 40-44), and overlays (`__arang.add_overlay`, lines 85-90).
  - `__arang.add_hook(event, fn) -> id` (lines 53-58), `__arang.remove_hook(id)` (lines 59-63). There is no `off` by event name; only `off(id)`. IDs are not bound to the caller/module that registered them.
  - `__arang.emit(event, ...)` (lines 65-80): snapshots the handler list before invoking it, `emit_depth > 16` → recursion rejected (`prelude.rs:65-79`), each handler is invoked through `__arang.safe` → `xpcall` + `__arang.report` (`prelude.rs:24-38`) = **error containment**, not security containment (as noted in A3, section "mandatory content", last point).
- The Rust host emits via strings (`crates/arang-lua/src/host.rs:288-299`), for example the `buffer:change` event at `host.rs:415` (called from `after_call` at `host.rs:409-419`) after comparing `content_revision` before and after the call; the payload is only `{ id_buffer }`.
- Other events currently in use: `startup` (`host.rs:93`), `buffer:open` (`host.rs:193` and `api.rs:303`), `command` (`host.rs:334`), `key` (`host.rs:365`), `paste` (`host.rs:382`), `buffer:save` (`api.rs:331-338`), `buffer:close` (`api.rs:351-353`), `quit` (`crates/arang-tui/src/app.rs:36`), `mode:change` (`runtime/arang/mode.lua:129`, called from the Lua runtime, not the core).
- UI hooks are a separate channel from events: `gutter`, `highlight`, `statusline`, `cmdline` (`host.rs:422-432` and uses at `host.rs:601`, `658-665`, `693`, `733`, `772`). Prompt events are a third channel (`__arang.prompt_event`, `prelude.rs:97-110`; Rust processing at `host.rs:388-408`).
- Overlays are also separate (`__arang.add_overlay`/`remove_overlay`, `prelude.rs:85-91`).
- `docs/API.md:19-21` and the built-in event list in the `arang` section of `docs/API.md` are listed; some events listed in the documentation have no implementation and vice versa (to be synchronized when this contract is realized).

**Shortcomings evident from the code (not opinions):**

1. Raw string event names → typos (`arang.on("buffer:chanhe", ...)`) silently do nothing; there is no name-schema validation.
2. Payloads are untyped → every handler unpacks `...` manually; there is no machine-readable documentation of the payload shape per event.
3. Plugins can forge core events: `arang.emit("buffer:change", ...)` from Lua works just like an event originating from the host.
4. There is no `once`, no filter, no priority, and no automatic unsubscribe when a module is reloaded/removed; `next_id` is a single global counter for all kinds of registration.
5. Handler errors are caught (`xpcall` + `__arang.report`) but do not stop other handlers from running; the snapshot keeps nested emits consistent.

### 1.2 The command registry is still in Lua; the core only knows `Action{name, args}`

- The command registry lives in the Lua table `__arang.commands` (`crates/arang-lua/src/prelude.rs:7`); `arang.cmd.register(name, function)` at `crates/arang-lua/src/api.rs:977-985`; `arang.cmd.run(name, args)` → `__arang.dispatch` (`api.rs:991-1003`); `arang.cmd.exists` (`api.rs:1004-1012`); `arang.cmd.remove` (`api.rs:1013-1021`); `arang.cmd.list` (`api.rs:1023-1042`). All names are `String`; arguments are passed as an array of `mlua::Value`; there is no argument schema, no validation, no discovery metadata, no capability, and no module owner.
- `__arang.add_command(fn)` generates the synthetic name `"__fn_" .. next()` (`prelude.rs:40-44`; used by `arang.key.bind` when the binding target is a Lua function, `api.rs:113-118`). These synthetic names are undocumented and cannot be discovered (`cmd.list` only picks up `Value::Function`, so they appear in the list).
- `Host::dispatch` (`host.rs:303-337`) calls the Lua `dispatch`; unknown command → message `"unknown command: {name}"`; handler error → log + message to the editor; it always produces a `command` event after dispatch (`host.rs:334`).
- The kernel (`arang-core`) only knows:

```rust
pub struct Action {
    pub name: String,
    pub args: Vec<String>,
}
```

(`crates/arang-core/src/keymap.rs:9-14`) — command name and arguments are both `String`, with no schema, no validation, no capability, and no description. `Keymaps` maps `map name → key sequence → Action` (`keymap.rs:44-50`). `feed(key) -> Outcome::{Pending, Action, Replay, Unhandled}` (`keymap.rs:132-171`) does not know whether the bound command is actually registered; the kernel knows nothing about modes (`keymap.rs:1-5`: "The kernel knows nothing about modes").

- `arang.cmd.register` via `add_command` allows an existing name to be overwritten without warning (`commands.set(name, function)`).
- `:lua` / `:source` execute freely (`runtime/arang/mode.lua` around 781-800); relevant to the security boundary (A3), not to the command contract itself.

### 1.3 Audit conclusion

Events and commands work today, but the contract between caller and handler is an informal Lua convention: string names, positional arguments, free-form payloads, and manual unpacking on every side. The new contract in sections 2-4 aims to type events, add command descriptors, and unify subscription lifecycle — all **additively**, so the current `arang.on/off/emit` and `arang.cmd.*` keep working during the transition.

---

## 2. Typed event contract (proposal)

### 2.1 Design principles

1. Core kernel events are defined in `arang-core` (free of Lua/mlua), then converted to Lua at the `arang-lua` boundary.
2. Every event has a canonical name (string) for Lua compatibility and an enum variant in Rust for direct Rust calls.
3. The payload for each variant is defined as a Rust struct with explicit types; conversion to a Lua table happens in `arang-lua`.
4. Custom events from plugins get a `Custom` variant with a namespaced name (`plugin.<module-id>.<event-name>`); core event names (e.g. `buffer:change`) are reserved for the kernel/host so plugins cannot forge them.
5. All existing emit guarantees are preserved: handler snapshot before execution, registration order (FIFO), per-handler error isolation, and a recursion limit of 16.

### 2.2 Core event enumeration (proposal)

The following proposed `Event` variants and their mapping to the existing string events:

| Rust variant | Lua string name | Proposed payload | Current source |
|---|---|---|---|
| `Event::Startup` | `startup` | empty | `host.rs:93` |
| `Event::Quit` | `quit` | `{ code?: i32 }` | `crates/arang-tui/src/app.rs:36` |
| `Event::Key` | `key` | `{ key: CanonicalKey }` | `host.rs:365` |
| `Event::Paste` | `paste` | `{ text: String }` | `host.rs:382` |
| `Event::Command` | `command` | `{ id: CommandId, args?: ... }` | `host.rs:334` (name only currently) |
| `Event::BufferOpen` | `buffer:open` | `{ id: BufferId }` | `host.rs:193`, `api.rs:303` |
| `Event::BufferClose` | `buffer:close` | `{ id: BufferId }` | `api.rs:351-353` |
| `Event::BufferSave` | `buffer:save` | `{ id: BufferId, path: PathBuf }` | `api.rs:331-338` |
| `Event::BufferChange` | `buffer:change` | `{ id: BufferId, revision?: u64 }` | `host.rs:409-419` (id only currently) |
| `Event::ModeChange` | `mode:change` | `{ from?, to: String }` | `runtime/arang/mode.lua:129` (from Lua) |
| `Event::Custom { name, payload }` | `plugin.*` | free-form | `arang.emit` from plugins |

Notes:
- `mode:change` is currently triggered from the Lua runtime, not from the Rust host; moving its emission to the host is an implementation option, not a requirement of this contract.
- `BufferChange` currently only sends the buffer id after `content_revision` changes. Additional payload (`revision`, change details) is recommended as an additive extension; undo/redo details are handled by A5.
- `Custom` needs a namespace to avoid colliding with core events; enforce at the Rust-Lua boundary.

Rust schema (illustrative, not yet implemented):

```rust
//! arang-core: event typed contract (draft)
use arang_core::Value; // already exists: Bool/Int/Float/Str

pub type BufferId = u64;
pub type EventSeq = u64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Startup,
    Quit { code: Option<i32> },
    Key { key: String },        // CanonicalKey newtype in a later phase
    Paste { text: String },
    Command { id: String, args: Vec<Value> },
    BufferOpen { id: BufferId },
    BufferClose { id: BufferId },
    BufferSave { id: BufferId, path: String },
    BufferChange { id: BufferId, revision: Option<u64> },
    ModeChange { from: Option<String>, to: String },
    Custom { name: String, payload: Vec<Value> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventEnvelope {
    pub seq: EventSeq,
    pub event: Event,
    pub origin: EventOrigin, // Core | Host | Plugin(ModuleId) | Frontend
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventOrigin { Core, Host, Plugin(String), Frontend }
```

Subscription filters (`EventFilter`) match by variant and/or string name for custom events.

### 2.3 Delivery guarantees (derived from current behavior)

1. Handler snapshot at emit time; handlers registered during an emit are not called in that same emit.
2. Invocation order = registration order (FIFO).
3. An error in one handler does not stop the others (snapshot + Rust-side `xpcall` equivalent).
4. The emit recursion limit remains in place (currently 16) to prevent infinite loops.
5. Events do not cross the current process/thread boundary (see a7 for the job model); events are an in-process mechanism.

---

## 3. Subscription lifecycle (proposal)

### 3.1 Current problems

- `arang.on` / `add_hook` return a global numeric id; cleanup must be done manually via `arang.off(id)`.
- There is no owner per subscription: when a module is reloaded or removed, there is no automatic cleanup of hooks, commands, overlays, keymap bindings, or prompts registered by that module (see the A3 cleanup list: hooks, commands, overlays, keymaps, timers).
- A single `next_id` counter is used for hooks, synthetic commands, and overlays (`prelude.rs:12, 16-19, 40-44, 85-90`).

### 3.2 Proposed subscription contract

| Element | Description |
|---|---|
| `Subscription` | `{ id, filter, owner: ModuleId, once, state }` |
| `SubscriptionId` | Numeric ID, per-type counter or a namespace-tagged global counter |
| `UnloadScope` | subscription owner scope: `Module(ModuleId)` (default), `Global`, or `Buffer(BufferId)` |
| Subscription status | `Active`, `Suspended` (module suspended: subscription retained but not delivered), `Removed` |
| `subscribe(filter, handler, scope) -> SubscriptionId` | replaces `arang.on`; records the owner automatically |
| `unsubscribe(id)` | replaces `arang.off(id)` |
| `unsubscribe_all(owner)` | called by the host on module unload/suspend; cleans up hooks, commands, keymap bindings, overlays, prompts, and recorded UI hooks owned by the module |

Important rules:
- Every new `arang.on` is bound by default to the module currently being loaded (known to Rust during `require`/file load); subscriptions created outside a module context get the owner `Global`.
- Suspended module: all its subscriptions become `Suspended`; they receive no events. `resume` reactivates them.
- Unloaded module: `unsubscribe_all(owner)`; also remove commands that module registered in `__arang.commands`, keymap bindings referring to those commands, module-owned overlays, and module-owned active prompts (A3 cleanup checklist).

Integration with A7 (job/workspace): subscriptions must not hold cross-thread `Rc<RefCell>` references; when the job model is introduced, subscriptions are bound to the host thread or use channels (details in a7, outside the scope of A6).

---

## 4. Command descriptors (proposal)

### 4.1 Current problems

Commands are only string names in a Lua table; callers cannot know whether a command exists except by trying `arang.cmd.run` and getting `"unknown command"`; there is no argument schema, no description for discovery UI (command palette), no capability requirement, and no record of who registered the command.

### 4.2 `CommandDescriptor` (illustrative)

```rust
//! arang-core: command descriptor (draft)

pub struct CommandDescriptor {
    pub id: CommandId,            // namespaced, stable: "arang.buffer.save" / "plugin.foo.lint"
    pub title: String,            // user-facing label, in English
    pub description: Option<String>,
    pub category: Option<String>, // discovery group, e.g. "Buffer", "Format", "Plugin: foo"
    pub aliases: Vec<String>,
    pub keywords: Vec<String>,
    pub args_schema: ArgSchema,   // list of ArgSpec: name, type, required, default, description
    pub capability: Option<CapabilityRequirement>, // see A3; default deny for ordinary plugins
    pub when: Option<ContextFilter>, // execution context, e.g. active buffer, not read-only
    pub source: ModuleId,         // registering module
    pub hidden: bool,             // hide from command palette
}

pub struct ArgSpec {
    pub name: String,
    pub r#type: ArgType,          // Str | Int | Bool | Float | optional Value
    pub required: bool,
    pub default: Option<Value>,   // arang_core::Value already exists (Bool/Int/Float/Str)
    pub description: Option<String>,
    pub enum_values: Option<Vec<Value>>,
}

pub enum CapabilityRequirement { None, Any(Vec<Capability>), All(Vec<Capability>) }
```

`Capability` uses the A3 schema names (e.g. `fs.read`, `fs.write`, `buffer.edit`, `command.register`, `ui.overlay`, `shell.exec`). Default deny for ordinary plugins means `command.register` itself requires a capability, and invoking a command with a `capability` is matched against the capability list granted to the caller (enforcement details in A3, not here).

### 4.3 Commands vs `Action` in the kernel

`Action{name, args}` in `keymap.rs:9-14` is retained as the keymap-level reference. In a later phase, `name` is interpreted as a `CommandId`; `args` (`Vec<String>`) is retained for backward compatibility of bindings, while the descriptor provides a richer schema. The kernel still does not know whether a `CommandId` is registered; availability checks are done by the host/Lua at dispatch (as today), or by the core when the registry moves to `arang-core` (an implementation decision, not made here).

### 4.4 Lua API (additive, backward compatible)

The existing API is unchanged; what is added:

- `arang.cmd.register(name, fn, opts?)` — optional `ops` contains a partial descriptor (`title`, `description`, `category`, `capability`, `when`, `hidden`); if omitted, a synthetic descriptor with `hidden = true` is used.
- `arang.cmd.describe(id) -> descriptor | nil` — discovery metadata.
- `arang.cmd.list_descriptors() -> list[descriptor]` — for the command palette.
- `arang.cmd.list()` is retained (list of names).

Anonymous `__fn_N` commands (from `arang.key.bind` with a function) get a synthetic descriptor with `source = "__keymap"`, `hidden = true`.

---

## 5. Integration with A3 (capability) and A9 (manifest)

### 5.1 With A3 — capability & extension isolation

- `CommandDescriptor.capability` is the direct integration point with the A3 capability schema (`fs.read`, `fs.write`, `buffer.edit`, `command.register`, `ui.overlay`, `shell_exec`, etc.). A command that declares a required capability can only be invoked by a module that has that capability; ordinary plugins are default deny.
- Event subscriptions can also associate capability requirements (e.g. a `buffer:change` subscription requires `buffer.read` — an A3 decision). Events published by the host are still delivered; filtering by capability happens when registering the subscription, not at emit time (to keep it simple and consistent with the A3 error-containment model, not security containment).
- Custom event emission: plugins may publish events in the `plugin.<module-id>.*` namespace; forging core event names (`buffer:change`, `command`, etc.) is rejected at the Rust-Lua boundary.
- The A3 unload cleanup list is extended with event subscriptions: hooks/events, commands, keymap bindings, overlays, prompts, UI hooks, timers.

### 5.2 With A9 — module manifest & compatibility policy

The module manifest (A9) statically declares what a module needs and provides:

- `id`, `version`, `arang.api` (compatible API version range; the current `api_version = 1` at `api.rs:18` is **not** guaranteed permanent under the PRD Redesign decision; see `docs/specifications/compatibility-policy.md`),
- `capabilities` — requested capability list (aligned with the A3 schema),
- `commands` — list of `CommandDescriptor` without handlers (id, title, args_schema, capability, etc.),
- `events.emits` / `events.listens` — event names published and intended to be listened to,
- available lifecycle hooks (load → activate → suspend → unload, A3).

At load time, the host (or manifest layer) validates: every command registered at runtime matches `commands` in the manifest; every event subscription matches `events.listens`; requested capabilities comply with the user grant policy. ID collisions are prevented by namespacing: `arang.*` for core and `plugin.<module-id>.*` (or the module id) for extensions.

Command descriptors from section 4 are the runtime representation of `commands` entries in the A9 manifest; the event enum from section 2 is the runtime representation of `events.*` in the manifest. Together these two documents form a verifiable module interface without implementing a package manager (per PRD §8.4: Arang does not require a single package manager).

---

## 6. Mapping table: current → proposed contract

| Aspect | Current | Proposed A6 contract |
|---|---|---|
| Event names | free-form Lua strings | `Event` enum in `arang-core` + canonical names |
| Event payload | free-form `Variadic<Value>` | Struct defined per variant; conversion in `arang-lua` |
| Core event forgery | Allowed from Lua | Rejected at the boundary; namespaced `Custom` for plugins |
| Subscription ID | global `__arang.next_id` counter | `SubscriptionId` with owner/module |
| Unsubscribe | manual `arang.off(id)` | `unsubscribe(id)` + automatic `unsubscribe_all(owner)` on unload/suspend |
| Subscription lifecycle | None | `Active` / `Suspended` / `Removed` |
| Command registry | Lua table `__arang.commands` | defined `CommandDescriptor`, stored in core or Lua (implementation decision) |
| Argument schema | None | `ArgSchema` / `ArgSpec` with types and defaults |
| Command capability | None | `capability` referencing the A3 schema |
| Discovery metadata | None | `title`, `description`, `category`, `aliases`, `keywords`, `hidden` |
| Command/binding owner | Not recorded | `source: ModuleId` |
| `command` event emission | Name only | Extended with `id` and `args` (additive) |

---

## 7. What this task does not do

- No code changes in `crates/` or `runtime/`.
- No implementation of `CommandRegistry`, the `Event` enum, or new Lua APIs.
- No new dependencies (no `criterion`, no new crate; see RULES §16 points 3 and 22).
- The decision on whether the registry moves to `arang-core` or stays in `arang-lua` is deferred to the implementation phase; the contract here is designed to work with both options.

---

## 8. Reference evidence verification

The file:line references in this document have been checked against the current worktree:

- `crates/arang-lua/src/api.rs:27-48` (`arang.on/off/emit`), `:18` (`api_version = 1`), `:113-118` (`add_command`), `:303` (`buffer:open` emit), `:331-338` (`buffer:save`), `:351-353` (`buffer:close`), `:977-1044` (`cmd_api`).
- `crates/arang-lua/src/host.rs:93` (`startup`), `:193` (`buffer:open`), `:288-299` (`Host::emit`), `:303-337` (`Host::dispatch`), `:334` (`command` emit), `:365` (`key`), `:382` (`paste`), `:388-408` (prompt events), `:409-419` (`after_call` → `buffer:change` at `:415`), `:422-432` (UI hooks), `:601`, `:658-665`, `:693`, `:733`, `:772`.
- `crates/arang-lua/src/prelude.rs:7` (`commands` table), `:12` (`next_id`), `:16-19` (`next`), `:24-38` (`safe`/`report`), `:40-44` (`add_command`), `:46-51` (`dispatch`), `:53-63` (`add_hook`/`remove_hook`), `:65-80` (`emit` + recursion limit 16), `:81-83` (`emit_args`), `:85-91` (`add_overlay`/`remove_overlay`), `:97-110` (`prompt_event`).
- `crates/arang-core/src/keymap.rs:9-14` (`Action`), `:32-42` (`Outcome`), `:44-50` (`Keymaps`), `:132-171` (`feed`).
- `crates/arang-core/src/value.rs:1-...` (`Value::Bool/Int/Float/Str`).
- `crates/arang-lua/src/shared.rs` (`Rc<RefCell<Editor>>`, non-`Send`; relevant to A7).
- `crates/arang-tui/src/app.rs:36` (`quit` emit).
- `runtime/arang/mode.lua:129` (`mode:change`), around `:781-800` (`:lua` / `:source`).
- `docs/API.md:19-21` and the built-in event list.

Note: some lines in `docs/API.md` list events that are registered but do not always have a centralized emit implementation (e.g. events originating from the Lua runtime); this is noted for synchronization in the next implementation phase, not part of the A6 scope.

---

## 9. Verification plan for implementation (notes for the next phase)

When this contract is realized, minimal verification:

1. `cargo test -p arang-core -p arang-lua` passes without regression on existing `arang.on/off/emit`, `arang.cmd.*`, and `keymap` tests.
2. Each new event has one unit test validating the payload shape at the Lua boundary.
3. The key-sequence order regression test (proposed A10) covers `Outcome::Action`, `Replay`, `Pending`, `Unhandled` with the new `CommandId`.
4. No new dependencies are added without orchestrator approval (RULES §16 point 3).
