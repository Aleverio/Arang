# Arang

Arang is a terminal text editor with a small Rust kernel and a Lua-driven runtime. Modes, keymaps, commands, UI, syntax highlighting, and extensions live in replaceable Lua, so the editor can be reshaped without changing the core.

Binaries: `ar` (aliases: `arg`, `arang`).

## Philosophy

- **Minimal kernel**: the core provides buffers, cursor, undo/redo, key sequences, prompts, selection, options, and events.
- **Lua-first**: normal/insert/visual mode, `:` commands, search, statusline, picker, and syntax highlighting are implemented in `runtime/`.
- **Replaceable**: users can override the runtime, bind their own keys, register commands, install UI hooks, or write plugins.

## Build

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --workspace
cargo test --workspace
```

## Run

```bash
./target/debug/ar
./target/debug/ar file.txt
./target/debug/ar +10 file.txt
./target/debug/ar --check
./target/debug/ar --headless --no-config -c 'arang.editor.message("hi", "info")'
```

Important options:

- `-c, --cmd <LUA>`: run a Lua snippet after config, before opening files.
- `--runtime <DIR>`: use a custom runtime directory instead of the embedded one.
- `--config <FILE>`: use a specific init file.
- `--no-config`: do not load user config.
- `--project-config`: allow loading `./.arang/init.lua`.
- `--no-plugins`: do not auto-load `<config>/plugins/*.lua`.
- `--check`: load runtime/config, report errors, then exit.
- `--profile <NAME>`: select `full` (default), `minimal`, `lightweight`, `embedded`, or `development`; `ARANG_PROFILE` is used when the flag is absent.
- `--headless`: load everything without starting the TUI.
- `--init`: create a starter user config.
- `--dump-runtime [DIR]`: write the embedded runtime to disk.
- `--update`: check and install the latest release from GitHub Releases.
- `--check-update`: check for updates without installing.

## Default runtime

The default runtime lives in `runtime/` and is embedded into the binary at build time. At startup, it is extracted to a content-hashed cache directory (`$XDG_CACHE_HOME/arang/runtime/<hash>`).

Runtime structure:

- `runtime/init.lua`: runtime entry point.
- `runtime/arang/mode.lua`: modal editing, operators, visual mode, commands.
- `runtime/arang/ui.lua`: statusline/cmdline.
- `runtime/arang/syntax.lua`: simple per-line tokenizer + rule API.
- `runtime/arang/picker.lua`: file picker overlay.
- `runtime/arang/welcome.lua`: welcome screen.
- `runtime/arang/util.lua`: helpers.

## User config

Default config: `$XDG_CONFIG_HOME/arang/init.lua` (or `~/.config/arang/init.lua`).

```lua
-- ~/.config/arang/init.lua
arang.editor.option("tab_width", 2)
arang.editor.option("relative_numbers", true)

arang.cmd.register("hello", function()
  arang.editor.message("hello from Lua", "info")
end)
arang.key.bind("normal", "Space h", "hello")
```

Plugins are auto-loaded from `$XDG_CONFIG_HOME/arang/plugins/*.lua`.

## File workflow

The default runtime exposes the usual editor commands through `:`:

```text
:e <path>       open a file (new files are created on save)
:w [path]       save the active buffer, optionally to a new path
:saveas         prompt for a new path and save there
:reload[!]      reload from disk; ! discards unsaved changes
:ls             list buffers with the active marker and dirty flag
:bn / :bp       next / previous buffer
:bd[!]          close a buffer; ! discards unsaved changes
:wa             save all modified buffers that have a path
:q[!] / :qa[!]  quit; ! discards unsaved changes
```

Run `:help` inside Arang for the key and command summary.

## Developer ecosystem

Extensions can be described with the interoperable `arang-module.toml` manifest
(`docs/specifications/module-manifest-v0.md`). The host validates the manifest,
grants only requested capabilities, and drives the lifecycle through
`arang.module.load/activate/suspend/resume/unload`. Old `plugins/*.lua` files
without a manifest keep loading through the legacy path. See `docs/API.md` for
the `arang.module` API.

## Update

Arang can update itself from GitHub Releases:

```bash
ar --check-update   # check whether a new version is available
ar --update         # download and install the latest version
# or
ar update
```

The updater selects the asset matching the current platform/architecture (`x86_64/aarch64`, Linux gnu/musl, macOS Intel/Apple Silicon, Windows MSVC). Pushing a new `version` in `Cargo.toml` to `main` automatically creates the matching `vX.Y.Z` tag after tests pass, then builds all bundles and publishes a GitHub Release in the same workflow run; manual `v*` tags are still supported. Humans only need to inspect the workflow if a job fails.

## Architecture

- `arang-core`: editor kernel (ropey buffers, cursor, scroll, undo/redo, keymaps, prompts, selection, options).
- `arang-lua`: mlua host, `arang.*` API, hooks/UI render data, runtime/config/plugin loading.
- `arang-tui`: crossterm input, ratatui rendering, event loop.
- `arang`: CLI + embedded runtime + `ar/arg/arang` binaries.
- `runtime/`: default Lua behavior.

Build and runtime profiles are documented in
`docs/architecture/portability-and-profiles.md`. API tiers are defined in
`docs/architecture/api-stability.md`; run `bash scripts/stability-check.sh` for
the full release gate (formatting, tests, benchmark, whitespace).

## License

Apache-2.0. See [LICENSE](LICENSE).
