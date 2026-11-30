# Arang Release Notes

This file is read by `.github/workflows/build-release.yml` through `scripts/release-notes.sh`.
The section used is the one headed `## <version>` matching the version in
`Cargo.toml` when the release is created. Its content becomes the GitHub Release
description; the workflow then appends the list of built assets and GitHub's
automatic release notes.

Write descriptions in English. Use bullets that explain the impact on users
rather than internal details only.

## 0.1.22

- Added a Lua-only editor shell with a startup dashboard, file tree sidebar, shortcut menu, and a more informative status line.
- Added compact Ctrl-style defaults for save, open, find, goto line, buffers, undo/redo, explorer, shortcuts, and quit while keeping the Vim-style bindings.
- Unified the default runtime palette into a dark, cool monochrome theme shared by the status line, overlays, and syntax highlighting.
- Added render and keymap regression tests for the dashboard, explorer, shortcut menu, and status line modes.

## 0.1.21

- Added an explicit API stability contract: `arang.api_version` is now backed by `arang_lua::api::API_VERSION`, with stable/provisional/internal tiers documented in `docs/architecture/api-stability.md`.
- Added a Lua surface regression test that fails when any published root or namespace binding disappears or changes type.
- Added `scripts/stability-check.sh` as the single reproducible release gate for formatting, the full test suite, the text benchmark, and whitespace checks.
- Refreshed the testing strategy document to separate the historical Phase 0 baseline from current enforcement and remaining proposals.

## 0.1.20

- Added runtime build profiles (`full`, `minimal`, `lightweight`, `embedded`, `development`) selectable with `--profile` or `ARANG_PROFILE`; the full editor remains the default.
- Applied real resource budgets: constrained profiles limit open buffers and undo history, and module manifests declaring `compatibility.profiles` are rejected when the active profile is unsupported.
- Added reproducible `minimal` and `embedded` Cargo build profiles without adding dependencies or removing the default editor features.
- Exposed `arang.editor.profile()`, `arang.editor.budget()`, and `arang.module.profile()`, and reported the active profile in `ar --check`.
- Documented verified release targets, profile budgets, baseline measurements, and embedded feasibility in `docs/architecture/portability-and-profiles.md`.

## 0.1.19

- Added the Phase 4 module contract in `arang-core`: portable manifest validation, a lifecycle state machine, dependency checks, and command-conflict negotiation.
- Added the `arang.module` Lua API with trusted-only lifecycle calls, automatic owner declarations, requested capability grants, and owner-tagged cleanup on suspend/activate-failure/unload.
- Added wildcard matching for `event.emit:*` and `event.subscribe:*` grants.
- Documented the reference implementation and its current limits in `docs/specifications/module-manifest-v0.md` and `docs/API.md`.
- Added core and Lua integration tests for manifest validation, lifecycle cleanup, rollback, and custom-event grants.

## 0.1.18

- Completed the Phase 3 file workflow: `:saveas`, `:reload`, `:ls`, and `:qa` are available in the default runtime.
- Fixed `arang.buffer.save(nil, path)` so it saves the active buffer to the requested path instead of ignoring it.
- Added `arang.buffer.reload([id], [force])` with an unsaved-changes guard and a `buffer:change` event on success.
- Added core, Lua, and CLI smoke tests for open/edit/save/reload workflows.

## 0.1.17

- All project documentation, code comments, and release notes are now in English.
- Release descriptions are generated in English from this file.

## 0.1.16

- Fixed `ar --update`: updates now find the binary inside the
  `arang-v<version>-<target>/` folder of a release archive, so self-update
  succeeds instead of failing with "Could not find the required path".

## 0.1.15

- Releases are now automatic: just bump `version` in `Cargo.toml` and push to `main`.
- GitHub Actions creates the `vX.Y.Z` tag, builds every bundle, and publishes a
  release with complete assets for Linux, macOS, and Windows.
- The release description comes from this file plus the list of assets actually
  produced by the build. `ar --update` now has installable assets.

## 0.1.14

- Added filesystem access confinement for plugins: `fs.read:<folder>`,
  `fs.write:<folder>`, and `fs.list:<folder>` capabilities.
- Plugins can no longer escape an allowed folder through `../` or symlinks.
- Older capabilities without a prefix keep working as before.

## 0.1.13

- Lua commands are now registered with the editor core command registry.
- Argument validation and capability authorization are checked before a command runs.
- Command descriptors now come from a single authoritative source.

## 0.1.12

- Lua events now go through the editor core event bus.
- Event subscriptions can be suspended, resumed, and cleaned up when a module reloads.
- Events are no longer delivered twice to legacy hooks.

## 0.1.11

- Added a command metadata registry and scoped filesystem capabilities.
- Duplicate command registration is now rejected, so plugins cannot accidentally
  overwrite another plugin's command.

## 0.1.10

- Added a typed event bus in the editor core with a clear subscription lifecycle:
  subscribe, suspend, resume, change filter, and clean up by owner.
- Event delivery has a recursion limit so plugins cannot trigger infinite loops.

## 0.1.9

- Fixed `redo` after several keystrokes were coalesced into a single undo step.
