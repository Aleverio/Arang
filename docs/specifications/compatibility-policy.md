# Compatibility Policy v0 — compatibility policy

**Status:** Phase 0 draft, following the PRD **Redesign** decision. No code, bindings, or dependencies changed.\
**Companion document:** `docs/specifications/module-manifest-v0.md` (format), A3 (capability), A6 (command/event).

---

## 1. Principles

1. **Redesign, not a stability promise.** PRD v0.2 establishes the *Redesign* compatibility strategy (`PRD.md:87`) and the early phase is not API stabilization (`PRD.md:198`). Therefore there is no promise that `arang.api_version = 1` is a permanent contract.
2. **The written contract decides, not an introspection number.** What the host promises is `api.contract` + `api.min_host`/`api.max_host` in the manifest plus `docs/API.md` documentation for that contract.
3. **Reject early, do not partially enable.** An incompatible module is rejected before `entry` is executed. No "try running it, error later".
4. **The core stays neutral.** `arang-core` must not depend on Lua, TUI, or filesystem (RULES). Compatibility adapters belong in the host/Lua layer.
5. **Alternative implementations are allowed.** This specification governs *when* a module is accepted, not *who* may implement the loader.

## 2. Baseline facts

| Fact | Evidence |
|---|---|
| Workspace/host version `0.1.1` | `Cargo.toml:6` |
| `arang.version = env!("CARGO_PKG_VERSION")`, `arang.api_version = 1` (hardcoded) | `crates/arang-lua/src/api.rs:17-18` |
| `docs/API.md` documents both without a stability promise | `docs/API.md:14-23` |
| Runtime Lua 5.4, vendored via mlua | `Cargo.toml:15` |
| Command registry = global Lua table; events = strings; global hook IDs | `crates/arang-lua/src/api.rs:27-48`, `:977-1044`, `crates/arang-lua/src/prelude.rs:6-19` |
| Host emits `buffer:change` with an integer ID argument | `crates/arang-lua/src/host.rs:411-418` |
| Plugins are executed from `.lua` files without metadata | `crates/arang-lua/src/host.rs:161-177` |
| No `toml` crate in the lockfile; `semver`/`serde` are transitive | `Cargo.lock` |

`api_version = 1` today is an **API-era marker**, not a contract number a module can `if` on. The number may stay `1` while event payloads change; therefore modules must ask for the contract/host range rather than guess from this number.

## 3. Three distinct version layers

| Layer | Example | Determined by | Rule |
|---|---|---|---|
| Host version | `0.1.1` | workspace `Cargo.toml:6` | SemVer 2.0.0; for the 0.x era, a minor bump **may** break the contract |
| Module version | `0.1.0` | module author | SemVer 2.0.0; behavior follows the declared contract |
| API contract version | `lua-api-v0` (Phase 0) | Arang + community via specification | `v0` = experimental, breaking allowed; `v1` = only promised stable after Phase 6 |

`arang.api_version = 1` is not in this table. It remains for introspection compatibility, but **must not** be used as a condition for logic branching in modules. If the host later adds a new field (e.g. `arang.api.contract`), that is an **addition**, not a replacement for `api_version`.

## 4. Module acceptance rules

The host accepts a module only if all checks pass:

```text
1. schema == "arang/module-manifest/v0"
2. api.contract is in the list of contracts supported by the host
3. host version >= api.min_host and < api.max_host
4. api.lua matches the host Lua (Phase 0: 5.4)
5. all required dependencies are satisfied; no cycles; no duplicate IDs
6. all requested capabilities are known AND can be granted by the host (A3)
7. compatibility.profiles/platforms include the active profile & platform
8. provides.commands do not conflict with other active commands
9. lifecycle hook resolvable; entry does not escape the module directory
10. unknown fields are only allowed under [x.<vendor>]
```

Details of rules 1–10 are in `docs/specifications/module-manifest-v0.md:165` (section "Validation at load"). Failure of any rule → the module is rejected entirely, not partially enabled. Errors must name the field, value, and reason.

If these rules are implemented in code, return the existing `arang_core::Result`/`Error` or a clear new error type in the extension crate (RULES). Do not `panic!`.

### 4.1 Capabilities and degradation

- Default = **deny**. An empty `capabilities.requested` means the module gets zero new rights.
- The host may grant less than requested only if A3 declares that capability optional for that module. Otherwise, reject.
- A module must not use APIs requiring a capability that was not granted. Violation = suspend + error, not a silent fallback.
- `arang.fs.read/write` currently has no path limits (`crates/arang-lua/src/api.rs:701-855`); until enforcement exists, `fs.read`/`fs.write`/`fs.list` declarations in the manifest are **metadata only**, not protection.


| Capability | Default plugin biasa |
|---|---|
| `fs.read` | Deny — allowed prefixes |
| `fs.write` | Deny — allowed prefixes |
| `fs.list` | Deny — allowed prefixes |
| `fs.cwd` | Deny |
| `shell.exec` | Deny |
| `runtime.load` | Deny |
| `config.write` | Deny |
| `buffer.edit` | Allow — limited to plugin-owned buffers |
| `command.register` | Allow — prefixed namespace; do not overwrite built-in commands |
| `ui.overlay` | Allow — limited duration/screen zone |
| `event.emit:*` / `event.subscribe:*` | Allow for the module's own namespaced events; system events need permission |
## 5. Migration path when contracts change

| Change type | Example | Required procedure |
|---|---|---|
| Additive, compatible | new manifest field, new command, new event | Minor host bump; old fields remain readable; old modules need no change |
| Breaking in `v0` | `buffer:change` payload changes from integer to table | Keep `lua-api-v0` **or** move to `lua-api-v1`; raise `api.min_host`; note in release notes; the host may load two contract adapters in one transitional release |
| Breaking in `v1` (after stable) | rename field, remove API | Requires a new `lua-api-v2` contract; `v1` remains supported for two minor host releases; announcement + deprecation logs in both releases |
| Deprecation | old API still works but will be removed | Mark in `docs/API.md` + host log when a module uses it; provide a replacement `api.contract`; do not remove without the period above |
| Removal | API is actually gone | Only after the deprecation period; the host rejects old manifests with a message naming the replacement |
| Bug fix without contract change | private host behavior | Patch bump; modules need no re-declaration |

Concrete example: `buffer:change` today carries an integer buffer ID (`crates/arang-lua/src/host.rs:415`). If a new contract carries `{ id, revision }`, old modules requesting `lua-api-v0` still receive an integer; new modules declare `lua-api-v1` and receive a table. The host chooses the payload shape **based on the declared contract**, not on the host version or `arang.api_version`.

Shim rule: compatibility adapters live in `arang-lua`/host or the Lua runtime. `arang-core` must not gain a Lua/TUI dependency because of a shim (RULES + A1).

## 6. Interoperability without a mandatory package manager

- Anyone may write a manifest parser, loader, dependency resolver, registry, or package manager. This specification grants no exclusive rights to official components.
- Compliance levels a third-party implementation may claim:
  1. **Reader**: can read and validate fields per section 4.
  2. **Loader**: can activate/deactivate modules with the proper lifecycle.
  3. **Full host**: can enforce capabilities, contracts, and A6 metadata.
- Manifest dependencies deliberately have no mandatory `source` field. How to find modules is up to each tool; the official host uses the existing config/plugin directories (`crates/arang/src/lib.rs:122-150`).
- The `[x.<vendor>]` namespace is for tool-specific metadata and must be ignored by other implementations.
- `api.contract` today only defines `lua-api-v0`. Other runtime contracts may be added later via new specifications; the host's supported contract list is explicit, not "whatever exists".
- Official components (`arang.*`) are references, not requirements. Community modules may provide replacements with their own IDs and `compatibility.replaces` if they want host negotiation.

## 7. Relationship to A3 and A6

| Party | What this contract takes | Notes |
|---|---|---|
| A3 — isolation | Capability taxonomy, default deny, lifecycle cleanup | The manifest only has `requested`; A3 decides `granted`. Important: recursion limit 16 + `xpcall` + throttling (`crates/arang-lua/src/prelude.rs:32-38`, `:65-79`, `crates/arang-lua/src/host.rs:431-447`) = *error containment*, not security containment |
| A6 — event/command | Typed event + command descriptors (id, args schema, capability) | Events are currently strings (`crates/arang-lua/src/api.rs:27-48`, `crates/arang-lua/src/host.rs:411-418`) and commands have no schema (`crates/arang-lua/src/api.rs:977-1044`). `provides.*` in the manifest is metadata to be verified by A6, not an implementation |
| Manifest v0 | Fields `api.*`, `dependencies.*`, `compatibility.*`, `lifecycle.*` | Inputs to this policy |

A6 will also replace global subscription IDs (`crates/arang-lua/src/prelude.rs:53-63`) with owner-based subscriptions. That is a prerequisite for `on_unload` to actually remove hooks; before then, cleanup can only be assumed.

## 8. Compatibility test matrix (for Phase 1)

| Case | Expected |
|---|---|
| `contract = "lua-api-v1"` while the host only supports `v0` | Rejected before `entry` runs; error names the supported contracts |
| Host version `0.2.0`, `max_host = "<0.2.0"` | Rejected |
| `min_host` higher than the host version | Rejected |
| Required dependency missing | Rejected; `optional = true` dependency → continue with recorded degradation |
| Cycle A → B → A | Rejected with the cycle chain in the error message |
| Unknown or ungrantable capability | Rejected; no silent grants |
| `embedded` profile running a module that only supports `full` | Rejected |
| Two modules register the same command name | Second module rejected, first stays active |
| `on_activate` throws an error | Roll back all registrations by that owner; other modules stay active |
| `on_unload` completes | Owner registry empty (commands, hooks, overlays, keymaps); otherwise log.error + mark module dirty |
| `api_version = 1` changes on the host but the contract is the same | Module behavior unchanged; this must be proven by test |

The tests above are deterministic and require no new dependencies. Avoid PID-based temp paths if the harness runs in parallel later (A10 note about `crates/arang-lua/tests/runtime.rs:135-174`).

## 9. Decisions and trade-offs

| Decision | Reason | Trade-off |
|---|---|---|
| TOML, not YAML | Fits the Rust ecosystem; no new YAML parser needed | `toml` crate not yet in the lockfile → must be added at implementation time (recommendation, not installed in Phase 0) |
| Contract ID + host ranges, not an `api_version` number | `api_version = 1` is hardcoded (`crates/arang-lua/src/api.rs:18`) and cannot serve as a promise | Needs a contract→host mapping table; more complex but honest |
| Strict validation, extensions via `[x.*]` | Better to reject a bad module than corrupt state | Module authors must follow the schema exactly |
| Optional manifest, old plugins keep working | RULES forbid changing old bindings; Phase 0 is audit only | Two code paths until migration is complete |
| Default-deny capability | Community extensions are not automatically trusted (PRD §14, A3) | Some old plugins need extra declarations when the managed path becomes mandatory |
| No mandatory package manager | PRD §8.4 | Dependency resolution may differ across implementations; interoperability depends on consistent IDs + SemVer |

## 10. Summary for the orchestrator

- Do not promise stability for `api_version = 1`: it is an API-era number, not a contract.
- Use `api.contract` + `min_host`/`max_host` as module acceptance criteria.
- `v0` is experimental: breaking changes must go through a `min_host` bump and release notes; `v1` only gets a two-minor deprecation window.
- All capability enforcement and hook cleanup remain the work of A3/A6 + host; this document is only a contract, not a claim that the behavior already exists.
