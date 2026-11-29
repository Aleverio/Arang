# Kontrak Transaksi & History — Arang Phase 0

| Metadata | Nilai |
|---|---|
| Task | A5 — `a5-transaction-contract` |
| Status | Draft audit + desain kontrak (Phase 0) |
| Target implementasi | Phase 1 — Kernel Foundation |
| Cakupan | `arang-core` (`buffer`, `editor`), API Lua `arang.buffer`, event `buffer:change` |
| Tidak mencakup | Implementasi nyata, dependency baru, benchmark Rope vs Piece Table (lihat A4) |

Dokumen ini kontrak, bukan kode. Tujuannya supaya Parallel Rewrite punya satu definisi
tentang "satu edit = satu undo step" sebelum backend text engine diganti.

---

## 1. Ringkasan

Kondisi sekarang: history Arang adalah **snapshot `Rope` penuh per edit**, dengan
coalescing berbasis `Instant::now()`. `Editor::set_line` melakukan delete + insert
terpisah sehingga butuh dua kali undo untuk satu perubahan baris. Kontrak yang
diajukan: **Transaction = satu commit = satu undo step**, history menyimpan
inverse operasi (bukan seluruh teks), dan clock disuntikkan supaya perilaku
history deterministik di test.

Keputusan utama:

- `Operation` dinyatakan dalam char offset + teks, bukan tipe `ropey`, supaya
  backend Rope/Piece Table dari A4 bisa di-swap.
- Snapshot hanya untuk baseline/reset/checkpoint eksplisit, bukan jalur edit harian.
- Grouping eksplisit di core; coalescing hanya untuk `Typing`, memakai `Tick`
  dari clock yang bisa difake.
- Lua melihat transaksi sebagai closure `arang.buffer.transaction(fn)`; tidak
  melihat `Commit`, inverse op, atau `Rope`.

---

## 2. Bukti kondisi sekarang (audit file:line)

| Fakta | Bukti |
|---|---|
| History berupa `Vec<Snapshot>` berisi `Rope` clone | `crates/arang-core/src/buffer.rs:41-46`, `:63-66`, `:267-273` |
| Setiap edit (non-coalesced) push snapshot penuh | `buffer.rs:169-174` (`replace_text`), `:180-195` (`insert_at`), `:198-220` (`delete_range`), `:275-292` (`push_history`) |
| Batas 500, eviction pakai `Vec::remove(0)` O(n) | `buffer.rs:48`, `:285-287` |
| Coalescing pakai `Instant::now()` + jendela 400 ms | `buffer.rs:5`, `:49`, `:277-282` |
| `redo` tidak punya batas; di-clear tiap push | `buffer.rs:64`, `:289`, `:314-323` |
| `undo`/`redo` pasang-sutur snapshot, kembalikan cursor + `modified` | `buffer.rs:294-323` |
| `set_line` = `delete_range` lalu `insert_at` | `crates/arang-core/src/editor.rs:386-396` |
| `version` naik tiap `push_history`, dipakai host untuk `buffer:change` | `buffer.rs:276`; `editor.rs:86-99`; `crates/arang-lua/src/host.rs:411-418` |
| `save()` mengubah `rope` (tambah `\n`) tanpa history/version | `buffer.rs:373-390` |
| `set_text_clean()` menghapus history tanpa catatan | `buffer.rs:396-402` |
| Test undo sekarang hanya roundtrip + coalescing dasar | `buffer.rs:472-491`; `crates/arang-lua/tests/runtime.rs:117-123` |
| Error kernel sudah cukup: `Message`, `Invalid`, `NotFound`, `Io` | `crates/arang-core/src/error.rs:5-25` |
| Tidak ada dev-dependency property test | `Cargo.toml` (workspace deps saja), `crates/arang-core/Cargo.toml` |

Tidak ada struktur `Operation`, `Transaction`, `History`, atau `Snapshot` publik
di `crates/arang-core/src/lib.rs:8-21`. `Snapshot` adalah struct privat di
`buffer.rs`.

---

## 3. Masalah yang harus diselesaikan

### M1 — `set_line` bukan atomik (history integrity)

`editor.rs:386-396`:

```rust
buffer.delete_range(start, end); // push_history(Delete)
buffer.insert_at(start, &text);  // push_history(Insert)
```

`EditKind::Delete` lalu `EditKind::Insert` berbeda, jadi `push_history` tidak
menggabungkan keduanya (`buffer.rs:278-282`). Dari "abc" ke "xyz":

- undo #1 → "" (snapshot sebelum insert),
- undo #2 → "abc" (snapshot sebelum delete).

Satu aksi Lua `arang.buffer.set_line(1, "xyz")` (`crates/arang-lua/src/api.rs:458-467`)
membutuhkan dua undo. Ini melanggar ekspektasi "satu perintah = satu langkah undo".

Catatan: kalau baris kosong atau teks kosong, salah satu operasi early-return,
jadi jumlah step jadi 1. Inkonsistensi ini sendiri sudah cukup untuk bikin test
flaky kalau tidak dibuat kontrak eksplisit.

### M2 — Snapshot penuh per edit (memory + latency)

`buffer.rs:267-273` meng-clone seluruh `Rope` setiap commit. Untuk file besar,
biaya edit naik linear terhadap ukuran dokumen. Ini sudah dicatat juga di A4
sebagai baseline benchmark. Desain transaction harus menghilangkan clone penuh
dari jalur edit biasa; kalau tidak, benchmark Rope vs Piece Table akan mengukur
biaya snapshot, bukan biaya engine.

### M3 — Clock nyata di dalam core (non-deterministik)

`buffer.rs:277-282` memakai `Instant::now()` untuk memutuskan coalescing. Dua
run dengan event sequence identik bisa menghasilkan jumlah commit berbeda
tergantung scheduler, GC, atau kecepatan mesin. Test coalescing sekarang
(`buffer.rs:472-480`) hanya lolos karena tiga insert terjadi dalam <400 ms —
bukan karena perilaku dijamin.

### M4 — Batas history tidak simetris dan mahal

`HISTORY_LIMIT = 500` hanya dipakai untuk `undo`; `redo` tidak dibatasi
(`buffer.rs:48`, `:285-287`, `:314-323`). Eviction `Vec::remove(0)` menggeser
500 elemen tiap kali melewati batas. Setelah undo dan edit baru, `redo.clear()`
membuang masa depan tanpa catatan — ini memang perilaku editor umum, tapi
kontraknya harus ditulis supaya tidak berubah tidak sengaja saat refactor.

### M5 — Tidak ada atomicity untuk operasi majemuk

`delete_range` dan `insert_at` bersedia dipanggil terpisah. Tidak ada mekanisme
"semua op sukses atau tidak sama sekali". Sekarang kedua operasi itu infallible,
tetapi begitu engine diganti (A4) atau ada validasi allocation/error baru,
partial edit bisa masuk ke buffer tanpa commit yang konsisten. `Editor::set_line`
juga memanggil `touch()` sekali (`editor.rs:394`), sementara `version` naik dua
kali — event `buffer:change` hanya terbit sekali, tapi history bilang dua edit.

### M6 — Mutasi senyap saat `save()`

`buffer.rs:378-384` menambah `\n` ke `rope` kalau file tidak diakhiri newline,
tanpa `push_history()` dan tanpa bump `version`. Artinya undo tidak bisa
mengembalikan state sebelum save, dan host tidak mengira content berubah.
Ini bukan bug prioritas Phase 0, tapi kontrak harus menyebut apakah ini
"non-undoable normalization" atau operasi tersembunyi. Rekomendasi:
jadikan explicit `Operation::SetText` yang ditandai `CommitKind::Programmatic`
atau pindahkan normalisasi ke writer saja (teks buffer tidak berubah).

### M7 — History lintas buffer belum ada konsep

`Editor` punya banyak buffer (`editor.rs:40-56`), tetapi tiap `undo(id)`
hanya menyentuh satu buffer (`editor.rs:344-360`). Kalau nanti ada perintah
"hapus 3 buffer sekaligus", tidak ada cara membuat satu undo step yang
mencakup ketiganya. Kontrak di bawah menyediakan `Transaction` multi-buffer,
tetapi Phase 1 boleh mengimplementasikan satu buffer dulu.

---

## 4. Definisi kontrak

### 4.1 `Operation` — unit terkecil yang bisa dibalik

Char offset dipilih karena konversi cursor→char sudah ada di
`buffer.rs:137-155`, dan `ropey` juga memakai char index. Bukan byte, bukan
display cell (itu urusan `util::display_col`).

```rust
pub type Offset = usize; // char index, bukan byte / display cell

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operation {
    /// Insert text di `at`.
    Insert { at: Offset, text: Arc<str> },
    /// Hapus `len` char mulai `at`. Teks hasil hapus disimpan sebagai inverse.
    Delete { at: Offset, len: Offset },
    /// Replace satu rentang. Ini *satu* operasi, bukan Delete + Insert.
    Replace { at: Offset, len: Offset, text: Arc<str> },
    /// Bulk load / reset eksplisit. Bukan untuk edit interactive.
    SetText { text: Arc<str> },
}
```

`Arc<str>` dipakai supaya teks bisa dibagikan antara operasi dan inverse tanpa
meng-clone isi buffer. `Delete` tidak menyimpan teks di `Operation`, tetapi
`AppliedOperation` menyimpan inverse yang berisi teks yang benar-benar terhapus.

```rust
#[derive(Clone, Debug)]
pub struct AppliedOperation {
    pub forward: Operation,
    pub inverse: Operation, // Insert(at, removed_text) untuk Delete/Replace
    pub cursor_before: Cursor,
    pub cursor_after: Cursor,
}
```

Aturan penerapan: engine membaca state **sebelum** operasi, menghitung
`inverse`, lalu mutasi. Kalau mutasi gagal, state tidak berubah dan tidak ada
`AppliedOperation` yang masuk history.

### 4.2 `Transaction` — satu commit, satu undo step

```rust
pub struct Transaction<'a> {
    engine: &'a mut dyn TextEngine, // konsep dari A4; Phase 1 boleh Buffer
    ops: Vec<AppliedOperation>,
    kind: CommitKind,
    group: Option<GroupId>,
    cursor_before: Cursor,
    modified_before: bool,
    committed: bool,
}

pub enum CommitKind {
    Typing,       // boleh coalesce
    Command,      // dari Lua command / keymap; tidak coalesce
    Programmatic, // load, save, plugin; tidak coalesce
    Checkpoint,   // pakai snapshot, lihat §4.4
}
```

API inti:

- `Transaction::insert(&mut self, at, text) -> Result<(), Error>`
- `Transaction::delete(&mut self, at, len) -> Result<String, Error>`
- `Transaction::replace(&mut self, at, len, text) -> Result<(), Error>`
- `Transaction::commit(self) -> Result<Option<CommitId>, Error>` — `None` untuk
  transaksi tanpa perubahan teks.
- `Transaction::abort(self)` — rollback semua op yang sudah diterapkan.

Semua method mengembalikan `arang_core::Result`; tidak ada error type baru di
Lua. Error yang dipakai: `Error::Invalid` untuk transaksi aktif/range tidak
valid, `Error::NotFound` untuk undo/redo pada history kosong.

Invarian:

1. Satu `Transaction` yang di-commit menghasilkan **tepat satu** `Commit` di
   history, berapapun jumlah `Operation` di dalamnya.
2. Transaksi tanpa perubahan teks tidak menghasilkan commit dan tidak menaikkan
   `version`.
3. Nested transaction **flatten** ke transaksi terluar: inner `commit()`
   hanya menandai selesai, bukan push history. Ini mencegah helper Lua bikin
   undo step tambahan.
4. Cursor dan `modified` sebelum transaksi disimpan di `Commit` dan
   dikembalikan saat undo. Perpindahan cursor saja bukan edit dan tidak
   masuk history.
5. Transaksi tidak boleh hidup lintas tick event loop Lua. `Host::after_call`
   (`host.rs:411-418`) boleh menolak/melaporkan transaksi yang masih terbuka.
6. `version` dinaikkan **sekali per commit**, bukan sekali per operasi. Event
   `buffer:change` tetap satu per tick seperti sekarang.

### 4.3 `History` — struktur data dan aturan commit

```rust
pub struct Commit {
    pub id: CommitId,
    pub kind: CommitKind,
    pub ops: Vec<AppliedOperation>, // urutan apply
    pub cursor_before: Cursor,
    pub cursor_after: Cursor,
    pub modified_before: bool,
    pub modified_after: bool,
    pub tick: Tick,
    pub group: Option<GroupId>,
}

pub struct History {
    undo: VecDeque<Commit>, // ganti Vec::remove(0) di buffer.rs:285-287
    redo: VecDeque<Commit>,
    limit: usize,                  // 500, symetris untuk undo & redo
    last: Option<CommitMeta>,      // kind, tick, buffer id, group
    clock: Box<dyn Clock>,
}
```

Perilaku:

- `commit(tx)`: push ke `undo`, clear `redo`, simpan `last`. Kalau `undo.len() >
  limit`, pop_depan O(1). `redo` juga dibatasi `limit` dengan aturan sama.
- `undo()`: pop belakang `undo`, balikkan `ops` dalam urutan **reverse**, push
  commit yang bersangkutan ke `redo`, kembalikan `cursor_before` dan
  `modified_before`.
- `redo()`: pop belakang `redo`, apply `ops` urutan **original**, push balik ke
  `undo`.
- `undo`/`redo` mengembalikan `Result<bool>` di layer `Editor` untuk kompatibilitas
  dengan API sekarang (`editor.rs:344-360`, `api.rs:610-624`).
- Error saat undo/redo tidak boleh memakan commit: commit baru dikembalikan ke
  stack kalau restore gagal di tengah jalan.
- Commit yang baru dibuat selalu memutus coalescing (state `last` di-reset),
  sama seperti `restore()` sekarang men-reset `last_kind`/`last_edit`
  (`buffer.rs:299-300`).

### 4.4 `Snapshot` — kapan boleh, kapan tidak

```rust
pub struct Snapshot {
    text: Arc<str>, // atau handle engine-netral; Phase 1 boleh Rope
    cursor: Cursor,
    modified: bool,
    version: u64,
    source: SnapshotSource, // Baseline | Reset | Checkpoint | Test
}
```

**Boleh dipakai:**

- baseline saat buffer dibuat/dimuat (`buffer.rs:78-105`);
- reset eksplisit `set_text_clean()` (`buffer.rs:396-402`) — memang sudah
  berarti "buang history";
- reload dari disk yang dinyatakan non-undoable oleh pemanggil;
- checkpoint saat satu transaksi mengubah porsi besar dokumen (misal > 1/3
  panjang atau > ambang absolut) dan engine tidak bisa merepresentasikan
  inverse secara murah. **Satu snapshot per transaksi**, bukan per operasi;
- assertion test/fixture.

**Tidak boleh dipakai:**

- jalur edit biasa / typing (ini akar M2);
- sebagai pengganti grouping — snapshot tidak membuat `set_line` jadi satu
  undo step;
- sebagai efek samping `save()` (`buffer.rs:373-390`); normalisasi newline
  harus jadi operasi eksplisit atau tidak mengubah buffer sama sekali;
- pengganti `Commit` di history interaktif. Snapshot yang masuk history harus
  diberi `CommitKind::Checkpoint` supaya test bisa membedakannya.

Trade-off: inverse op lebih murah dan lebih cocok untuk swap engine, tapi
butuh disiplin urutan (apply forward, undo reverse) dan `Delete` harus
menyimpan teks yang dihapus. Snapshot lebih sederhana dan tahan terhadap bug
transformasi, tapi O(n) per edit. Pilihan: inverse op untuk jalur utama,
snapshot sebagai checkpoint eksplisit.

### 4.5 Clock — menggantikan `Instant::now()`

```rust
pub type Tick = u64;

pub trait Clock {
    fn tick(&self) -> Tick; // monotonic, disuplai host; bukan dinding waktu
}

pub const COALESCE_TICKS: Tick = 400; // interpretasi: ms bila SystemClock
```

- Implementasi produksi: adapter yang mengubah waktu monotonic sistem ke
  `u64` ms. Boleh tinggal di core untuk Phase 1, atau dipindah ke platform
  adapter sesuai A1/A2 — yang penting core tidak memanggil `Instant::now()`
  langsung.
- Implementasi test: `FakeClock` dengan `advance(n)`. Test mengontrol tick
  penuh; tidak ada `sleep`, tidak ada flakiness.
- Coalescing terjadi hanya kalau: `kind == Typing`, buffer sama, belum ada
  boundary eksplisit, `tick - last.tick <= COALESCE_TICKS`, dan `group` sama.
  `Command`/`Programmatic`/`Checkpoint` tidak pernah coalesce.
- Explicit `group` dari transaksi mengalahkan clock: semua op dalam group
  itu satu commit, titik. Clock hanya menentukan apakah commit baru boleh
  bergabung dengan commit sebelumnya.

---

## 5. Desain group/commit: `set_line` jadi satu transaksi

Alur yang diusulkan untuk `editor.rs:386-396`:

1. Resolusi buffer + clamp nomor baris seperti sekarang.
2. Sanitasi teks (`\n`/`\r` → spasi) tetap di sini, bukan di engine.
3. Hitung `at = line_to_char(line)` dan `len = line_char_len(line)` sekali
   (konversi lama di `buffer.rs:137-141`, `:129-131`).
4. Buka `Transaction::new(..., CommitKind::Command)`.
5. Satu panggilan `tx.replace(at, len, text)` → satu `AppliedOperation`.
6. `tx.commit()` → satu `Commit`; `version` naik sekali; `touch()` sekali.
7. Host melihat `content_revision` berubah dan emit satu `buffer:change`
   (`host.rs:411-418`).

Edge case yang harus tetap benar:

| Kasus | Operasi | Undo pertama |
|---|---|---|
| baris lama "abc" → "xyz" | `Replace` | kembali "abc" |
| baris lama "abc" → "" | `Delete` | kembali "abc" |
| baris lama "" → "abc" | `Insert` | kembali "" |
| nomor baris di luar rentang | clamp seperti `editor.rs:388` | tidak berubah |

Rollback: kalau `replace` gagal di tengah (engine baru, OOM, validasi),
`Transaction::abort` membalikkan op yang sudah diterapkan, tidak ada commit
yang masuk history, cursor dan `modified` kembali ke nilai awal.

Multi-buffer: `Transaction` boleh mengumpulkan op dari beberapa buffer;
`Commit` menyimpan `affected_buffers`. `undo(id)` dengan `id = Some` hanya
membalik bagian commit untuk buffer itu; `id = None` (active) memakai aturan
yang sama seperti sekarang. Phase 1 boleh membatasi transaksi pada satu buffer
dan menolak `Some(other)` dengan `Error::Invalid` — ini bukan pengecualian
terus-menerus, cuma batas implementasi awal.

---

## 6. Integrasi Lua — tanpa membocorkan Rust

### 6.1 Kompatibel (tidak ada perubahan API lama)

- `arang.buffer.set_line`, `insert`, `delete`, `set_lines`, `undo`, `redo`
  (`docs/API.md:57-71`, `api.rs:423-441`, `:458-467`, `:610-624`) tetap
  sama signature dan perilaku luarnya.
- Perubahan yang terlihat: `set_line` sebutuh **satu** `undo`, bukan dua.
  `runtime/arang/mode.lua:993-996` (`u` → `buf.undo()`) tidak perlu diubah.
- `buffer:change` tetap satu event per input tick, bukan satu per operasi
  internal.

### 6.2 API tambahan (additif, baru diimplementasikan Phase 1)

```lua
-- Semua panggilan arang.buffer.* di dalam closure masuk satu commit.
local commit_id = arang.buffer.transaction(function()
  arang.buffer.insert("foo")
  arang.buffer.set_line(1, "bar")
end)

-- Kind eksplisit: "typing" | "command" | "programmatic"
arang.buffer.transaction(function()
  -- ...
end, { kind = "command" })
```

Kontrak:

- Closure dipanggil sinkron dalam satu host call. Nested `transaction`
  flatten ke yang terluar.
- Kalau closure error, transaction di-abort (rollback), error diteruskan ke
  pemanggil. Tidak ada commit, tidak ada `buffer:change`.
- Return value: `commit_id` (integer opaque) atau `nil` kalau tidak ada
  perubahan. `commit_id` hanya untuk log/debug; `undo`/`redo` tetap
  berbasis buffer.
- Tidak ada API Lua untuk `Operation`, inverse, `Snapshot`, `Commit`, atau
  `Rope`. Tidak ada `begin()`/`end()` yang bisa menggantung lintas callback —
  closure dipilih supaya lifecycle jelas dan cocok dengan `Rc<RefCell<...>>`
  di `crates/arang-lua/src/shared.rs:12-21`.
- Tidak ada capability baru. Plugin yang sudah punya akses `buffer.edit`
  (lihat A3) bisa memakai transaction; grouping tidak menaikkan privilege.
- Nanti, ketika event typed (A6) masuk, `buffer:change` boleh membawa
  `commit_id` dan `kind` sebagai field tambahan. Phase 0 tidak mengubah
  event string sekarang.

---

## 7. Test yang wajib ada

Semua test memakai dependency yang sudah ada (std + ropey + mlua). Tidak ada
`proptest`, `criterion`, atau crate baru di Phase 0.

| Test | Lokasi | Yang dibuktikan |
|---|---|---|
| `set_line_is_one_undo_step` | `crates/arang-core/src/editor.rs` (unit) | "abc" → set_line("xyz") → undo = "abc"; redo = "xyz". Menangkap M1. |
| `set_line_empty_and_newline_cases` | sama | Kasus baris kosong / teks kosong / `\n` jadi spasi tetap satu step. |
| `transaction_rollback_on_error` | `crates/arang-core/src/buffer.rs` atau modul `history` | Op kedua gagal → teks, cursor, `modified`, history tidak berubah. |
| `nested_transactions_flatten` | sama | Dua transaction bersarang → `history_depth()` naik 1. |
| `coalescing_uses_fake_clock` | modul `history` | tick 0 `"a"` + tick 100 `"b"` → 1 step; tick 0 + tick 500 → 2 step. Ulangi 100× hasil identik. Menangkap M3. |
| `commit_increments_version_once` | `editor.rs` | `set_line` menaikkan `buffer.version` tepat 1; host emit satu `buffer:change`. |
| `history_limit_evicts_front` | modul `history` | 501 commit → panjang 500, oldest hilang, undo ke-500 tidak panic. |
| `redo_limit_is_symmetric` | modul `history` | redo tidak tumbuh tanpa batas. |
| `save_normalization_is_explicit` | `buffer.rs` | Tidak ada mutasi `rope` senyap; kalau tetap ada, harus tercatat sebagai `CommitKind::Programmatic`. |
| `property_undo_redo_roundtrip` | modul `history` | PRNG deterministik (LCG std-only), 1000 seed × 40 op: text == shadow model tiap langkah; undo semua == initial; redo semua == final; interleaved undo/redo cocok dengan model stack. Termasuk Unicode, emoji, CRLF. |
| `lua_transaction_groups_edits` | `crates/arang-lua/tests/runtime.rs` | Dua edit dalam closure → satu undo di Lua. |
| `lua_transaction_error_leaves_buffer_untouched` | sama | Closure error → teks lama utuh, history depth tidak berubah. |

Catatan property test: pakai `Vec<char>` sebagai shadow model, bukan `String`
byte slice, supaya offset dan Unicode sejalan dengan kontrak char index.
Generator harus menyertakan insert/delete/replace pada offset acak, termasuk
offset di luar rentang untuk menguji clamp/error. Seed dicetak saat gagal
supaya kasus bisa direproduksi. `proptest` boleh diusulkan kemudian, tapi
tidak dipasang di Phase 0.

---

## 8. Urutan migrasi (Phase 1, tanpa crate baru)

1. Tambah modul `crates/arang-core/src/history.rs` (masih di dalam
   `arang-core`, bukan crate ke-21) berisi `Operation`, `AppliedOperation`,
   `Commit`, `History`, `Clock`, `FakeClock`.
2. Perkenalkan `Clock`/`Tick`; ganti `Instant::now()` di `buffer.rs:277` dan
   `COALESCE` (`buffer.rs:49`) dengan `COALESCE_TICKS`.
3. Ubah edit methods `Buffer` supaya lewat `Transaction`; ganti `Vec` history
   dengan `VecDeque`.
4. Ubah `Editor::set_line` ke satu `Replace`; pastikan `version` naik sekali.
5. Tulis test core dari §7 sebelum menyentuh Lua.
6. Tambah `arang.buffer.transaction(fn)` di `api.rs` + guard di
   `host.rs:411-418`.
7. Tulis test runtime Lua.
8. Baru setelah itu hubungkan dengan trait `TextEngine` dari A4 untuk
   benchmark; contract `Operation` sengaja dibuat engine-netral.

Urutan ini menjaga editor lama tetap jalan: langkah 1-5 tidak mengubah
perilaku kecuali jumlah undo step `set_line` (perbaikan yang memang diminta).

---

## 9. Hubungan dengan task lain

- **A1** — kontrak ini tinggal di `Kernel`; `Clock` produksi boleh jadi
  bagian Platform Abstraction. Tidak ada ketergantungan ke `ratatui`/`mlua`.
- **A2** — `Clock` trait mengurangi pemakaian `std::time` di core; `Arc<str>`
  masih butuh `alloc`, jadi `no_std` tetap riset (lihat A2).
- **A3** — transaction memakai capability `buffer.edit` yang sudah ada;
  tidak membuka jalan filesystem/shell baru.
- **A4** — `Operation` memakai char offset + teks, bukan `ropey::Rope`,
  supaya Rope dan Piece Table bisa di-swap. Benchmark harus mengukur
  aplikasi `Operation`, bukan clone snapshot.
- **A6** — `buffer:change` tetap satu per tick; kelak bisa jadi typed event
  dengan field `commit_id`/`kind`.
- **A10** — test deterministik clock dan property undo/redo masuk ke
  checklist regression strategy.

---

## 10. Risiko dan rekomendasi untuk orchestrator

1. **Perilaku undo berubah (disengaja).** `set_line` yang dulunya butuh dua
   undo sekarang satu. Ini perbaikan, tapi perlu dicatat di changelog saat
   implementasi Phase 1 supaya tidak dianggap regresi.
2. **`save()` masih mutasi senyap.** `buffer.rs:378-384` belum disentuh Phase 0.
   Putuskan: normalisasi newline hanya di writer, atau jadi commit eksplisit.
3. **Multi-buffer transaction belum diimplementasikan.** Kontrak sudah
   disiapkan, Phase 1 boleh menolaknya dulu dengan `Error::Invalid`.
4. **`Arc<str>` vs `String`.** `Arc` menghindari clone teks saat inverse
   disimpan, tapi menambah referensi counted. Untuk file kecil ini overhead
   kecil; untuk edit sangat besar, ukur di benchmark A4 sebelum mengunci.
5. **Coalescing window masih ms.** `Tick = u64` dan `COALESCE_TICKS = 400`
   menjaga UX typing yang sekarang; test memakai fake clock, jadi tidak
   bergantung pada waktu nyata. Kalau host später pakai tick event count
   bukan ms, konstanta harus dikalibrasi ulang — jangan diam-diam berubah.
6. **Tidak ada dependency baru yang dipasang.** `proptest`/`criterion`
   hanya rekomendasi; harness property test std-only cukup untuk Phase 1.

---

## 11. Checklist penerimaan yang tersentuh

- [x] Text correctness / integrity — kontrak inverse op + test property.
- [x] Undo/redo konsisten — satu commit = satu undo step, aturan reverse.
- [x] Lua mengendalikan perilaku lewat API — closure transaction, tanpa
      kebocoran implementasi Rust.
- [x] Performa terukur — clone snapshot dikeluarkan dari jalur edit; A4
      mengukur engine yang sebenarnya.
- [ ] Implementasi aktual — sengaja tidak dilakukan di Phase 0.
