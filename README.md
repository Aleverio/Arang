# Arang

Arang adalah terminal text editor berbasis Rust + ratatui dengan kernel yang sengaja kecil. Perilaku editor (mode, keymap, command, UI, syntax highlight, picker) dibuat di Lua melalui API yang bisa diganti atau diperluas.

Binary: `ar` (alias: `arg`, `arang`).

## Filosofi

- **Kernel minimal**: core menyediakan buffer, cursor, undo/redo, key sequence, prompt, selection, option, dan event.
- **Lua-first**: mode normal/insert/visual, command `:`, pencarian, statusline, picker, syntax highlight ada di `runtime/`.
- **Bisa diganti**: user bisa override runtime, bind key sendiri, register command, pasang hook UI, atau menulis plugin.

## Build

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --workspace
cargo test --workspace
```

## Jalankan

```bash
./target/debug/ar
./target/debug/ar file.txt
./target/debug/ar +10 file.txt
./target/debug/ar --check
./target/debug/ar --headless --no-config -c 'arang.editor.message("hi", "info")'
```

Opsi penting:

- `-c, --cmd <LUA>`: jalankan snippet Lua setelah config.
- `--runtime <DIR>`: pakai runtime directory sendiri.
- `--config <FILE>`: pakai init file tertentu.
- `--no-config`: jangan load config user.
- `--project-config`: izinkan load `./.arang/init.lua`.
- `--no-plugins`: jangan auto-load `<config>/plugins/*.lua`.
- `--check`: load runtime/config, laporkan error, exit.
- `--headless`: load tanpa TUI.
- `--init`: buat starter config user.
- `--dump-runtime [DIR]`: tulis runtime embedded ke disk.
- `--update`: cek dan install update terbaru dari GitHub Releases.
- `--check-update`: cek update tanpa install.

## Default runtime

Runtime default ada di `runtime/` dan di-embed ke binary saat build. Saat jalan, runtime diekstrak ke cache (`$XDG_CACHE_HOME/arang/runtime/<hash>`).

Struktur runtime:

- `runtime/init.lua`: entry runtime.
- `runtime/arang/mode.lua`: modal editing, operator, visual, command.
- `runtime/arang/ui.lua`: statusline/cmdline.
- `runtime/arang/syntax.lua`: tokenizer per-line sederhana + rule API.
- `runtime/arang/picker.lua`: file picker overlay.
- `runtime/arang/welcome.lua`: welcome screen.
- `runtime/arang/util.lua`: helper.

## Config user

Default config: `$XDG_CONFIG_HOME/arang/init.lua` (atau `~/.config/arang/init.lua`).

```lua
-- ~/.config/arang/init.lua
arang.editor.option("tab_width", 2)
arang.editor.option("relative_numbers", true)

arang.cmd.register("hello", function()
  arang.editor.message("hello from Lua", "info")
end)
arang.key.bind("normal", "Space h", "hello")
```

Plugin auto-load: `$XDG_CONFIG_HOME/arang/plugins/*.lua`.

## Arsitektur

- `arang-core`: kernel editor (buffer ropey, cursor, scroll, undo/redo, keymap, prompt, selection, option).
- `arang-lua`: host mlua, API `arang.*`, hook/UI render data, load runtime/config/plugin.
- `arang-tui`: input crossterm, render ratatui, event loop.
- `arang`: CLI + embed runtime + binary `ar/arg/arang`.
- `runtime/`: perilaku default Lua.

## Update

Arang bisa update sendiri dari GitHub Releases:

```bash
ar --check-update   # cek apakah ada versi baru
ar --update         # download dan install versi terbaru
# atau
ar update
```

Updater memilih aset yang cocok dengan platform/arsitektur (`x86_64/aarch64`, Linux gnu/musl, macOS Intel/Apple Silicon, Windows MSVC). Untuk rilis otomatis, buat tag `v*` dan push; workflow `.github/workflows/build-release.yml` akan membangun aset.

## Lisensi

Apache-2.0. Lihat [LICENSE](LICENSE).
