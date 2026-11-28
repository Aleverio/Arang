# Arang Architecture

## Goal

Arang separates the **editor kernel** from **editor behavior**. The kernel has no modes, command palette, complex syntax parser, or UI policy. The Lua runtime uses the kernel API to build the editing experience.

## Crates

```text
arang-core   -> editor state/primitives, no terminal/lua
arang-lua    -> mlua host, arang.* API, hooks, render snapshot
arang-tui    -> crossterm input + ratatui rendering
arang        -> CLI, embedded runtime, wiring
runtime/     -> default Lua behavior
```

## Data flow

1. The TUI reads keyboard/paste/resize events.
2. `arang-tui` converts keys to canonical strings.
3. `arang-lua::Host::handle_key`:
   - if a prompt is active, the key goes to the core prompt;
   - otherwise the key goes through `Keymaps` (active map);
   - an action calls a Lua command; an unhandled key emits the `key` event.
4. Lua mutates state through `arang.*`.
5. The host compares `content_revision`; if it changed, it emits `buffer:change`.
6. The host builds `ViewData`:
   - snapshots buffer/viewport;
   - calls `ui.gutter`, `ui.highlight`, `ui.statusline`, `ui.cmdline` hooks;
   - runs overlays.
7. The TUI draws `ViewData` with ratatui.

## Kernel boundary

The kernel (`arang-core`) has:

- `Buffer`: ropey text, cursor, scroll, undo/redo snapshots, filetype detection.
- `Editor`: multiple buffers, active buffer, prompt, selection, options, clipboard, message, revision.
- `Keymaps`: named maps, multi-key sequences, pending/replay.
- `StyleSpec`/`Value`: neutral data types for the API.

The kernel does not have: normal/insert modes, command registry, plugin loader, syntax highlighting, statusline layout.

## Lua host

`Host` owns `Lua` and `Rc<Shared>`.

- `Shared` contains `Editor`, `Keymaps`, terminal size, log path, config/runtime paths.
- `api.rs` registers the `arang.*` namespaces.
- `prelude.rs` creates the `__arang` registry for hooks, commands, overlays, prompt callbacks.
- `prepare_view` avoids holding `RefCell` borrows across Lua calls: snapshot data first, then call hooks.

## Default runtime

The default runtime is a reference implementation, not part of the kernel. Users can:

- replace the whole runtime with `--runtime`;
- override behavior through config/plugins;
- bind keys to Lua functions or command names;
- replace UI hooks.

## Safety/behavior

- Lua errors are caught and reported as messages/logs.
- UI hook errors are throttled per hook name.
- Project config is not loaded automatically unless `--project-config`.
- The runtime is embedded and extracted to a content-hashed cache so `require` works normally.
