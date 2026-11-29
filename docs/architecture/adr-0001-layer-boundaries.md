# ADR-0001 — Layer Boundaries (Arang Phase 0)

## Status
Accepted (draft review).

## Konteks
Sebelum membuat crate baru, perlu menegaskan batas layer agar tidak terjadi ketergantungan silang dan Ratatui/Lua bocor ke kernel. Audit dilakukan pada worktree Phase 0.

## Bukti: `arang-core` bebas dari `ratatui`, `crossterm`, `mlua`
- Pencarian `grep -rn "ratatui|crossterm|mlua" crates/arang-core/` → **0 hasil**.
- `crates/arang-core/Cargo.toml` dependencies hanya `ropey` dan `unicode-width`.
- `crates/arang-lua/Cargo.toml` bergantung `arang-core` + `mlua`; `crates/arang-tui/Cargo.toml` bergantung `arang-core` + `arang-lua` + `ratatui` + `crossterm`.

## Kontrak 5 layer (kontrak, belum wajib jadi crate)
1. **Kernel** — logika inti editor: buffer, cursor, selection, keymap, history, transaction, event contract, command action. Bebas dari UI/runtime/FS langsung.
2. **Platform Abstraction (PAL)** — abstraksi FS, clock, terminal/input, threading, resource. Kernel bergantung pada trait PAL, bukan implementasi OS.
3. **Runtime** — Lua (dan alternatif via kontrak) untuk perilaku: mode, keymap, command, plugin, config. Bergantung pada Kernel + PAL, tidak sebaliknya.
4. **Component** — LSP, Tree-sitter, search, file explorer, git, dll. Opsional, dimuat sesuai kebutuhan, tidak wajib default.
5. **Interface** — frontend render/input: Ratatui pertama, GUI/remote/embedded kemungkinan. Bergantung pada kontrak render netral.

## Pemetaan 4 crate sekarang ke layer
| Crate | Layer utama | Catatan |
|---|---|---|
| `arang-core` | Kernel | Bebas ratatui/crossterm/mlua; mengandung FS? audit A2. |
| `arang-lua` | Runtime | Memiliki `ViewData`/`DrawOp`/`Segment` (render.rs) → coupling ke Interface. |
| `arang-tui` | Interface | Memanggil `Host::prepare_view` langsung. |
| `arang` (bin) | Composition root | Menyusun core+lua+tui. |

## Risiko coupling yang tercatat
- Kontrak render `ViewData` masih dimiliki `arang-lua` (`crates/arang-lua/src/render.rs:47-109`).
- TUI memanggil `Host::prepare_view` langsung (`crates/arang-tui/src/app.rs:55-59`).
- Akibat: frontend tidak bisa diganti tanpa menyentuh crate Lua; kontrak render tidak netral.

## Rekomendasi crate baru Phase 1 (maks. 3)
1. `arang-render` (atau modul `arang-core::view`): pindahkan `ViewData`/`DrawOp`/`Segment` ke kontrak netral di luar Lua. Prioritas tinggi karena memutus coupling Interface↔Runtime.
2. `arang-pal`: trait PAL minimal (fs, clock, terminal/input, resource) agar `arang-core` tetap bebas FS langsung.
3. `arang-event` (opsional, bisa ditunda): typed event + subscription lifecycle. Boleh digabung ke core bila batas belum jelas.

Tidak membuat 21 crate sekaligus; crate baru hanya bila batas tanggung jawab jelas dan memberi manfaat nyata.

## Checklist verifikasi 10 acceptance criteria PRD
1. Editor dapat dipasang dan langsung digunakan → smoke run binary `ar` + test build.
2. Kernel punya pemisahan tanggung jawab jelas → ADR ini + dependency graph Cargo.
3. Text engine lulus pengujian integritas → suite test buffer (lihat A4/A10).
4. Undo/redo konsisten → property test (A5/A10).
5. Lua mengendalikan perilaku lewat API → integration test runtime (11 test).
6. Ratatui bukan ketergantungan seluruh kernel → `arang-core` Cargo.toml tidak memuat ratatui.
7. Komponen opsional tidak wajib dimuat → build profile / feature flags (A2/A7).
8. Arsitektur memungkinkan ekstensi → manifest + capability (A3/A9).
9. Spesifikasi interoperabilitas terdokumentasi → `docs/specifications/*` (A9).
10. Performa terukur via benchmark reproducible → spec A4 + bench harness A10.