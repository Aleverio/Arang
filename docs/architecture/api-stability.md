# API Stability Contract

**Status:** Phase 6 stabilization policy. This document is the authority for
what may change between releases and what is still experimental.

## Version signals

- `arang.version` is the Arang crate version.
- `arang.api_version` is the Lua API contract version, currently `1`. It stays
  `1` for additive and bugfix releases. Removing or changing the meaning of an
  existing published binding requires a new major value and a migration note in
  `RELEASE_NOTES.md`.
- `arang_lua::api::API_VERSION` is the Rust-side single source of truth for the
  value published to Lua. The surface regression test checks both sides.

## Lua tiers

### Stable — published, do not break within `api_version = 1`

- Root: `version`, `api_version`, `config`, `on`, `off`, `emit`, `on_owned`,
  `on_typed`, `off_typed`, `emit_custom`, `unsubscribe`, `unsubscribe_all`.
- Namespaces: `editor`, `buffer`, `fs`, `key`, `cmd`, `ui`, `log`, `cap`, `bus`.
- The additive aliases `arang.command` (same surface as `arang.cmd`) and
  `arang.unsubscribe` (alias of `arang.off`) are permanent within this contract.
- Existing functions may gain optional trailing arguments, but their names,
  return shapes, and default behaviour must not change.

### Provisional — published, may change with a migration note

- `arang.module` and its manifest contract (`arang/module-manifest/v0`).
- `arang.editor.profile()`, `arang.editor.budget()`, `arang.module.profile()`,
  and the `--profile` / `ARANG_PROFILE` selection rules.
- Typed-event helpers `on_typed`, `off_typed`, `emit_custom`, `bus`, and command
  descriptors from `cmd.describe()` / `cmd.list_descriptors()`.
- Keymap defaults and runtime Lua files: user configs may depend on them, so
  changes must be announced, but they are not part of the `api_version` counter.

### Internal — no compatibility promise

- The `__arang` global and its helper functions, bridge tables, owner tags, and
  render data structures (`ViewData`, `DrawOp`, `Segment`). Alternative
  frontends may use the render types, but the host may reshape them.
- Host internals (`HostOptions`, `Shared`) and CLI flag ordering are Rust/CLI
  implementation details rather than extension API.

## Rust tiers

- Stable: `arang_core` editing primitives (`Editor`, `Buffer`, `Keymaps`,
  `History`, `Transaction`, `Value`) and the `Fs`/`Clock`/`Input` pal traits.
- Provisional: `arang_core::module`, `arang_core::profile`, and the
  `arang_lua::render` types.
- Internal: private fields and helper functions in every crate.

## Change procedure

1. Additive changes: add the binding, document it in `docs/API.md`, extend
   `crates/arang-lua/tests/api_surface.rs`. No version signal change needed.
2. Deprecation: keep the old name working for at least one minor release, log a
   warning through `arang.log.warn`, and record the removal version in
   `RELEASE_NOTES.md`.
3. Breaking changes: bump `arang.api_version`, update this document and
   `docs/API.md`, and provide a short migration example in the release notes.

## Enforcement

- `crates/arang-lua/tests/api_surface.rs` fails if any published root or
  namespace binding disappears or changes its Lua type.
- `bash scripts/stability-check.sh` runs formatting, the full workspace test
  suite, the reproducible text benchmark, and `git diff --check` with one
  command. It is the release gate used for Phase 6 and later.
- `docs/architecture/testing-regression-strategy.md` tracks the broader test
  inventory; historical Phase 0 counts in that document are explicitly
  labelled as a baseline, not current numbers.
