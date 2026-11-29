# Module Manifest v0 — interoperability specification

**Status:** Phase 4 reference implementation available in `arang-core` + `arang-lua`; the TOML parser and package manager remain out of scope.\
**Decision owner:** Arang Phase 0 (task A9). The capability section follows A3; the command/event section follows A6.\
**Goal:** a manifest format usable by any loader implementation, without a mandatory package manager.

---

## 1. Scope and terminology

- **Module**: one distributable unit that can be activated/deactivated. It may be a plugin, alternative runtime, component (syntax, picker), theme, or language support.
- **Manifest**: the `arang-module.toml` file in the module directory. It contains metadata + declarations, **not** code and **not** a security guarantee.
- **Host**: the party that reads the manifest, validates it, decides grants, and calls hooks. The official host is `arang-lua`, but this specification does not require it.
- **Production vs consumption**: the module declares `requested`; the host decides `granted`. A manifest never contains `granted` because that is host policy.

Not defined here: how to download modules, registry format, lockfile format, cryptographic signatures, and payment mechanisms. Those are community territory.

## 2. Current state (code evidence)

| Fact | Evidence |
|---|---|
| Host version = `0.1.1`; Lua = 5.4 via mlua | `Cargo.toml:6`, `Cargo.toml:15` |
| `arang.version` comes from `CARGO_PKG_VERSION`, `arang.api_version` is a fixed `1` | `crates/arang-lua/src/api.rs:17-18` |
| Plugins are scanned as `*.lua` in `<config>/plugins`, sorted, then executed one by one | `crates/arang-lua/src/host.rs:161-177` |
| `package.path` includes config, `config/plugins`, project `.arang`, and runtime | `crates/arang-lua/src/host.rs:99-119` |
| `arang.fs.read/write/exists/is_dir/list/walk` use paths as-is without limits | `crates/arang-lua/src/api.rs:701-855` |
| `:lua` and `:source` execute arbitrary chunks | `runtime/arang/mode.lua:781-800` |
| Global `__arang` registry: `commands`, `hooks`, `overlays`, `prompts`, `ui`; monotonically increasing global IDs | `crates/arang-lua/src/prelude.rs:6-19` |
| Commands are registered/looked up/removed via a global Lua table, with no argument schema | `crates/arang-lua/src/api.rs:977-1044`, `crates/arang-lua/src/prelude.rs:40-51` |
| Events are still strings: `arang.on/off/emit`, host emits `buffer:change` with an integer ID | `crates/arang-lua/src/api.rs:27-48`, `crates/arang-lua/src/host.rs:411-418` |
| The kernel only has `Action { name, args }`, not command descriptors | `crates/arang-core/src/keymap.rs:9-42` |
| Config dir, plugin dir, and CLI flags determine module sources | `crates/arang/src/lib.rs:23-35`, `crates/arang/src/lib.rs:122-150` |
| No `toml` crate in the lockfile; `semver`/`serde` are only transitive | `Cargo.lock` (no `name = "toml"` entry; `semver` and `serde` entries exist) |

**Consequence:** manifest v0 is **additive**. Old `plugins/*.lua` plugins keep working as now (no bindings changed). A new manifest does not automatically make `arang.fs` safe; capability enforcement is the work of A3/host.

## 3. File format

- Name: `arang-module.toml`, one file per module, UTF-8, TOML 1.0.
- Keys use `snake_case`. Unknown fields are **rejected**, unless under the `[x.<vendor>]` namespace (ignored by other implementations).
- Paths are relative to the manifest directory. `entry` must be relative and must not contain `..`.
- All fields are strings, arrays of strings, or tables as written below. No expressions/evaluation in the manifest.

### 3.1 Field

Seven groups must be present in this format: **identity** (`module.id`), **version** (`module.version`), **dependency declarations** (`dependencies.*`), **API contract range** (`api.contract` + `api.min_host`/`api.max_host`), **capability declarations** (`capabilities.*`), **compatibility metadata** (`compatibility.*`), and **lifecycle hooks** (`lifecycle.*`).

| Field | Required | Type / rule | Purpose |
|---|---|---|---|
| `schema` | yes | literal `arang/module-manifest/v0` | Specification version; different value → rejected |
| `module.id` | yes | unique identifier, lowercase, dotted, ≤128 chars | Identity. `arang.*` reserved for official modules |
| `module.name` | yes | string, ≤80 chars | Display name |
| `module.version` | yes | SemVer 2.0.0 without `v` prefix | Module version |
| `module.kind` | yes | `plugin` / `runtime` / `component` / `theme` / `language` | Determines the activation path |
| `module.entry` | yes | relative path to a Lua file | Entry point; hooks are referenced as functions exported by this entry |
| `module.description` | no | string | Short description |
| `module.authors` | no | string array | Credit |
| `module.license` | yes | SPDX identifier | Examples `Apache-2.0`, `MIT` |
| `module.homepage`, `module.repository` | no | URL | Metadata, not used by the loader |
| `api.contract` | yes | `lua-api-v0` for Phase 0 | Runtime/API contract, not an `api_version` number |
| `api.min_host`, `api.max_host` | yes | SemVer requirement | Supported host version range; `max_host` required |
| `api.lua` | no | `5.4` in Phase 0 | Expected Lua version |
| `dependencies.<id>.version` | yes per entry | SemVer requirement | Dependency; key = `module.id` |
| `dependencies.<id>.optional` | no | bool, default `false` | `true` → may degrade if missing |
| `dependencies.<id>.purpose` | no | string | Reason, used in error messages |
| `capabilities.requested` | no | array of capability names | Requested rights; **default deny** when empty |
| `capabilities.scopes.<name>` | no | table | Scope parameters, e.g. prefixes for `fs.read`/`fs.write`/`fs.list` |
| `compatibility.profiles` | no | array `full`/`minimal`/`lightweight`/`embedded`/`development` | Supported build profiles (PRD §10) |
| `compatibility.platforms` | no | array `linux`/`macos`/`windows`/`embedded` | Supported targets |
| `compatibility.replaces`, `compatibility.conflicts` | no | array `module.id` | Negotiation between alternative modules |
| `lifecycle.<hook>` | no | function name in `entry`, e.g. `M.on_load` | Hook; must not be inline Lua |
| `provides.commands.<name>` | no | table `{ args = [...], capability = "..." }` | Command metadata for A6/discovery |
| `provides.events.<name>` | no | table `{ args = [...] }` | Typed event metadata for A6 |
| `x.<vendor>.*` | no | free-form | Extension namespace; ignored by the official host |

The capability names used in this document are aligned with A3 in this refinement pass: `fs.read`, `fs.write`, `fs.list`, `fs.cwd`, `shell.exec`, `runtime.load`, `config.write`, `buffer.edit`, `command.register`, `ui.overlay`, and custom namespaced events (`event.emit:*` / `event.subscribe:*` with events named `<module.id>:<event>`, e.g. `statusclock:tick`, `syntax:rules:changed`). Default deny for ordinary plugins: `fs.read`, `fs.write`, `fs.list`, `fs.cwd`, `shell.exec`, `runtime.load`, `config.write`. `buffer.edit`, `command.register`, `ui.overlay`, and the module's own namespaced events are **not** denied by default (not all system events: explicit permission is needed). Capabilities outside this list are unused; new names are handled via A3, not here.

### 3.2 Minimal example — community module

Illustrative example, not a module that exists in the repo:

```toml
schema = "arang/module-manifest/v0"

[module]
id = "com.example.statusclock"
name = "Status Clock"
version = "0.1.0"
kind = "plugin"
entry = "init.lua"
description = "Clock in the statusline"
license = "MIT"

[api]
contract = "lua-api-v0"
min_host = "0.1.1"
max_host = "<0.2.0"
lua = "5.4"

[dependencies]
"arang.syntax" = { version = ">=0.1, <0.2", optional = true }

[capabilities]
requested = ["command.register", "event.subscribe:*", "ui.overlay"]

[compatibility]
profiles = ["full", "minimal", "development"]
platforms = ["linux", "macos", "windows"]

[lifecycle]
on_activate = "M.on_activate"
on_unload = "M.on_unload"

[provides.commands]
"statusclock.toggle" = { args = [], capability = "command.register" }

[provides.events]
"statusclock:tick" = { args = ["epoch:int"] }

[x.example]
update_url = "https://example.invalid/arang-modules.json"
```

### 3.3 Example — official module (reference)

An official module is a reference implementation, not the only choice. This example "wraps" `runtime/arang/syntax.lua`, which is currently `require`d from `runtime/init.lua:19`; it **does not yet** have a manifest:

```toml
schema = "arang/module-manifest/v0"

[module]
id = "arang.syntax"
name = "Syntax highlighting (reference)"
version = "0.1.0"
kind = "component"
entry = "syntax.lua"
description = "Default highlight rules"
license = "Apache-2.0"

[api]
contract = "lua-api-v0"
min_host = "0.1.1"
max_host = "<0.2.0"
lua = "5.4"

[dependencies]

[capabilities]
requested = ["event.subscribe:*"]

[compatibility]
profiles = ["full", "minimal"]
platforms = ["linux", "macos", "windows"]

[lifecycle]
on_activate = "M.setup"
on_unload = "M.teardown"

[provides.events]
"syntax:rules:changed" = { args = ["filetype:string"] }
```

The `arang.` prefix is deliberately protected: the host rejects community modules that claim it, so they cannot impersonate official components.

## 4. Validation at load

The host must reject a module before executing `entry` if any of these rules is violated:

1. `schema` is not exactly `arang/module-manifest/v0`.
2. `module.id` does not match pattern `^(arang|[a-z0-9-]+)(\.[a-z0-9-]+)+$`, duplicates an active module, or uses `arang.*` without an official marker.
3. `module.version` is not valid SemVer; `api.max_host` is missing; `min_host`/`max_host` cannot be parsed.
4. `api.contract` is not among the host-supported contracts (Phase 0: only `lua-api-v0`).
5. Host version outside `[min_host, max_host)`; `api.lua` does not match the host Lua.
6. Required dependencies unmet, a cycle exists, or the module depends on itself.
7. Requested capability is unknown or cannot be granted by the host. A dependency's `optional = true` does not automatically make a capability optional — that is via A3 policy.
8. `entry` escapes the module directory or a hook is not resolvable to a function after `require`.
9. A command ID in `provides.commands` conflicts with another active command; an event name is not prefixed with the `module.id` segment (recommended, not a hard error in v0).
10. Unknown fields outside `[x.<vendor>]`.

Errors must name the offending field and the reason. If later implemented in Rust, use `arang_core::Result` / a new error type in the extension crate (RULES: minimal technical contract), not `panic!` or raw error strings.

## 5. Lifecycle and cleanup

Order: **load → activate → suspend → resume → unload**. `suspend`/`resume` may repeat; `unload` is terminal (must `load` again to become active).

| Phase | Host does | Module does |
|---|---|---|
| `load` | Read + validate manifest, resolve dependencies, compute capability grants. Module code not yet run. | — |
| `activate` | `require(entry)`, call `lifecycle.on_activate`, register commands/hooks/overlays/keymaps with **owner tags**. | Install hooks, commands, keymaps; do not touch files outside scope. |
| `suspend` | Disable owner-owned hooks/keymaps/overlays, call `on_suspend`. Save state. | Stop active work, do not open new files. |
| `resume` | Re-enable, call `on_resume`. | Restore state. |
| `unload` | Call `on_unload`, then verify the owner registry is empty. | Remove everything installed. |

Cleanup that must be proven (today's API is in the right column):

| Installed | How to remove now |
|---|---|
| Command | `arang.cmd.remove` — `crates/arang-lua/src/api.rs:1012-1020` |
| Hook/event | `arang.off(id)` — `crates/arang-lua/src/api.rs:35-42` |
| Overlay | `arang.ui.remove_overlay(id)` — `docs/API.md:115` |
| Keymap | `arang.key.unbind` / `arang.key.clear` — `docs/API.md:88-95` |
| Prompt callback | cancel the active prompt — `docs/API.md:117-118` |
| Timer/job | **no API yet**; this is a contract for A7, not a current claim |

Concrete risk: `__arang.commands`/`hooks`/`overlays` are currently global with monotonically increasing IDs and no owner (`crates/arang-lua/src/prelude.rs:6-19`, `:40-63`, `:85-95`). Without owner tags, the host cannot prove "owner registry empty" after unload. That is a host change needed at implementation time, **not** the module author's responsibility and **not** part of Phase 0.

Failure rule: if `on_activate` fails, the host must roll back (remove everything already registered by that owner) and report a single error. Other modules that are already active must not die as well. Hook errors are already throttled per name in `crates/arang-lua/src/host.rs:431-447`; that is *error containment*, not an isolation guarantee (see A3).

## 6. Migration from old plugins

- Plugins `plugins/*.lua` without a manifest are still loaded via the old path (`crates/arang-lua/src/host.rs:161-177`) and marked `unmanaged` in logs.
- Modules with a manifest use the managed path. Both may coexist in v0.
- `unmanaged` is **not** granted new capabilities; it uses today's existing behavior. This is a deliberate compatibility decision: do not change old bindings (RULES).
- When capability enforcement is active (after A3), the `unmanaged` path may be locked via a new host flag — an addition, not a removal of the old path.

## 7. Non-goals and claim limits

- A manifest is **not** a sandbox. `arang.fs` still has no path limits (`crates/arang-lua/src/api.rs:701-855`) and `:lua`/`:source` are still arbitrary (`runtime/arang/mode.lua:781-800`).
- A manifest is **not** proof that a module is safe. That is the domain of A3 + host policy.
- There is no official package manager, no mandatory registry, no mandatory lockfile format. This specification is enough for alternative implementations to build their own tools.
- There is no TOML parser among worktree dependencies; if a future implementation needs one, that is a separate dependency recommendation and **not installed** in Phase 0.

## 8. Relationship to other documents

- **A3** (`docs/architecture/security-extension-isolation.md`): owner of capability taxonomy, default deny, and boundaries. The manifest only declares requests.
- **A6** (`docs/architecture/event-command-contract.md`): owner of typed command/event descriptors. `provides.commands` and `provides.events` here are metadata consumed by that contract.
- **`docs/specifications/compatibility-policy.md`**: rules for when the host accepts or rejects this manifest, and the migration path when contracts change.
- **PRD §8**: the specification is open to alternative implementations; official components = references, not a monopoly.

## 9. Reference implementation (Phase 4)

- `arang_core::module` owns the portable contract: `ModuleManifest`, validation,
  `ModuleRegistry`, and the `loaded -> active -> suspended -> active -> unloaded`
  state machine. It has no Lua, TOML, or filesystem dependency.
- `arang.module` in the Lua API accepts a manifest table with the same keys as
  this document. Unknown keys are rejected except inside `x`; the official
  marker is the `official = true` field in `module`, supplied by a trusted host.
- The host declares owner `module.<id>` as community and grants exactly the
  requested capabilities. `event.emit:*` and `event.subscribe:*` grants match
  every event in that namespace.
- `compatibility.profiles` is checked against the active runtime profile
  (`--profile` or `ARANG_PROFILE`). An empty list accepts every profile.
- `on_load` runs once immediately before `on_activate`. Suspend removes owned
  commands, string/typed hooks, and overlays; `on_resume` must reinstall them.
  Failed activation cleans up and marks the module `unloaded`.
- Known limits of this reference implementation: no TOML parser is installed so
  callers pass a Lua table; keymaps and timers are not yet owner-tagged, so
  modules must manage them explicitly; there is no dependency-injection graph,
  only sequential load-order validation (cycles cannot load), and no package
  manager, registry, or signature verification.
