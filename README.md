# Arang

Arang is a modular code editor. The kernel is Rust, the runtime is Lua, and the first interface is a Ratatui terminal UI. Install it and start coding immediately; replace or extend any layer later.

**Arang is a code editor first.** The ecosystem is a possibility created by the architecture, not the product itself.

## What Arang is

- **Editor first**: buffers, cursor, undo/redo, keymaps, prompts, selection, events, and a usable default workflow ship out of the box.
- **Lua-driven**: modes, `:` commands, search, statusline, picker, syntax highlighting, configuration, and plugins live in `runtime/`.
- **Portable core**: `arang-core` has no Lua, Ratatui, or host-specific UI dependency.
- **Replaceable**: override the runtime, bind keys, register commands, install UI hooks, or load manifest-backed modules.
- **Open by design**: official components are references, not mandates. Community runtimes, frontends, registries, and distributions are equally valid.
- **No forced center**: Arang is not an OS, not a package manager, and not a universal framework.
- **Proven, not claimed**: component reuse is backed by tests and benchmarks, not architecture diagrams.

## Philosophy

- **Freedom by Architecture** — Arang provides the foundation; users decide how to use it.
- **Maximum Capability, Minimum Default** — the editor can do a lot without enabling everything by default.
- **Community Determines Possibilities** — implementations may come from the project or from anyone else.
- **Build an Editor. Architect an Ecosystem.** — the product is a working editor; the architecture leaves room for more.

## Current status

Roadmap phases 0–6 are implemented in this repository: architecture audit, kernel foundation, runtime integration, usable editor, developer ecosystem, portability, and stabilization. The latest release is `v0.1.22`. Run `bash scripts/stability-check.sh` for the full gate: formatting, workspace tests, benchmark, and whitespace.

## Build and run

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --workspace
cargo test --workspace

./target/debug/ar
./target/debug/ar file.txt
./target/debug/ar +10 file.txt
./target/debug/ar --check
./target/debug/ar --headless --no-config -c 'arang.editor.message("hi", "info")'
```

Binaries: `ar` (aliases `arg` and `arang`). All three run the same code.

Options:

- `-c, --cmd <LUA>` — run a Lua snippet after config, before opening files.
- `--runtime <DIR>` — use a custom runtime instead of the embedded one.
- `--config <FILE>` — use a specific init file.
- `--no-config`, `--project-config`, `--no-plugins` — control what loads at startup.
- `--check` — load runtime and config, report errors, exit.
- `--profile <NAME>` — `full` (default), `minimal`, `lightweight`, `embedded`, or `development`; `ARANG_PROFILE` is used when the flag is absent.
- `--headless` — load everything without starting the TUI.
- `--init` — create a starter user config.
- `--dump-runtime [DIR]` — write the embedded runtime to disk.
- `--update`, `--check-update` — install or check the latest GitHub Release.

## Runtime and config

The default runtime is embedded into the binary and extracted to `$XDG_CACHE_HOME/arang/runtime/<hash>` at startup.

- `runtime/init.lua` — entry point.
- `runtime/arang/mode.lua` — modal editing, operators, visual mode, commands.
- `runtime/arang/ui.lua` — informative statusline and cmdline.
- `runtime/arang/theme.lua` — shared dark, cool monochrome palette.
- `runtime/arang/syntax.lua` — per-line tokenizer and rule API.
- `runtime/arang/picker.lua` — file picker overlay.
- `runtime/arang/explorer.lua` — file tree sidebar overlay.
- `runtime/arang/shortcuts.lua` — discoverable shortcut menu.
- `runtime/arang/welcome.lua` — startup dashboard.
- `runtime/arang/util.lua` — UTF-8-safe string helpers.

User config: `$XDG_CONFIG_HOME/arang/init.lua` (or `~/.config/arang/init.lua`).

```lua
arang.editor.option("tab_width", 2)
arang.editor.option("relative_numbers", true)

arang.cmd.register("hello", function()
  arang.editor.message("hello from Lua", "info")
end)
arang.key.bind("normal", "Space h", "hello")
```

Plugins auto-load from `$XDG_CONFIG_HOME/arang/plugins/*.lua`.

## Default UI

The default runtime ships a compact Lua shell. All of it is replaceable from user config.

- **Dashboard** — shown for an empty scratch buffer; number keys or `Enter` pick an action, `Esc` dismisses it.
- **File explorer** — `C-b` toggles the tree sidebar; `Up`/`Down` move, `Enter` expands a directory or opens a file, `Left` goes to the parent, `.` toggles dotfiles, `r` reloads.
- **Shortcut menu** — `C-k` or `F1` opens a scrollable list of the main bindings; `Up`/`Down` move and `Enter` runs the selected command.
- **Status line** — shows the active shell mode, buffer name, dirty flag, pending operator, buffer index, position, filetype, and a shortcut hint.

Common Ctrl-style bindings:

| Key | Action |
| --- | --- |
| `C-s` | Save the active buffer |
| `C-o` / `C-p` | Open the file picker |
| `C-f` | Find text |
| `C-g` | Go to a line |
| `C-n` / `C-w` | New / close buffer |
| `C-z` / `C-y` | Undo / redo |
| `C-b` | Toggle the file explorer |
| `C-k` / `F1` | Open the shortcut menu |
| `C-q` | Quit |

Vim-style bindings remain available. Run `:help` for the full summary.

## File workflow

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

Run `:help` inside Arang for the full key and command summary.

## Extensions

- `arang.module` loads manifest-backed modules and drives `load → activate → suspend → resume → unload`. Capabilities are granted only when requested. Legacy `plugins/*.lua` files keep working.
- Manifest format and limits: `docs/specifications/module-manifest-v0.md`.
- Lua API: `docs/API.md`. API tiers and deprecation policy: `docs/architecture/api-stability.md`.
- Runtime and build profiles: `docs/architecture/portability-and-profiles.md`.

## Architecture

- `arang-core` — portable kernel: text engine, buffers, cursor, undo/redo, keymaps, events, commands, module and profile contracts.
- `arang-platform` — filesystem, clock, input, and terminal adapters.
- `arang-lua` — Lua host, `arang.*` API, hooks, render data, runtime/config/plugin loading.
- `arang-tui` — Ratatui rendering, crossterm input, event loop.
- `arang` — CLI, embedded runtime, `ar/arg/arang` binaries, self-update.
- `runtime/` — default Lua behavior.

See `docs/architecture/adr-0001-layer-boundaries.md` for the layer boundary decision.

## License

Apache-2.0. See [LICENSE](LICENSE).
