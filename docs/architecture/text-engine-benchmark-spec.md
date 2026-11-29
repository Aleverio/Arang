# Spesifikasi Benchmark — Text Engine: Rope vs Piece Table

> **Task:** A4 — `a4-text-engine-bench-spec`
> **Phase:** 0 — Architecture Audit + Feasibility Validation (Arang v0.2)
> **Status:** Draft (siap review untuk deliverable Phase 0)

## Ringkasan

- Spesifikasi benchmark yang **reproducible** untuk memilih text representation awal Arang antara **Rope** (`ropey` 1.6.1) dan **Piece Table**.
- Sasaran keputusan: apakah Arang cukup dengan optimasi di sekitar `Rope` di Phase 1, atau wajib swap ke Piece Table.
- Semua workload, metrik, baseline dari source, desain kontrak `TextEngine`, rencana eksperimen, dan kriteria keputusan sudah terpetakan dari kondisi implementasi saat ini.

## 1. Workload

### W1 — Sequential insert (typing burst)

Simulasi burst keystroke. Buffer awal: ~10.000 baris × 80 char.

- Insert 200 char berturut-turut di akhir buffer (fast typist).
- Insert per-keystroke 1 char di posisi cursor acak dalam range kecil.

**Catatan:** ini juga memicu perhitungan `time-to-first-edit` setelah burst.

### W2 — Random insert / delete

- Buffer target: ~1 MB (≈ 10.000 baris).
- 10.000 operasi acak: insert teks 1–20 char di posisi acak, atau delete range acak.

### W3 — Large-file open

- Buka file besar 5–10 MB (log / fixture generated).
- Ukur: time-to-first-edit (ms) dari `Buffer::from_file` selesai sampai operasi edit pertama valid, dan peak memory (MB).

### W4 — Unicode / emoji / mixed-width

- Buffer berisi emoji (termasuk ZWJ sequences), CJK, combining marks, mixed-width.
- Insert / delete / slice di boundary char (mis. sebelum/after emoji).

### W5 — CRLF

- Operasi insert/delete pada teks CRLF (`normalize_newlines` di `buffer.rs`).

### W6 — Undo / redo

- Burst 300 edit → latensi undo/redo tiap langkah (p50/p95).
- Juga ukur cost snapshot penuh (`Rope::clone`) per edit.

### W7 — Search

- Throughput scan substring di buffer besar (mis. 1 MB, needle pendek).
- Baseline: konversi `text()`/`lines()` ke `String` → scan.

## 2. Metrik

| Metrik | Definisi | Target / ukuran apa |
|---|---|---|
| Latency edit | ms per operasi insert/delete (p50/p95) | ms |
| Memory peak | peak allocation / RSS saat workload berjalan (MB) | MB |
| Time-to-first-edit (TTFE) | ms dari buffer ready → edit pertama sukses | ms |
| Undo/redo latency | ms per undo/redo (p50/p95) | ms |
| Throughput | ops/s, atau chars/s (insert 1 char) | ops/s |

Semua latency diukur di lapisan operasi inti (bukan `Instant::now` wrapper editor) untuk memisahkan cost snapshot/history vs cost storage itu sendiri.

## 3. Baseline Kondisi Saat Ini

Semua pointer file:line dari worktree Phase 0 (`wt/a4`).

| # | Komponen | Lokasi | Isi |
|---|---|---|---|
| 1 | `HISTORY_LIMIT` + `COALESCE` | `crates/arang-core/src/buffer.rs:48-49` | History cap 500; coalesce window 400 ms via `Instant::now()` (wall clock → **non-deterministic**) |
| 2 | `Rope::clone()` per edit non-coalesced | `crates/arang-core/src/buffer.rs:267-292` | `snapshot()` (fn di `:267`) menyalin `Rope` penuh → clone per edit; `push_history` di `:275`; coalescing bisa skip snapshot |
| 3 | History cap `Vec::remove(0)` O(n) | `crates/arang-core/src/buffer.rs:48`, `:285-287` | `undo.remove(0)` saat depth > 500 → shift O(n) |
| 4 | `text()` / `line()` → `String` | `crates/arang-core/src/buffer.rs:109-127` | `rope.to_string()` / `rope.line(i).to_string()` + strip newline → allocasi penuh |
| 5 | `set_line` dua history step | `crates/arang-core/src/editor.rs:386-396` | delete_range + insert_at → dua undo step (dua snapshot) |

Catatan tambahan:

- `ropey` 1.6.1 (`~/.cargo/registry/src/*/ropey-1.6.1/`) sudah memakai **tree-based rope** (`src/tree/`: `Node`, `edit_chunk_at_char`, `remove_char_range`, `split`). Jadi struktur internalnya sudah incremental; yang menjadi beban saat ini adalah **full `Rope::clone()`** di setiap snapshot dan **konversi `String`** di read (`text`/`line`).
- Coalescing memakai `Instant::now()` (monotonik wall clock) → tidak deterministic untuk benchmark; perlu ganti ke counter/penanda waktu yang deterministik (masalah teknis terkait A5).

## 4. Desain Kontrak `TextEngine` (untuk swap backend)

Untuk memungkinkan dua backend (Rope / Piece Table) di-swap tanpa menyentuh caller lain, proposal kontrak:

```rust
pub enum Edit {
    Insert { at: usize, chars: String },
    Delete { at: usize, len: usize },
}

pub trait TextEngine {
    fn from_text(text: &str) -> Self where Self: Sized;
    fn text(&self) -> String;
    fn line_count(&self) -> usize;
    fn line(&self, index: usize) -> String;
    fn char_len(&self) -> usize;
    fn insert(&mut self, at: usize, text: &str);
    fn delete(&mut self, range: std::ops::Range<usize>) -> String;
    fn slice(&self, range: std::ops::Range<usize>) -> String;
    fn snapshot(&self) -> Self where Self: Clone;
}
```

Keputusan desain:

1. **Indeks berbasis char** (Unicode scalar) — konsisten dengan cursor model Arang (`col` menghitung char, bukan byte/kolom display).
2. Semua operasi read (`text`, `line`, `slice`) **mengembalikan `String`** — biaya alloc dibakukan di harness benchmark, bukan tersebar di backend.
3. Backend menyimpan representasi internal sendiri (`Rope` di dalam wrapper `RopeBackend`, Piece Table di wrapper `PieceTableBackend`).
4. `Buffer` akhirnya menampung `Box<dyn TextEngine>` (atau generik `E: TextEngine`) sehingga swap backend tidak menyentuh logika editor.

## 5. Rencana Eksperimen

1. Tambah kontrak `TextEngine` + dua backend di crate baru `arang-text` **atau** modul `arang-core::text`.
2. Wire backend pertama ke `Buffer` (Rope dulu — tanpa perilaku berubah).
3. Jalankan benchmark untuk kedua backend pada workload W1–W7.
4. Bandingkan p50/p95, memory peak, undo/redo, throughput.

## 6. Kriteria Keputusan

- **Pertahankan Rope** bila: p95 insert kecil (< 10k baris) < 1 ms, undo/redo linear terhadap depth, memory peak wajar.
- **Evaluasi / swap ke Piece Table** bila: p95 insert naik signifikan, memory peak tinggi, atau undo/redo tidak linear.
- **Tidak swap** bila baseline sudah memuaskan setelah optimasi coalesce/snapshot.

## 7. Proposal Penggunaan `criterion` (tanpa install)

- Tambahkan `crates/arang-core/benches/text_engine.rs` (group: backend `rope` vs `piece`).
- `cargo bench -p arang-core --bench text_engine`.
- Config awal: `warm_up_time = 3s`, `measurement_time = 10s`, `sample_size = 100`.
- Custom metric: latency per op + peak memory (sampling `/proc/<pid>/status` VmHWM) karena criterion standar fokus timing.

## 8. Kesimpulan Sementara

- Belum ada data numerik; deliverable ini hanya **spesifikasi** agar ekperimen reproducible.
- Swap ke Piece Table belum diputuskan; keputusan ditunda sampai hasil benchmark Phase 0 tersedia.

---
**Document Status:** Task A4 — draft spesifikasi benchmark.  
**Next step:** implementasi crate bench + backend kedua (Task A10 / spike Phase 1).
