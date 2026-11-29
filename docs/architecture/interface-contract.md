# Kontrak Interface — Arang Phase 0 (A8)

**Tujuan:** Ratatui tetap first-class, tapi bukan master kontrak untuk rendering.

**Status:** Draft — audit selesai, rekomendasi terdokumentasi.

---

## 1. Audit Coupling

| Komponen | Lokasi | Apa yang didefinisikan | Konsumer |
|---|---|---|---|
| `ViewData` | `crates/arang-lua/src/render.rs:84-109` | Menampung seluruh render-state satu frame: dimensi, lines, gutter, cursor, statusline, overlay, prompt, dll. | `Host::prepare_view()` menghasilkannya; TUI (`app.rs:55-59`) menerima dan meneruskan ke `render::draw()`. |
| `DrawOp` | `crates/arang-lua/src/render.rs:47-75` | Enum operasi menggambar: `Text`, `Fill`, `Box`, `Cursor`. Dirancang frontend-agnostic (tanpa tipe ratatui). | Fungsi render TUI; frontend GUI/remote potensial. |
| `Segment` | `crates/arang-lua/src/render.rs:30-44` | Segmen teks bergaya: `text`, `style`, `align`. Tanpa dependensi ratatui. | Rendering statusline, cmdline, gutter. |
| `Host::prepare_view()` | `crates/arang-lua/src/host.rs:562` | Logika lengkap query state editor (buffer, cursor, selection, options), apply highlighting via hook Lua, hitung lebar gutter, hasilkan `ViewData`. | `event_loop()` TUI memanggil ini tiap frame (`app.rs:55-59`). |

**Observasi kunci:** `ViewData`, `DrawOp`, dan `Segment` hidup di crate **Lua** (`arang-lua`), bukan di `arang-core`. TUI bergantung `arang-tui` → `arang-lua` untuk tipe-tipe ini. Kontrak antara core editor dan frontend secara implisit `Host::prepare_view() → ViewData → draw()`, tapi tipe-tipe itu terikat ke modul render crate Lua.

---

## 2. Kontrak Render Netral yang Diusulkan

### 2.1. Tujuan

Ekstrak **kontrak render** (trait Rust atau kumpulan tipe di `arang-core`) yang mendeskripsikan apa yang harus disediakan frontend, tanpa mengekspos tipe ratatui atau Lua di core. Kontrak harus:

- **Frontend-agnostic**: Tanpa ratatui, crossterm, mlua di `arang-core`.
- **Minimal**: Hanya data yang dibutuhkan frontend untuk menggambar frame.
- **Extendable**: Frontend baru (GUI, remote, embedded) bisa implement kontrak.

### 2.2. Rekomendasi: arang-render ATAU modul arang-core::view

Sesuai ADR-0001, ada dua opsi yang setara:

1. **`arang-render`** (crate baru): pindahkan `ViewData`/`DrawOp`/`Segment` ke kontrak netral di luar Lua.
2. **modul `arang-core::view`**: taruh kontrak render sebagai modul di dalam `arang-core`.

**Pilihan default orchestrator:** mulai dari modul `arang-core::view` dulu. Pecah ke crate `arang-render` terpisah hanya kalau batas tanggung jawabnya sudah jelas dan memberi manfaat nyata. Jangan membuat crate baru kalau ragu.

Tambahan ke `arang-core` (atau modul `view`-nya) minimal:

```rust
// Di arang-core: arang-core/src/view.rs (atau render_contract.rs)
/// Sebuah teks bergaya yang bisa digambar.
#[derive(Clone, Debug, Default)]
pub struct Segment {
    pub text: String,
    pub style: StyleSpec,  // sudah didefinisikan di core
}

/// Operasi menggambar netral untuk frontend apa pun.
#[derive(Clone, Debug, Default)]
pub enum DrawOp {
    Text { x: i64, y: i64, text: String, style: StyleSpec },
    Fill { x: i64, y: i64, w: i64, h: i64, ch: Option<char>, style: StyleSpec },
    Box { x: i64, y: i64, w: i64, h: i64, title: Option<String>, style: StyleSpec, border: StyleSpec },
    Cursor { x: i64, y: i64 },
}

/// Frame lengkap data render, frontend-agnostic.
#[derive(Clone, Debug, Default)]
pub struct ViewData {
    pub width: u16,
    pub height: u16,
    pub main_height: u16,
    pub gutter_width: u16,
    pub text_width: u16,
    pub tab_width: usize,
    pub scroll_top: usize,
    pub scroll_left: usize,
    pub gutter: Vec<String>,
    pub lines: Vec<RenderLine>,
    pub cursor: Option<(u16, u16)>,
    pub overlay_cursor: Option<(u16, u16)>,
    pub statusline: Vec<Segment>,
    pub cmdline: Vec<Segment>,
    pub overlays: Vec<DrawOp>,
    pub prompt: Option<PromptView>,
    pub message: Option<String>,
    pub buf_name: String,
    pub cursor_line: usize,
    pub cursor_col: usize,
    pub total_lines: usize,
    pub modified: bool,
}
```

**Pindahkan tipe:** Pindahkan `ViewData`, `DrawOp`, `Segment` (dan `RenderLine`, `CharSpan` kalau masih perlu) **keluar dari `arang-lua` ke `arang-core`**. Crate Lua tetap re-export untuk backward compatibility, tapi definisi kanonis ada di core.

**Kenapa:** Ini menghilangkan situasi aneh di mana tipe render ada di crate Lua hanya karena ditaruh di sana awal. Core harus punya "geometri editing"; frontend yang tahu cara mengubah geometri jadi piksel.

### 2.3. Trait Frontend

Definisikan trait di `arang-core`:

```rust
pub trait RenderFrontend: Send + Sync {
    fn render(&mut self, data: &ViewData) -> anyhow::Result<()>;
    fn handle_resize(&mut self, width: u16, height: u16);
}
```

Tiap frontend (ratatui, GUI, remote) implement trait ini. Core tidak pernah bergantung pada tipe konkret.

### 2.4. Jalur Migrasi

1. **Phase 1**: Pindahkan `ViewData`, `DrawOp`, `Segment` dari `arang-lua/src/render.rs` ke `arang-core`. Update `arang-lua` untuk re-export atau wrap.
2. **Phase 2**: Tambah trait `RenderFrontend` ke `arang-core`. Implement untuk ratatui di `arang-tui`.
3. **Phase 3**: Update `Host::prepare_view()` agar mengembalikan tipe core (atau tetap mengembalikan `ViewData` dari core, dengan crate Lua menyesuaikan).
4. **Phase 4**: Hapus dependensi ratatui dari `arang-core` (feature-gated atau di crate terpisah).

---

## 3. Peta Pipeline Input → Render

```
Input
│
├─ Key event dari crossterm (atau sistem input alternatif)
│   │
│ ├─ `input::key_to_string()` → nama key kanonis (mis. "Up", "Ctrl-Q", "Tab")
│   │   └─ Lokasi: crates/arang-tui/src/input.rs
│   │
│ ├─ `host.handle_key(&name)` → handling sisi Lua
│   │   └─ `prelude.rs` subscription + eksekusi command
│   │
│ └─ Opsional: bridge input GUI/remote → namespace key kanonis yang sama
│
▼
Lua/Host
│
├─ `host.handle_key()` memproses key
│   ├─ Mungkin emit event `buffer:change`
│   ├─ Mungkin menjalankan command (search, delete, dll.)
│   ├─ Mungkin update state editor (cursor, selection, undo history)
│   └─ Mungkin memicu `ui_hook("highlight")` dll.
│
▼
Core State Update
│
├─ Edit buffer, posisi cursor, selection, undo history
│   └─ Semua di `arang-core`; tanpa tipe TUI/Lua
│
▼
View Data Generation
│
├─ `Host::prepare_view(width, height)` query state core
│   ├─ Konten buffer, cursor, selection
│   ├─ Highlighting via hook Lua (mengembalikan `Vec<CharSpan>`)
│   ├─ Komputasi gutter (nomor baris, relative number)
│   ├─ Konstruksi statusline/cmdline
│   └─ Mengembalikan `ViewData` (saat ini dari arang-lua, akan pindah ke core)
│
▼
Frontend Render
│
├─ Trait: `RenderFrontend::render(&ViewData)`
│   ├─ **Implementasi Ratatui**: `arang-tui` — pakai widget ratatui, backend Crossterm
│   ├─ **Implementasi GUI**: hipotetis — eg. `egui`, `wgpu`, dll.
│   ├─ **Implementasi Remote**: hipotetis — kirim `DrawOp` lewat wire
│   └─ **Implementasi Embedded**: hipotetis — mungkin no-op atau minimal
│
▼
Pixels / Wire
```

**Swap points:** Satu-satunya batas yang harus bisa ditukar adalah **render frontend** (langkah 4). Semua di atasnya — kanonisasi input, eksekusi command Lua, state core — harus tetap. Kontrak: core menghasilkan `ViewData`; frontend mengonsumsi `ViewData`.

---

## 4. Jaminan Tanpa Back-Dependency

| Arah | State Saat Ini | State Target |
|---|---|---|
| `core → TUI` | Ketat: `app.rs` memanggil `host.prepare_view()` langsung; tipe dari `arang-lua` | Core mendefinisikan `ViewData`/`DrawOp`/trait `RenderFrontend`; TUI implement trait. Core tidak pernah memanggil kode TUI. |
| `core → Lua` | Hook Lua ada (`ui_hook`, `call_ui_hook`), tapi core tidak bergantung tipe Lua | Core mendefinisikan tipe data murni (`ViewData`, `DrawOp`); crate Lua wrap/adapt. Core boleh punya build `no-lua`. |
| `TUI → core` | TUI memanggil `host.prepare_view()` dan `host.emit()` | TUI memanggil `frontend.render()` (metode trait). State core diupdate oleh sistem Lua/job, bukan oleh TUI. |
| `Lua → core` | Script Lua bisa panggil `arang.fs`, `arang.buffer.edit`, dll. | API Lua tetap, tapi dibacking tipe core. Tidak ada tipe Lua yang keluar ke core. |

**Penegakan:** Tambah `no-default-features` atau feature gate agar `arang-core` bisa dikompilasi tanpa `ratatui`, `mlua`, atau tipe frontend apa pun. Ini juga invariant yang bisa diuji: `cargo build --workspace --features "core-only"` harus berhasil.

---

## 5. Contract Tests

### 5.1. Golden Snapshot Render

- **Apa:** Render state dokumen yang diketahui via `Host::prepare_view()` dan bandingkan `ViewData` hasilnya dengan file golden (`goldens/interface-contract-v0.json` atau `.serde`).
- **Kenapa:** Menjamin struktur data render stabil dan `Host::prepare_view()` menghasilkan output deterministik untuk state editor yang sama.
- **Cara:**
  1. Tulis test kecil yang membuka file test tetap, jalankan `prepare_view`, serialize `ViewData` (via serde) ke file golden.
  2. Di CI, `cargo test --workspace` gagal kalau output serialized berbeda dari golden.
  3. Setelah perubahan pada `prepare_view` atau tipe render, update golden secara sengaja.

### 5.2. Key-Translation Regression

- **Apa:** Pastikan setiap urutan key yang TUI tangani sekarang masih menghasilkan nama key kanonis yang sama.
- **Kenapa:** Pemetaan input (`input::key_to_string`) adalah gerbang antara input mentah dan command Lua. Kalau pemetaan berubah, semua keymap dan command diam-diam rusak.
- **Cara:**
  1. Pertahankan tabel `(raw_key, canonical_name)`.
  2. Tulis test property-based (atau exhaustif mengingat ruang key terbatas) yang iterasi semua event key dan assert nama kanonis stabil.
  3. Lindungi regresi saat `input.rs` dimodifikasi.

### 5.3. Feature–Gate Build

- **Apa:** `cargo build --workspace --no-default-features` (atau dengan feature `core-only`) harus compile tanpa error.
- **Kenapa:** Verifikasi `arang-core` benar-benar tidak punya dependensi implisit ratatui, crossterm, atau mlua.
- **Cara:** Tambah feature gate ke dependensi `Cargo.toml` dan jalankan build. Perbaiki breakage.

---

## 6. File yang Disentuh

| Path | Perubahan |
|---|---|
| `docs/architecture/interface-contract.md` | **Dibuat** — dokumen ini |
| `arang-core::view` (modul baru, atau `arang-render` nanti) | Pindahkan `ViewData`, `DrawOp`, `Segment` dari `arang-lua` ke core; tambah trait `RenderFrontend` |
| `crates/arang-lua/src/render.rs` | Re-export atau adapt tipe dari core; pertahankan backward compatibility |
| `crates/arang-tui/src/app.rs` | Ganti panggilan langsung `host.prepare_view()` dengan `frontend.render(&view_data)` via trait |
| `crates/arang-core/Cargo.toml` | Letakkan ratatui di belakang feature flag (mis. feature `ratatui`) atau hapus sepenuhnya dari core |

---

## 7. Risiko & Pertanyaan Terbuka

| Risiko | Mitigasi |
|---|---|
| Memindahkan `ViewData`/`DrawOp`/`Segment` ke core bisa merusak plugin Lua yang mengimpor tipe ini dari `arang-lua`. | Pertahankan tipe re-export dari `arang-lua` sebagai `pub use arang_core::{ViewData, DrawOp, Segment};` selama masa transisi. |
| Kode spesifik ratatui di `prepare_view` (mis. `CrosstermBackend`, penggunaan `termion`) tertanam dalam. | Trait `RenderFrontend` mengisolasi detail ratatui. Migrasikan `prepare_view` untuk menghasilkan tipe core dulu; implementasi ratatui menyesuaikan. |
| Hook Lua yang menyusun fragmen `ViewData` mungkin bergantung pada layout tipe saat ini. | Uji dengan golden snapshot; API hook tetap sama (menerima/mengembalikan lua-table), hanya tipe return Rust yang berubah. |
| Build feature-gate mungkin punya dependensi transitif yang menarik ratatui secara tidak langsung. | Pakai `cargo tree -i ratatui` untuk mendeteksi dan menyelesaikan. |

---

## 8. Kriteria Penerimaan A8

1. `ViewData`, `DrawOp`, `Segment` didefinisikan di `arang-core` (bukan di `arang-lua`).
2. `arang-lua` re-export tipe-tipe ini dari `arang-core` untuk backward compatibility.
3. Trait `RenderFrontend` ada di `arang-core`; `arang-tui` implement.
4. `Host::prepare_view()` mengembalikan tipe `ViewData` dari core.
5. `cargo build --workspace --features "core-only"` compile sukses (tanpa ratatui/mlua di core).
6. Golden snapshot test untuk serialisasi `ViewData` lulus.
7. Key-translation regression test lulus.