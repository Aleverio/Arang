# Review Phase 0 — Arang v0.2

Status: **Phase 0 selesai** — architecture audit + technical feasibility validation.  
Tidak ada kode Rust/Lua yang diubah. Tidak ada commit/push/merge.

Dokumen ini ditulis orchestrator setelah 10 agent `omp` mengerjakan task A1–A10 di worktree terpisah, lalu hasilnya diintegrasikan ke sini.

## 1. Ringkasan eksekutif

- Pemisahan **crate** sudah benar: `arang-core` bebas `ratatui`, `crossterm`, dan `mlua`.
- Pemisahan **kontrak** belum benar: `ViewData`/`DrawOp`/`Segment` masih dimiliki `arang-lua`, dan TUI memanggil `Host::prepare_view()` langsung.
- `arang-core` masih bergantung pada `std::fs`, `std::env`, `std::time::Instant`, `std::io::Error`, `std::path`, dan `HashMap`. Jadi **belum feasible** untuk `no_std`.
- `ropey` 1.6.1 **bukan** `no_std`/`alloc-only`. `unicode-width` 0.2.0 sudah aman.
- Undo/redo masih bermasalah: `set_line` butuh dua undo step, snapshot `Rope` di-clone tiap edit, coalescing memakai `Instant::now()` yang non-deterministik, history 500 memakai `Vec::remove(0)`.
- Ekstensi saat ini punya **error containment**, bukan **security containment**. `arang.fs` tanpa batas path, `:lua`/`:source` eksekusi arbitrer, `__arang` global tanpa owner.
- Belum ada typed event, command descriptor, job/cancellation, workspace multi-root, module manifest, benchmark, property/fuzz/regression harness.
- Baseline test: **32 test lolos**, `cargo fmt --all --check` bersih. Belum ada benchmark sama sekali.

## 2. Dokumen yang dihasilkan

### Arsitektur (`docs/architecture/`)

| File | Dari | Isi |
|---|---|---|
| `adr-0001-layer-boundaries.md` | A1 | Kontrak 5 layer, pemetaan 4 crate, rekomendasi maks. 3 crate baru Phase 1, checklist 10 acceptance criteria |
| `feasibility-no-std.md` | A2 | Inventory `std` di core, verifikasi `ropey`/`unicode-width`, trait PAL minimal, matriks profil build |
| `security-extension-isolation.md` | A3 | Threat model plugin, capability default deny, lifecycle modul, perbandingan Lua sandbox vs process vs WASM |
| `text-engine-benchmark-spec.md` | A4 | 7 workload, metrik, baseline Rope, kontrak `TextEngine`, kriteria keputusan |
| `transaction-history-contract.md` | A5 | `Operation`/`Transaction`/`Commit`/`History`/`Snapshot`/`Clock`, alur `set_line` atomik, API Lua `arang.buffer.transaction(fn)` |
| `event-command-contract.md` | A6 | Typed event, subscription ber-owner, `CommandDescriptor`, hubungan dengan A3/A9 |
| `job-workspace-contract.md` | A7 | Job spawn/status/cancel/scheduling, workspace multi-root, jalur migrasi dari inline ke thread |
| `interface-contract.md` | A8 (+ perapian) | Render contract netral, `RenderFrontend` trait, peta pipeline input→render, rencana golden snapshot |
| `testing-regression-strategy.md` | A10 | Inventory 32 test, gap analysis, recorded key-sequence harness, urutan test Phase 1 |

### Spesifikasi (`docs/specifications/`)

| File | Dari | Isi |
|---|---|---|
| `module-manifest-v0.md` | A9 (+ perapian) | Manifest TOML `arang-module.toml`, field wajib, dua contoh, lifecycle, capability selaras A3 |
| `compatibility-policy.md` | A9 (+ perapian) | Kebijakan `Redesign`, contract ID + rentang host, migrasi `v0`, interoperabilitas tanpa package manager wajib |

Laporan mentah 10 agent + 2 agent perapian tidak dimasukkan ke repo; tersimpan di `/tmp/opencode/arang-orchestration/reports/` dan `/tmp/opencode/arang-orchestration/logs/`.

## 3. Keputusan yang disepakati Phase 0

1. **Kontrak dulu, crate kemudian.** Jangan membuat 21 crate sekaligus. Crate baru hanya jika batas tanggung jawab jelas dan memberi manfaat nyata.
2. **Render contract pindah ke `arang-core`.** Pilihan default: modul `arang-core::view` dulu; pecah ke `arang-render` hanya jikaukup kompleks. `arang-lua` boleh re-export untuk kompatibilitas.
3. **PAL dipisahkan.** FS, clock, terminal/input, dan resource harus keluar dari `arang-core` lewat trait adapter.
4. **History memakai inverse operation, bukan clone `Rope` penuh.** Snapshot hanya untuk baseline/checkpoint. Clock disuntikkan supaya deterministik.
5. **`set_line` = satu transaksi.** Perubahan ini disengaja dan perlu dicatat sebagai perubahan perilaku undo saat implementasi.
6. **Capability default deny untuk plugin komunitas.** Nama capability mengikuti A3; manifest A9 sudah diselaraskan.
7. **`api_version = 1` bukan kontrak stabil.** Pakai `contract = "lua-api-v0"` + rentang host, selaras dengan strategi Redesign.
8. **Phase 1 hanya menargetkan profil `std`**: Full, Minimal, Lightweight, Development. Embedded/`no_std` tetap riset terpisah.
9. **Belum ada keputusan final Rope vs Piece Table.** Harus menunggu benchmark A4.
10. **Tidak ada package manager wajib.** Spesifikasi boleh punya implementasi alternatif.

## 4. Urutan Phase 1 yang disarankan

1. Perkenalkan kontrak render netral di `arang-core` (`view` module) + re-export di `arang-lua`.
2. Ekstrak PAL minimal (`Fs`, `Clock`, `Input`/`Terminal`, `Resource`) ke satu crate adapter; hapus `std::fs`/`std::env`/`Instant` langsung dari core.
3. Implementasikan `Operation`/`Transaction`/`History` dengan clock injectable; ubah `set_line` jadi satu commit.
4. Tambahkan typed event + command descriptor di kontrak yang sama; jangan ubah API Lua lama secara destruktif.
5. Terapkan capability check default deny di API Rust; tambahkan owner dan cleanup unload.
6. Bangun benchmark text engine + property/regression harness; **setelah itu** putuskan Rope vs Piece Table.
7. Komponen opsional menyusul: search/file-explorer/themes dulu, lalu LSP/tree-sitter/terminal/git/debug/completion di belakang feature flag.

Perkiraan pertumbuhan crate: 4 → 6–8 secara terarah, bukan 21 sekaligus.

## 5. Risiko & yang belum selesai

- `save()` masih mengubah `rope` secara senyap tanpa history/version bump (`buffer.rs:378-384`) — perlu keputusan: normalisasi di writer atau `CommitKind::Programmatic`.
- `editor.cwd` dan `arang.fs.cwd`/`chdir` bisa divergen; migrasi ke `Workspace.resolve` harus diwaspadai.
- Manifest/capability baru hanya metadata; enforcement belum ada.
- `package.path` masih luas; `require` per-plugin belum dibatasi.
- Process/WASM isolation masih riset Phase 2+.
- Test file memakai temp path berbasis PID (`runtime.rs:135-174`), berisiko bentrok saat paralel.
- Belum ada golden snapshot render, property test, fuzz, benchmark, runtime-compat, platform-specific, atau failure-recovery test.

## 6. Status repo

- Workspace: 4 crate asli, belum ada crate baru.
- Perubahan di working tree: hanya dokumen Phase 0 ini + `plugins/kit.lua` yang memang sudah untracked sebelumnya.
- Branch: `main` @ `722bed9`.
- Commit/push/merge/tag/PR: **tidak dilakukan**.

## 7. Langkah berikutnya

Minta keputusan orchestrator/user sebelum Phase 1 dimulai:
- setujui urutan Phase 1 di atas;
- tentukan apakah `plugins/kit.lua` ikut di-commit bareng dokumen Phase 0 atau terpisah;
- tentukan apakah laporan mentah Phase 0 perlu ikut disimpan di repo.
