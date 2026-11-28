# Arang Lua API

Dokumen ini mendeskripsikan API yang diekspos ke Lua oleh `arang-lua`. API ini stabil sebatas v0.1 dan sengaja kecil; perilaku editor dibangun di atasnya.

## Konvensi

- Baris/kolom di Lua **1-based**.
- Key string canonical: `a`, `C-s`, `A-x`, `Esc`, `Enter`, `BSpace`, `Tab`, `S-Tab`, `Del`, `Space`, `Up`, `F1`, dst.
- Hook UI dipanggil saat render; jangan lakukan kerja berat.
- Error Lua dilaporkan ke log/message; hook error di-throttle agar tidak spam.

## Namespace

### `arang`

- `arang.version`: versi string.
- `arang.api_version`: integer.
- `arang.config`: `{ dir, file, runtime }`.
- `arang.on(event, fn) -> id`
- `arang.off(id)`
- `arang.emit(event, ...)`

Event bawaan: `startup`, `quit`, `key`, `paste`, `command`, `buffer:open`, `buffer:save`, `buffer:close`, `buffer:change`, `mode:change`.

### `arang.editor`

- `quit([code])`
- `message(text, [level])` level: `info|warn|error`
- `clear_message()`
- `redraw()`
- `buffer_count()`
- `option(name[, value])` get/set option; value bool/int/float/string.
- `options()`
- `pending()` pending key sequence.
- `selection()` -> `{ anchor={line,col}, cursor={line,col} } | nil`
- `set_selection(cursor)`
- `clear_selection()`
- `clipboard([text])`
- `cwd()`

Option default: `mode`, `line_numbers`, `relative_numbers`, `tab_width`, `scroll_margin`, `gutter_width`.

### `arang.buffer`

Buffer id adalah integer. Jika `id` diabaikan, pakai buffer aktif.

- `new([opts])` opts: `{ name, lines }`
- `open(path)` membuka path; jika belum ada, membuat buffer baru yang terasosiasi ke path.
- `save([id|path], [path])`
- `close([id], [force])`
- `list()` -> list info buffer.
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
- `insert(text[, id])` di cursor aktif.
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

- `bind(map, lhs, rhs[, args])` rhs: command name atau function.
- `unbind(map, lhs)`
- `use(map)` set active map.
- `current()`
- `pending()`
- `reset()` clear pending sequence.
- `clear([map])`
- `is_bound(map, lhs)`
- `maps()`

`feed` key dilakukan host saat input TUI; Lua biasanya hanya bind.

### `arang.cmd`

- `register(name, fn)`
- `run(name, ...)`
- `exists(name)`
- `remove(name)`
- `list()`

### `arang.ui`

- `statusline(fn|nil)` fn(ctx) -> string atau segments.
- `gutter(fn|nil)` fn(line, ctx) -> string.
- `cmdline(fn|nil)` fn(ctx) -> string atau segments.
- `highlight(fn|nil)` fn(text, line, filetype, buf_id) -> spans.
- `overlay(fn)` -> id; fn(ctx, draw). draw: `text(x,y,text,style)`, `fill(x,y,w,h,style)`, `box(x,y,w,h,opts)`, `cursor(x,y)`.
- `remove_overlay(id)`
- `prompt(opts)` opts: `{ label, initial, on_submit, on_cancel, on_change }`
- `prompt_info()`
- `cancel_prompt()`
- `size()` -> `{width,height}`
- `redraw()`

Segment: `{ text="...", style={...}, align="left|right" }` atau string.
Style: `{ fg="#rrggbb"|name|0..255, bg=..., bold, italic, underline, dim, reverse, strike }`.
Span: `{ start=byte1, stop=byteN, style={...} }` (1-based byte, inclusive).

### `arang.log`

- `info(...)`, `warn(...)`, `error(...)`, `debug(...)`
- `file()` path log aktif atau nil.

## Contoh

```lua
arang.key.bind("normal", "Space h", function()
  arang.editor.message("hello", "info")
end)

arang.ui.statusline(function(ctx)
  return ctx.name .. " " .. ctx.line .. ":" .. ctx.col
end)

require("arang.syntax").add_rule("lua", "TODO", { fg = "#ff5555", bold = true })
```
