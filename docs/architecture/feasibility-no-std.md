# Feasibility `no_std` — Arang `arang-core`

**Task:** `a2-no-std-feasibility` (model: seaglass-alpha-free)  
**Worktree:** `/tmp/opencode/arang-orchestration/wt/a2`  
**Coba pada:** `crates/arang-core` (Rust edition 2021, `rustc 1.100.0`, `cargo 1.100.0`)  
**Status:** draft — dokumen audit Phase 0, bukan implementasi. Semua baris merujuk ke snapshot kerja di worktree ini.

---

## 1. Kesimpulan singkat (baca ini dulu)

`arang-core` **belum bisa** dikompilasi ke target `no_std` saat ini. Tidak ada `#![no_std]`, tidak ada crate `alloc` eksplisit, dan core masih pegang akses berkas langsung (`std::fs`), waktu sistem (`std::env::current_dir`, `std::time::Instant`), serta `std::io::Error` dalam `Error` publik. Ketergantungannya `ropey` juga bukan `no_std`/`alloc-only`.

**Kesimpulan:** **Tidak feasible** untuk spike compile `no_std` dari kode sekarang. Syarat minimum sebelum spike dilakukan:

1. `#![no_std]` + `extern crate alloc;` di `arang-core`, lalu ganti semua `std::` paket-kecil dengan `core`/`alloc`.
2. Pindahkan semua I/O berkas (`Buffer::from_file`, `Buffer::save`, `Editor::open_path/open_or_create_path/save`, `path.exists()`) ke adaptor PAL (bukan di core; sylengkapnya lihat RULES.md #19).
3. Ganti `std::time::Instant::now()` dengan `Clock` (trait PAL) atau counter monotonik `u64` ms yang di-inject; coalescing undo harus deterministik (tuli A5).
4. Ganti `HashMap<String, Value>` (`editor.rs:48`) dengan `alloc::collections::BTreeMap` atau `hashbrown` (tanpa `RandomState` butuh OS).
5. `std::error::Error` → `core::error::Error` (stabil sejak Rust 1.81; rustc 1.100 ada), `std::fmt` → `core::fmt`, `std::mem` → `core::mem`, `std::result` → `core::result`.
6. `ropey` butuh fork/patch ke `no_std`+`alloc` (atau ganti text engine) sebelum target MCU/bare-metal.
7. `unicode-width` 0.2.0 sudah `#![no_std` tanpa `alloc` — aman.

Setelah (1)–(5), `no_std`+`alloc` pada target kelas Linux/PC (mis. `x86_64-unknown-none` + custom global allocator) bisa dicoba. Target Arduino/MCU/bare-metal tanpa atomik CAS masih riset panjang (PRD §9.1), karena `ropey` butuh `Arc` dan `alloc` tidak dijamin tersedia.

---

## 2. Cakupan audit

File yang dibaca dalam `crates/arang-core/src/`:

| File | Tanggung jawab |
|---|---|
| `lib.rs` | root kernel, re-export |
| `buffer.rs` | text buffer, undo/redo, file load/save, filetype |
| `editor.rs` | daftar buffer, opsi, cwd, prompt, clipboard |
| `error.rs` | `Error`, `Result` kernel |
| `keymap.rs` | resolusi sequence tombol |
| `style.rs` | `ColorSpec`, `StyleSpec`, warna |
| `util.rs` | lebar layar karakter |
| `value.rs` | `Value` (opsinya) |

Bukan tugas: `arang-lua`, `arang-tui`, `arang` (Lua, TUI, CLI). Catatan: `ropey` (text engine) dan `unicode-width` (lebar karakter) adalah satu-satunya dependensi eksternal `arang-core`.

---

## 3. Inventory pemakaian `std` di `arang-core`

### 3.1 `std::fs`

| file:line | baris | keterangan |
|---|---|---|
| `buffer.rs:3` | `use std::fs;` | import |
| `buffer.rs:98` | `let bytes = fs::read(path)?;` | `Buffer::from_file` — baca berkas |
| `buffer.rs:384` | `fs::write(&target, text)?;` | `Buffer::save` — tulis berkas |

Tidak ada `std::fs` lain di `keymap.rs`, `style.rs`, `util.rs`, `value.rs`, `lib.rs`.

### 3.2 `std::env`

| file:line | baris | keterangan |
|---|---|---|
| `editor.rs:60` | `let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));` | `Editor::new()` — cwd awal dari OS |

`std::env` tidak ada di `buffer.rs` maupun lain.

### 3.3 `std::io`

| file:line | baris | keterangan |
|---|---|---|
| `error.rs:6` | `Io(std::io::Error),` | varian `Error::Io` publik |
| `error.rs:46-50` | `impl From<std::io::Error> for Error` | konversi |

Tidak ada `std::io::{Read, Write}` langsung di `arang-core` (cuma via `ropey`: `Rope::from_reader`/`write_to`, lihat §5).

### 3.4 `std::time`

| file:line | baris | keterangan |
|---|---|---|
| `buffer.rs:5` | `use std::time::{Duration, Instant};` | import |
| `buffer.rs:49` | `const COALESCE: Duration = Duration::from_millis(400);` | batas coalescing undo |
| `buffer.rs:66` | `last_edit: Option<Instant>,` | field `Buffer` |
| `buffer.rs:277` | `let now = Instant::now();` | `push_history` — waktu sistem, **non-deterministik** (tuli A5) |
| `buffer.rs:282` | `now.duration_since(last) < COALESCE` | bandingkan waktu |

`Duration` itu sendiri ada di `core::time::Duration`; hanya `Instant::now()` yang butuh OS.

### 3.5 `HashMap`

| file:line | baris | keterangan |
|---|---|---|
| `editor.rs:4` | `use std::collections::HashMap;` | import |
| `editor.rs:48` | `options: HashMap<String, Value>,` | field `Editor.options` |
| `editor.rs:61` | `let mut options = HashMap::new();` | inisialisasi `Editor::new()` |
| `editor.rs:462-464` | `pub fn options(&self) -> &HashMap<String, Value>` | API publik |

`std::collections::HashMap` butuh `RandomState` (acak dari OS); di `no_std` harus diganti `alloc::collections::BTreeMap` atau `hashbrown` dengan hasher tetap. (Catatan: `keymap.rs:7` pakai `BTreeMap` — itu `std::collections::BTreeMap`, ada di `alloc::collections::BTreeMap`.)

### 3.6 `std::` lain yang muncul di `arang-core`

| crate | file:line | `std::` | keterangan |
|---|---|---|---|
| arang-core | `buffer.rs:4` | `std::path::{Path, PathBuf}` | jalur berkas, tidak punya ekuivalen `core` |
| arang-core | `buffer.rs:102` | `path.to_path_buf()` | `PathBuf` |
| arang-core | `buffer.rs:414` | `path.file_name()` | `Path::file_name` |
| arang-core | `buffer.rs:420` | `path.extension()` | `Path::extension` |
| arang-core | `editor.rs:54` | `pub cwd: PathBuf` | field publik |
| arang-core | `editor.rs:217` | `path.exists()` | syscall berkas via `std::path` |
| arang-core | `editor.rs:231` | `path.to_path_buf()` | `PathBuf` |
| arang-core | `editor.rs:532` | `std::mem::take(...)` | → `core::mem::take` |
| arang-core | `error.rs:1` | `std::fmt` | → `core::fmt` |
| arang-core | `error.rs:37` | `std::error::Error` | → `core::error::Error` (Rust ≥1.81) |
| arang-core | `error.rs:52` | `std::result::Result` | → `core::result::Result` |

Semua alokasi heap (`String`, `Vec`, `format!`, `to_string()`, `Cow`) butuh `alloc` meski bukan `std` langsung; `no_std` + `alloc` masih diperlukan karena `Value::Str(String)`, `Buffer.text()`/`line()` (`buffer.rs:109-127`), `normalize_newlines` (`buffer.rs:405-411`), `display_name` (`buffer.rs:413-417`), `options`.

Tidak ditemukan: `std::thread`, `std::process`, `std::net`, `std::os`, `std::panic`, makro `print!`/`println!`/`eprintln!` di `arang-core`.

---

## 4. Alur kode yang pegang `std` secara langsung

1. `Editor::new()` (`editor.rs:60`): `std::env::current_dir()` → `cwd: PathBuf`.
2. `Editor::open_path()` (`editor.rs:192-211`): → `Buffer::from_file` → `fs::read` (`buffer.rs:98`).
3. `Editor::open_or_create_path()` (`editor.rs:215-239`): `path.exists()` (`editor.rs:217` — syscall!).
4. `Editor::save()` (`editor.rs:241-252`): → `Buffer::save()` → `fs::write` (`buffer.rs:384`).
5. `push_history()` (`buffer.rs:275-292`): `Instant::now()` (`buffer.rs:277`) untuk coalescing undo.
6. `Error::Io(std::io::Error)` (`error.rs:6`, `:46-50`) — error I/O muncul di API publik core.

Semua itu harus keluar dari core sebelum `#![no_std]`.

---

## 5. Verifikasi `ropey` dan `unicode-width` dari registry lokal

Dibaca langsung dari `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/` (tidak di-install, tidak `cargo update`).

### `ropey` 1.6.1

- Lokasi: `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/ropey-1.6.1/`
- `Cargo.toml` fitur: `default = ["unicode_lines", "simd"]`, fitur lain `cr_lines`, `small_chunks`, `simd`. **Tidak ada fitur `no_std` atau `alloc`.**
- Kode (`src/lib.rs`, `src/rope.rs`, `src/iter.rs`): **bukan** `#![no_std]`.
- Pemakaian `std` yang relevan di `ropey` sendiri:
  - `src/rope.rs:2` `use std::sync::Arc;` → butuh `alloc::sync::Arc` (hanya jika target punya atomik CAS; MCU sederhana sering nggak punya).
  - `src/rope.rs:129`, `:216` `Rope::from_reader`/`write_to` → `std::io::{Read, Write}` — std-only, perlu feature-gating atau dihilangkan.
  - `src/lib.rs:287-298` `impl std::error::Error for Error` (+ `cause` usang) → `core::error::Error` (1.81+).
  - `src/lib.rs:303-304`, `:369-370`, `src/rope.rs:2074-2086` → `std::fmt`, `std::hash` (bawa `core`).
  - `src/rope.rs:3317+` `use std::borrow::Cow;` → `alloc::borrow::Cow`.
- `str_indices` 0.4.4 dan `smallvec` 1.16.6 keduanya `#![no_std]` (diverifikasi dari sumbernya), jadi pohon di bawah `ropey` aman; yang nggak aman adalah crate `ropey` itu sendiri.

**Verdik `ropey`:** **Tidak punya mode `alloc`-only / `no_std`.** Untuk `no_std` diperlukan fork/patch `ropey` (hilangkan `std::io`, ganti `Arc` dengan `alloc::sync::Arc` atau `Rc`, ganti error trait), atau ganti text engine (mis. `crop`, `jumprope`, atau implementasi sendiri). Catatan PRD §6.1: keputusan Rope vs Piece Table belum final, jadi pertukaran engine masih wajar di Phase 1.

### `unicode-width` 0.2.0

- Lokasi: `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/unicode-width-0.2.0/`
- `src/lib.rs:176`: **`#![no_std]`**. Tidak butuh `alloc` sama sekali (`UnicodeWidthChar::width` murni tabel statis).
- Fitur: `cjk` (default), `no_std`, `rustc-dep-of-std`. Fitur `no_std` largely kompatibilitas; crate sudah `no_std` secara bawaan.
- `arang-core` memakai `unicode-width = "0.2"` via workspace → resolved `0.2.0` (lihat `Cargo.lock`). `util.rs:4` pakai `unicode_width::UnicodeWidthChar`.

**Verdik `unicode-width`:** **Aman untuk `no_std`+`alloc` (tanpa `alloc` bahkan).** Nonaktifkan `default_features = false` jika ingin hemat data CJK, tapi tidak wajib.

`cargo tree -p arang-core --offline`:
```
arang-core v0.1.1
├── ropey v1.6.1
│   ├── smallvec v1.16.6
│   └── str_indices v0.4.4
└── unicode-width v0.2.0
```

`cargo test -p arang-core --offline`: **19 lulus, 0 gagal** (baseline saat ini, kode tidak diubah).

---

## 6. Analisis masalah untuk `no_std`

| Masalah | Lokasi | Dampak `no_std` | Penyelesaian |
|---|---|---|---|
| `fs::read`/`fs::write` | `buffer.rs:98`, `:384` | `std::fs` nggak ada di `no_std` | Pindah ke trait `Fs` di PAL adaptor; core hanya mengolah `&[u8]`/`String` |
| `path.exists()` | `editor.rs:217` | syscall berkas | Pindah ke `Fs::exists` |
| `std::env::current_dir()` | `editor.rs:60` | `std::env` nggak ada | Inject `cwd` dari PAL saat konstruksi |
| `Path`/`PathBuf` | `buffer.rs:4`, `editor.rs:5` | `std::path` nggak ada | Custom tipe jalur atau `&str`/`Utf8Path` di PAL; core jaga string murni |
| `Instant::now()` | `buffer.rs:277` | `std::time::Instant` nggak ada | Trait `Clock` (tuli §7) atau counter `u64` ms |
| `std::io::Error` | `error.rs:6`, `:46-50` | `std::io` nggak ada | Hapus varian `Io` dari `Error` core; bungkus di adaptor |
| `HashMap` | `editor.rs:48` | `RandomState` butuh OS | `BTreeMap` atau `hashbrown` |
| `std::mem::take` | `editor.rs:532` | ada di `core::mem` | ganti impor |
| `std::fmt` / `std::error::Error` | `error.rs:1`, `:37` | ada di `core` (Rust ≥1.81) | ganti impor |
| `ropey` | `Cargo.toml` | bukan `no_std` | fork/patch atau ganti engine (tuli §5) |
| Alokasi (`String`, `Vec`, `format!`) | banyak | butuh `alloc` | `#![no_std] + extern crate alloc;` |
| `Duration::from_millis` | `buffer.rs:49` | `core::time::Duration` aman | tidak perlu ubah |

`no_std` + `alloc` adalah asumsi terendah yang realistis untuk `arang-core` (heap masih dipakai oleh `String`/`Vec`/`Rope`). `no_std` tanpa `alloc` (subset murni `core`, mis. MCU sangat kecil) memerlukan menulis ulang besar `Buffer`/`Editor` tanpa `String`/`Vec` — di luar fase 1.

Perhatian tambahan: `push_history` pakai `Instant::now()` untuk coalescing. Ini bukan cuma masalah `no_std`, tapi **non-deterministik** (tergantung jam dinding/waktu nyata) — sudah ditandai A5 untuk perbaikan desain group/commit. Untuk `no_std`, pakai `Clock::now_ms()` injeksi agar coalescing bisa diuji ulang dan deterministik.

---

## 7. Usulan trait PAL minimal

PAL (Platform Abstraction Layer, PRD §5.2) diletakan di luar `arang-core` (sesuai RULES.md: abstraksi FS di platform adaptor, bukan core). Berikut proporsi trait yang cukup untuk spike `no_std`:

```rust
// Di arang-core::pal (trait saja, tanpa impl std), atau crate `arang-platform` baru.

/// Akses berkas: implementasi di PAL adaptor (std: std::fs; embedded: flash/SD).
pub trait Fs {
    type Error;
    fn read(&self, path: &PathRef) -> Result<Vec<u8>, Self::Error>;
    fn write(&self, path: &PathRef, contents: &[u8]) -> Result<(), Self::Error>;
    fn exists(&self, path: &PathRef) -> bool;
}

/// Jam monotonik untuk coalescing undo dan penanda waktu internal.
pub trait Clock {
    fn now_ms(&self) -> u64;
}

/// Terminal/input: diterima front-end (TUI/GUI/remote), bukan milik core langsung.
pub trait Input {
    fn next_key(&mut self) -> Option<KeyEvent>;
}
pub trait Terminal {
    fn draw(&mut self, ops: &[DrawOp]) -> Result<(), TerminalError>;
}

/// Sumber alokasi/batas sumber daya untuk target terbatas.
pub trait Allocator {
    fn available_heap(&self) -> Option<usize>;
}
pub trait Resource {
    fn max_history_snapshots(&self) -> usize; // mis. 500 di penuh, lebih kecil di terbatas
}
```

`PathRef` adalah tipe jalur netral (bukan `std::path::Path`), mis. wrapper di atas `&str` UTF-8, agar core tidak bergantung `std::path`.

Inti: core menerima `Clock` dan `Fs` via parameter konstruktor / trait object, dan **tidak pernah** memanggil `std::fs`/`std::env`/`std::time::Instant` secara langsung. `Editor::new()` (std-only) tetap boleh ada di sisi `std` adaptor, sedangkan `Editor::new_with(cwd, clock, fs)` versi `no_std`.

---

## 8. Matriks profil (PRD §10)

| Profil | Target | Realistis Phase 1? | Alasan |
|---|---|---|---|
| **Full** | Linux/macOS/Windows, std + Lua + ratatui TUI | ✅ Ya | Sama seperti sekarang; baseline Phase 1 |
| **Minimal** | Linux/PC, std, tanpa komponen opsional (LSP, Tree-sitter, debug) | ✅ Ya | Hanya nonaktifkan komponen; core masih std |
| **Lightweight** | Laptop rendah, std, komponen terpilih, history lebih kecil | ✅ Ya | Konfigurasi build, tidak perlu `no_std` |
| **Development** | Pengembang, std + semua test harness + debug assert | ✅ Ya | Cocok CI Phase 1 (`cargo test --workspace`) |
| **Embedded Experiment** | Raspberry Pi / MCU / bare metal, `no_std`+`alloc` subset | ❌ Belum | Butuh (1)-(6) §1 + fork `ropey` + PAL adaptor + global allocator; riset Phase 5 menurut PRD §9.1 |

**Rekomendasi:** Phase 1 hanya menargetkan `std` (Full/Minimal/Lightweight/Development). `no_std`+`alloc` dicoba sebagai spike terpisah setelah §1–(6) selesai; target Arduino/MCU/bare-metal tanpa `alloc` diingatkan sebagai riset jangka panjang, bukan komitmen Phase 1 (PRD §17 non-goal: "memaksa seluruh perangkat kernel sama", "semua target embedded sekaligus").

---

## 9. Kesimpulan

`arang-core` saat ini **tidak feasible** untuk compile `no_std`. Hambatan utama: `std::fs` (baca/tulis berkas), `std::env::current_dir()`, `std::time::Instant::now()`, `std::io::Error` di API publik, `HashMap`, dan `std::path`, ditambah `ropey` yang bukan `no_std`. `unicode-width` sudah aman.

Syarat minimum sebelum spike `no_std` dijalankan: lakukan (1)–(6) di §1, lalu coba kompilasi ke target `no_std`+`alloc` dengan `#[global_allocator]` dan adaptor PAL minimal (`Fs`, `Clock`). Tidak perlu menunggu keputusan Rope vs Piece Table akhir (PRD §6.1), tapi `ropey` harus di-fork/diganti sebelum target MCU.

---

## 10. Verifikasi yang dilakukan (tidak mengubah kode)

- `grep -rn 'std::' crates/arang-core/src` → daftar lengkap §3.
- `cargo tree -p arang-core --offline` → graf dependensi §5.
- `cargo test -p arang-core --offline` → 19 lulus, 0 gagal (baseline).
- Baca sumber registry lokal: `ropey-1.6.1`, `unicode-width-0.2.0`, `str_indices-0.4.4`, `smallvec-1.16.6` di `~/.cargo/registry/src` → §5.

Tidak ada dependensi baru di-install, tidak `cargo update`, tidak skrip dari internet.
