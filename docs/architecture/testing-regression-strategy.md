# Strategi Pengujian & Regresi Arang

Versi: 0.1 (fase 0 — audit, belum diimplementasikan)
Target: Parallel Rewrite sesuai PRD v0.2, Phase 0.

Dokumen ini adalah strategi, bukan implementasi. Semua path merujuk pada worktree `wt/a10`.

---

## 1. Ringkasan

Saat ini Arang punya **32 test** yang semuanya unit/integrasi kecil, tanpa property-based test, fuzz, golden snapshot, pengujian performa, runtime-compat, platform-specific, atau failure-recovery. CI hanya menjalankan `cargo fmt --check` + `cargo test --workspace` di Linux GNU, dengan matrix build release untuk GNU/musl, macOS, Windows.

Strategi fase ini: **jangan tambah dependency baru**, gunakan std + crate yang sudah ada (`ropey`, `unicode-width`, `mlua`, `ratatui`, `crossterm`). Urutan prioritas: (1) tes inti tekst/history deterministik, (2) recorded key-sequence regression harness, (3) golden render + key-translation, lalu baru property/fuzz/perf di Phase 1 nanti.

---

## 2. Inventory test saat ini

Total: **32 test**, 0 gagal, semua di worktree ini.

| Crate / file | Jumlah | Jenis | Cakupan |
|---|---:|---|---|
| `crates/arang-core/src/buffer.rs` | 7 | unit | insert/delete cursor, undo coalescing, undo/redo roundtrip, trailing newline, delete last line, filetype/display name |
| `crates/arang-core/src/editor.rs` | 3 | unit | buka/fokus/tutup buffer, editing prompt, normalisasi seleksi |
| `crates/arang-core/src/keymap.rs` | 6 | unit | single key, pending panjang sequence, replay binding lebih pendek, unhandled, Esc, ganti peta |
| `crates/arang-core/src/style.rs` | 1 | unit | style |
| `crates/arang-core/src/util.rs` | 2 | unit | display column, lebar nomor baris |
| **`crates/arang-core` total** | **19** | | |
| `crates/arang-lua/tests/runtime.rs` | 11 | integrasi runtime | load runtime, edit teks, enter/backspace, delete+paste, operator-motion, repeat motion, visual delete, undo, search prompt, write file, load config (`:47-174`) |
| `crates/arang-tui/src/input.rs` | 1 | unit | pemetaan nama tombol kanan |
| `crates/arang/src/update.rs` | 1 | unit | deteksi target platform self-update (`detect_target`) |
| **Total** | **32** | | |

Catatan penting dari audit kode:

- `buffer.rs:3-5` pakai `std::fs`, `std::path`, `std::time` langsung — inti kernel already tergantung std, bukan `no_std` bebas.
- `buffer.rs:48-49`: `HISTORY_LIMIT = 500`, `COALESCE = 400ms` via `Instant::now()` — **non-deterministik** (tergantung waktu nyata), buruk untuk regresi replay.
- `buffer.rs:96-105` (`from_file`) dan `buffer.rs:373-390` (`save`) pakai filesystem langsung.
- `buffer.rs:109-127`: `text()`/`line()` mengkonversi seluruh rope ke `String` — mahal untuk file besar.
- `buffer.rs:267-292`: snapshot kloning seluruh Rope per edit, `undo.remove(0)` adalah O(n).
- `editor.rs:4`, `:60`: `HashMap` + `std::env::current_dir()`; satu `cwd: PathBuf` (`editor.rs:54`) — tidak ada multi-root workspace.
- `editor.rs:386-396`: `set_line` = delete + insert, dua riwayat terpisah, bukan satu transaksi atomik.
- `error.rs:6`, `:46-50`: tipe error `arang_core::Error` sudah ada (`Io`, `Message`, `Invalid`, `NotFound`), baru-baru ini API publik harus mengembalikan ini atau error type sendiri yang jelas.
- `keymap.rs:9-42`, `:132-171`: core hanya tahu `Action{name, args}`; registry command sepenuhnya di Lua (`prelude.rs:40-51`, `api.rs:977-1044`).
- Event masih string Lua (`arang.on/off/emit`, `api.rs:27-48`; host emit `buffer:change`, `host.rs:411-418`; ID subscription global Lua, `prelude.rs:53-83`).
- `runtime.rs:135-174` (`command_prompt_writes_file`, `config_file_is_loaded`) pakai `std::env::temp_dir().join(format!("arang-...-{}", std::process::id()))` — path berbasis PID bentrok saat tes dijalankan paralel di satu mesin.

---

## 3. CI saat ini

Dari `.github/workflows/build-release.yml`:

- `test` job (ubuntu-latest): `cargo fmt --all --check` (baris 33), `cargo test --workspace` (baris 36), Rust stable + rustfmt, cache Swatinem/rust-cache (baris 17-36).
- `build` job: matrix release build `-p arang` untuk 8 target: Linux GNU x86_64/aarch64, Linux musl x86_64/aarch64, macOS Intel/Apple Silicon, Windows x64/ARM64 (baris 38-80). Tidak ada tes di matrix build — hanya build release.
- Tidak ada tes clang/musl unit test, tidak ada tes paralel dengan `--test-threads`, tidak ada bench.

---

## 4. Yang belum ada (gap)

Daftar ini menjadi backlog tes fase 1:

1. Property-based test (mis. undo/redo harus kembali ke teks asli setelah sejumlah operasi acak terbalik).
2. Fuzz (input kunci acak tidak boleh panic kernel/host).
3. Regression golden snapshot (render `ViewData` dibandingkan file golden; deteksi regresi visual).
4. Pengujian performa/benchmark (latensi edit, memori puncak, undo/redo, buka file besar) — spesifikasi di A4.
5. Runtime-compat test (beberapa versi Lua/runtime, API stabil).
6. Platform-specific test (musl, path case-insensitif Windows, `no_std` subset).
7. Failure-recovery test (gagal muat plugin, rusak config, kesalahan hook tidak mati-kan editor).
8. Recorded key-sequence regression harness (detail di bagian 5).

---

## 5. Usulan: recorded key-sequence regression harness

Masalah: `runtime.rs:135-174` menulis ke temp dir berbasis PID, bentrok saat paralel.

Desain harness (tanpa dependency baru):

- `tests/regression/recorded.rs`: daftar skenario, masing-masing berisi urutan kunci kanan (mis. `["i", "h", "e", "l", "l", "o", "Esc", ":w", " ", "path", "Enter"]`) dan hasil yang diharapkan (isi buffer, pesan, berkas pada disk).
- Setiap skenario pakai **temp dir unik per skenario** (nama dari hash skenario + index, bukan PID), dibersihkan setelah selesai. Tidak ada dua tes yang menulis ke berkas yang sama → aman untuk `--test-threads` multi.
- Driver: `Host::new` → `HostOptions` dengan `runtime_dir` ke `runtime/`, `config_file = None`, `plugin_dir = None`, `log_path = None`; lalu `host.handle_key` untuk setiap kunci; assert hasil.
- Rekam: variabel lingkungan `ARANG_RECORD=1` menyimpan hasil aktual ke file golden (digunakan saat sengaja mengubah perilaku, dengan review).
- Skema file: `tests/regression/scenarios/*.json` atau Rust module statis; mulai dengan Rust statis agar tidak butuh parser JSON baru.

Cakupan awal: mengetik teks, undo/redo, simpan bukas file, prompt cari, ganti mode, command `:w`, berkas yang tidak ada.

Kesederhanaan diutamakan: harness ini bisa diturunkan dari `runtime.rs` yang sudah ada tanpa mengubah perilaku editor.

---

## 6. Checklist: 10 acceptance criteria PRD → test/benchmark

| # | Acceptance criteria (PRD §18) | Test/benchmark yang membuktikan |
|---|---|---|
| 1 | Editor dapat dipasang dan langsung digunakan | `cargo test --workspace` lolos; runtime dimuat tanpa error (`runtime_loads_cleanly`, `:47-56`) |
| 2 | Kernel punya pemisahan tanggung jawab jelas | `arang-core` bebas ratatui/crossterm/mlua (lihat A1); tes kernel tidak perlu terminal |
| 3 | Text engine lulus pengujian integritas | tes buffer (insert/delete/cursor/line), tes undo/redo roundtrip |
| 4 | Undo/redo konsisten | tes undo/redo, tes coalescing, property-based undo ke keadaan awal |
| 5 | Lua mengendalikan perilaku editor lewat API | 11 tes runtime (`arang.edit`, `arang.buffer.*`, `arang.cmd`, `arang.fs`) |
| 6 | Ratatui bukan ketergantungan seluruh kernel | tes `arang-core` tanpa fitur TUI; golden render di lapisan TPI saja |
| 7 | Komponen opsional tidak wajib dimuat | tes host dengan `plugin_dir = None`, config kosong tidak panic |
| 8 | Arsitektur memungkinkan ekstensi | tes register/hook/overlay lewat Lua API, unload membersihkan hook |
| 9 | Spesifikasi interoperabilitas terdokumentasi | dokumen ini + manifest spec (A9) tersedia dan direview |
| 10 | Performa terukur via benchmark reproducible | spesifikasi benchmark A4 (Rope vs Piece Table), ukur p50/p95, memori |

---

## 7. Rekomendasi urutan penambahan test Phase 1 (tanpa install dependency baru)

Urutan dipilih agar setiap langkah bisa diverifikasi dengan `cargo test --workspace` saja:

1. **Perbaiki determinisme tes yang ada**: ganti pemaksaan waktu di coalescing history (`buffer.rs:48-49`, `:275-292`) dengan clock yang bisa diinjeksikan/dipalsukan, agar tes undo/redo bisa di-replay detik-detik yang sama. Ini tidak merusak perilaku, hanya membuat tes stabil.
2. **Recorded key-sequence harness** (`tests/regression/recorded.rs`) dengan 5-10 skenario utama dari `runtime.rs`; jalankan dengan `--test-threads` multi untuk membuktikan tidak ada bentrok temp path (`runtime.rs:135-174`).
3. **Property-based undo/redo sederhana** tanpa crate baru: generator kunci acak menggunakan `std` LCG kecil dengan seed tetap, assert setelah N operasi + N undo balik ke teks awal.
4. **Golden snapshot render** untuk `ViewData` di `arang-lua` (bukan ratatui); bandingkan output `prepare_view` dengan file teks golden.
5. **Failure-recovery**: plugin yang error, config rusak, hook yang panic — editor tetap jalan, error dicatat (`report_hook_error`, `host.rs:442-447`).
6. Terakhir (butuh proposal dulu): fuzz, benchmark (criterion, lihat A4), platform-specific, `no_std` smoke compile.

Setiap tes baru harus ada di satu file tes yang terisolasi, tidak mengubah perilaku editor yang sudah jalan, dan lolos `cargo fmt --check`.

---

## 8. Catatan verifikasi lingkungan (bukan masalah repo)

Build lokal gagal karena `~/.local/bin/ar` (berkas 7,9 MB, bukan GNU binutils) menyinggahi `/usr/bin/ar` di PATH. Build berhasil setelah `export PATH=/usr/bin:$PATH`. Ini catatan lingkungan kerja, tidak perlu diubah di repo; CI GitHub Actions menggunakan toolchain bawaan runner sehingga tidak terpengaruh.

Perintah verifikasi yang dijalankan (semua lolos):

- `cargo test --workspace` → 32 test lolos (19 `arang-core`, 11 `arang-lua` integrasi runtime, 1 `arang-tui`, 1 `arang`), 0 gagal.
- `cargo fmt --all --check` → bersih, tidak ada perubahan.

---

## 9. Risiko

- Tes runtime menulis ke berkas sesungguhnya (`command_prompt_writes_file` menulis `out.txt`); harus tetap dipisah dari tes paralel atau di-mutasi ke temp unik.
- `Instant::now()` di coalescing membuat riwayat tergantung waktu; tes paralel cepat-cepat bisa memiliki hasil yang berbeda-beda.
- Tidak ada tes performa saat ini, sehingga regresi kecepatan edit tidak terdeteksi sebelum benchmark A4 diimplementasikan.
