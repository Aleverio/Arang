# Arsitektur Arang

## Tujuan

Arang memisahkan **kernel editor** dari **perilaku editor**. Kernel tidak punya mode, command palette, syntax parser kompleks, atau kebijakan UI. Lua runtime memakai API kernel untuk membangun pengalaman editor.

## Crate

```text
arang-core   -> state/primitif editor, tanpa terminal/lua
arang-lua    -> host mlua, API arang.*, hook, render snapshot
arang-tui    -> input + rendering ratatui/crossterm
arang        -> CLI, embed runtime, wiring
runtime/     -> perilaku default Lua
```

## Data flow

1. TUI membaca event keyboard/paste/resize.
2. `arang-tui` mengubah key menjadi string canonical.
3. `arang-lua::Host::handle_key`:
   - jika prompt aktif, key dikirim ke prompt core;
   - jika tidak, key masuk `Keymaps` (active map);
   - action memanggil command Lua; unhandled key memicu event `key`.
4. Lua memutasi state lewat `arang.*`.
5. Host membandingkan `content_revision`; jika berubah emit `buffer:change`.
6. Host membangun `ViewData`:
   - snapshot buffer/viewport;
   - panggil hook `ui.gutter`, `ui.highlight`, `ui.statusline`, `ui.cmdline`;
   - jalankan overlay.
7. TUI menggambar `ViewData` dengan ratatui.

## Batas kernel

Kernel (`arang-core`) punya:

- `Buffer`: ropey text, cursor, scroll, undo/redo snapshot, filetype detection.
- `Editor`: banyak buffer, active buffer, prompt, selection, options, clipboard, message, revision.
- `Keymaps`: named map, multi-key sequence, pending/replay.
- `StyleSpec`/`Value`: tipe data netral untuk API.

Kernel tidak punya: normal/insert mode, command registry, plugin loader, syntax highlighting, statusline layout.

## Lua host

`Host` memegang `Lua` dan `Rc<Shared>`.

- `Shared` berisi `Editor`, `Keymaps`, ukuran terminal, log path, config/runtime path.
- `api.rs` mendaftarkan namespace `arang.*`.
- `prelude.rs` membuat registry `__arang` untuk hooks, commands, overlays, prompt callbacks.
- `prepare_view` menghindari borrow `RefCell` saat memanggil Lua: snapshot data dulu, lalu panggil hook.

## Runtime default

Default runtime adalah implementasi referensi, bukan bagian kernel. User dapat:

- mengganti seluruh runtime dengan `--runtime`;
- override behavior lewat config/plugin;
- bind key ke fungsi Lua atau command name;
- mengganti hook UI.

## Keamanan/perilaku

- Lua error ditangkap dan dilaporkan sebagai message/log.
- Hook error UI di-throttle per hook name.
- Project config tidak otomatis dimuat kecuali `--project-config`.
- Runtime di-embed dan diekstrak ke cache content-hash agar bisa dipakai oleh `require`.
