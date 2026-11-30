# Arang Lua API

This document describes the Lua API exposed by `arang-lua`. The API is intentionally small; editor behavior is built on top of it.

## Conventions

- Lua lines/columns are **1-based**.
- Canonical key strings: `a`, `C-s`, `A-x`, `Esc`, `Enter`, `BSpace`, `Tab`, `S-Tab`, `Del`, `Space`, `Up`, `F1`, etc.
- UI hooks are called during rendering; avoid heavy work inside them.
- Lua errors are reported to log/message; UI hook errors are throttled to avoid spam.

## Stability

`arang.api_version` is currently `1`. Published bindings listed here are
checked by `crates/arang-lua/tests/api_surface.rs`; tiers and the deprecation
policy are in `docs/architecture/api-stability.md`. The `arang.module` and
profile APIs are provisional and may change with a migration note.

## Default runtime shell

The bundled runtime composes its UI entirely from Lua hooks and overlays. The
shell modules are replaceable runtime code, not new API bindings:

- `arang.theme` holds the shared dark palette and style presets.
- `arang.ui` installs the statusline/cmdline hooks.
- `arang.explorer` draws the file tree and owns the `explorer` keymap.
- `arang.shortcuts` draws the key menu and owns the `shortcuts` keymap.
- `arang.welcome` draws the startup dashboard and owns the `dashboard` keymap.

Shell overlays use their own keymaps and do not change the editor mode. User
configs can unbind any of the Ctrl-style defaults or replace the hooks with
their own. See `README.md` for the default key table.

## Namespaces

### `arang`

- `arang.version`: version string.
- `arang.api_version`: integer.
- `arang.config`: `{ dir, file, runtime }`.
- `arang.on(event, fn) -> id`
- `arang.off(id)`
- `arang.emit(event, ...)`

Built-in events: `startup`, `quit`, `key`, `paste`, `command`, `buffer:open`, `buffer:save`, `buffer:close`, `buffer:change`, `mode:change`.

### `arang.editor`

- `quit([code])`
- `message(text, [level])` level: `info|warn|error`
- `clear_message()`
- `redraw()`
- `buffer_count()`
- `profile()` -> active runtime profile name.
- `budget()` -> `{ max_buffers, history_limit, max_line_bytes, max_render_cols }`.
- `option(name[, value])` get/set option; value bool/int/float/string.
- `options()`
- `pending()` pending key sequence.
- `selection()` -> `{ anchor={line,col}, cursor={line,col} } | nil`
- `set_selection(cursor)`
- `clear_selection()`
- `clipboard([text])`
- `cwd()`

Default options: `mode`, `line_numbers`, `relative_numbers`, `tab_width`, `scroll_margin`, `gutter_width`.

### `arang.buffer`

Buffer ids are integers. If `id` is omitted, the active buffer is used.

- `new([opts])` opts: `{ name, lines }`
- `open(path)` opens a path; if it does not exist, creates a buffer associated with that path.
- `save([id|path], [path])` saves the active buffer unless an id is given; `save(nil, path)` also saves the active buffer to `path`.
- `reload([id], [force])` reloads from disk; returns `false` when the buffer is modified and `force` is not true.
- `close([id], [force])`
- `list()` -> list of buffer info tables.
- `info([id])`
- `current()`
- `focus(id)`
- `next()`, `prev()`
- `lines([id])`
- `set_lines([id], text|lines)`
- `line(number[, id])`
- `set_line(number, text[, id])`
- `line_count([id])`
- `text([id])`
- `insert(text[, id])` at active cursor.
- `insert_at(line, col, text[, id])`
- `delete(start_line, start_col, end_line, end_col[, id])` end exclusive.
- `cursor([id])` -> `{line,col}`
- `set_cursor(line, col[, id])`
- `move(dline, dcol[, id])`
- `delete_char([count], [id])`
- `delete_back([count], [id])`
- `delete_line(line[, id])`
- `undo([id])`, `redo([id])`
- `name([id])`, `path([id])`, `modified([id])`
- `filetype([id])`, `set_filetype(ft[, id])`

### `arang.fs`

- `read(path)`
- `write(path, text)`
- `exists(path)`, `is_dir(path)`
- `list(path)` -> `{ {name,path,is_dir}, ... }`
- `walk(root[, opts])` opts: `{ limit, hidden, dirs, all }`
- `cwd()`, `chdir(path)`
- `mkdir(path)`
- `abs(path)`

### `arang.key`

- `bind(map, lhs, rhs[, args])` rhs: command name or function.
- `unbind(map, lhs)`
- `use(map)` set active map.
- `current()`
- `pending()`
- `reset()` clear pending sequence.
- `clear([map])`
- `is_bound(map, lhs)`
- `maps()`

Keys are fed by the host during TUI input; Lua usually only binds them.

### `arang.cmd`

- `register(name, fn)`
- `run(name, ...)`
- `exists(name)`
- `remove(name)`
- `list()`

### `arang.module`

Manifest-backed extension lifecycle (Phase 4). The manifest is a Lua table in
the shape documented in `docs/specifications/module-manifest-v0.md`; the host
validates it and stores state in the portable core registry. Mutating calls
require a trusted owner (host/runtime); discovery calls are always available.

- `schema` — the accepted manifest schema string.
- `load(manifest)` -> owner string; validates the manifest, records the module
  as `loaded`, declares the owner as community, and grants exactly the
  requested capabilities.
- `activate(id, hooks)`, `suspend(id, hooks)`, `resume(id, hooks)`, `unload(id, hooks)`
  — drive the lifecycle. `hooks` is a table of functions keyed by hook name;
  every hook declared in the manifest must be present. Activation runs
  `on_load` once and then `on_activate` under owner `module.<id>`. A failed
  activation rolls back and marks the module `unloaded`. Suspend and unload
  remove commands, string/typed hooks, and overlays owned by the module.
- `cleanup(id)` — remove all owner-tagged resources; returns the removal count.
- `owner(id)`, `state(id)`, `list()`, `profile()` — read-only discovery. `list()`
  returns `{ id, name, kind, state, owner }` entries. A module listing
  `compatibility.profiles` must include the active profile or `load` fails.

Hooks registered during `on_resume` must reinstall anything removed at suspend
time. Keymaps and timers are not yet owner-tagged, so modules should bind
keymaps from `on_activate`/`on_resume` and avoid long-lived background work.

### `arang.ui`

- `statusline(fn|nil)` fn(ctx) -> string or segments.
- `gutter(fn|nil)` fn(line, ctx) -> string.
- `cmdline(fn|nil)` fn(ctx) -> string or segments.
- `highlight(fn|nil)` fn(text, line, filetype, buf_id) -> spans.
- `overlay(fn)` -> id; fn(ctx, draw). draw: `text(x,y,text,style)`, `fill(x,y,w,h,style)`, `box(x,y,w,h,opts)`, `cursor(x,y)`.
- `remove_overlay(id)`
- `prompt(opts)` opts: `{ label, initial, on_submit, on_cancel, on_change }`
- `prompt_info()`
- `cancel_prompt()`
- `size()` -> `{width,height}`
- `redraw()`

Segment: `{ text="...", style={...}, align="left|right" }` or string.
Style: `{ fg="#rrggbb"|name|0..255, bg=..., bold, italic, underline, dim, reverse, strike }`.
Span: `{ start=byte1, stop=byteN, style={...} }` (1-based byte, inclusive).

### `arang.log`

- `info(...)`, `warn(...)`, `error(...)`, `debug(...)`
- `file()` active log path or nil.

## Example

```lua
arang.key.bind("normal", "Space h", function()
  arang.editor.message("hello", "info")
end)

arang.ui.statusline(function(ctx)
  return ctx.name .. " " .. ctx.line .. ":" .. ctx.col
end)

require("arang.syntax").add_rule("lua", "TODO", { fg = "#ff5555", bold = true })
```
