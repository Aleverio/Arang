# Portability and resource profiles

**Status:** Phase 5 reference implementation. This document records what is
verified by CI, what is only build-tested, and what remains research.

## Verified targets

The release workflow builds and publishes eight targets on every tagged
release. `SHA256SUMS.txt` is generated in the same run.

| Target | Evidence | Runtime status |
|---|---|---|
| `x86_64-unknown-linux-gnu` | Release asset on every tag | Primary desktop target |
| `aarch64-unknown-linux-gnu` | Release asset on every tag | Build-verified; covers 64-bit Raspberry Pi OS |
| `x86_64-unknown-linux-musl` | Release asset on every tag | Distro-independent static build |
| `aarch64-unknown-linux-musl` | Release asset on every tag | Build-verified; minimal Raspberry Pi images |
| `x86_64-apple-darwin`, `aarch64-apple-darwin` | Release assets | Build-verified; no macOS smoke test in CI |
| `x86_64-pc-windows-msvc`, `aarch64-pc-windows-msvc` | Release assets + installers | Build-verified; no Windows smoke test in CI |

Raspberry Pi boards therefore have a ready-made binary; automated
on-hardware editing smoke tests are still a future addition. Nothing here
claims every board/OS image has been exercised.

## Runtime profiles

A runtime profile is selected with `--profile <name>` or `ARANG_PROFILE`. The
default is `full`, so existing installations are unchanged. The profile is
reported by `ar --check`, and available to Lua as `arang.editor.profile()` and
`arang.module.profile()`.

| Profile | Max buffers | Undo entries | Advisory line bytes | Advisory columns |
|---|---:|---:|---:|---:|
| `full` / `development` | unlimited | unlimited | unlimited | unlimited |
| `minimal` | 16 | 2,000 | 1 MiB | 200 |
| `lightweight` | 8 | 500 | 256 KiB | 120 |
| `embedded` | 2 | 100 | 16 KiB | 40 |

The kernel enforces the buffer count and undo history limit. Line-size and
column limits are advisory metadata for frontends and module authors; no data
is silently truncated. Modules declaring `compatibility.profiles` are rejected
at load time when the active profile is not listed.

## Build profiles

```sh
cargo build --release -p arang
cargo build --profile minimal -p arang
cargo build --profile embedded -p arang
```

`minimal` uses size optimization, fat LTO, a single codegen unit, stripping,
and `panic = "abort"`; `embedded` inherits it with speed-oriented `opt-level`.
These are Cargo profiles, not feature flags: no crate or dependency is removed.
The default `release` profile keeps its current settings.

## Baseline measurements

Reproduce with `cargo run -p arang-core --example text_bench --release`.
The v0.1.20 gate recorded W1 p50 `18.9437 ms` / p95 `19.3796 ms`, W6 p95
`1.5823 ms`, and peak RSS `12.16 MB`. The benchmark measures only the portable
core; startup time, render latency, and extension overhead still need a
host-level harness.

## Embedded feasibility

The `embedded` runtime profile is **not** a `no_std` build. The current
workspace depends on `std`, `ropey`, `mlua` with vendored Lua, `ratatui`, and
`crossterm`, so microcontrollers and bare-metal targets remain out of reach
without a separate subset crate and new dependency decisions. The profile is
useful today on small single-board computers and low-end laptops, where it
bounds editor memory while keeping the complete Lua workflow. A `no_std` text
engine experiment is a proposal, not a planned implementation.
