# Compatibility Policy v0 — kebijakan kompatibilitas

**Status:** draft Phase 0, mengikuti keputusan PRD **Redesign**. Belum mengubah kode, bind, atau dependency.  
**Pasangan dokumen:** `docs/specifications/module-manifest-v0.md` (format), A3 (capability), A6 (command/event).

---

## 1. Prinsip

1. **Redesign, bukan stability promise.** PRD v0.2 menetapkan strategi kompatibilitas *Redesign* (`PRD.md:87`) dan fase awal bukan stabilisasi API (`PRD.md:198`). Karena itu tidak ada janji bahwa `arang.api_version = 1` adalah kontrak kekal.
2. **Kontrak tertulis yang menentukan, bukan angka introspection.** Yang dijanjikan host adalah `api.contract` + `api.min_host`/`api.max_host` di manifest plus dokumentasi `docs/API.md` untuk contract itu.
3. **Tolak lebih awal, jangan aktifkan setengah.** Modul yang tidak cocok ditolak sebelum `entry` dieksekusi. Tidak ada "coba jalan, nanti error".
4. **Core tetap netral.** `arang-core` tidak boleh bergantung pada Lua, TUI, atau filesystem (RULES). Adapter kompatibilitas diletakkan di host/Lua layer.
5. **Implementasi alternatif boleh.** Spesifikasi ini mengatur *kapan* modul diterima, bukan *siapa* yang boleh mengimplementasikan loader.

## 2. Fakta yang jadi baseline

| Fakta | Bukti |
|---|---|
| Versi workspace/host `0.1.1` | `Cargo.toml:6` |
| `arang.version = env!("CARGO_PKG_VERSION")`, `arang.api_version = 1` (hardcoded) | `crates/arang-lua/src/api.rs:17-18` |
| `docs/API.md` mendokumentasikan keduanya tanpa janji stabil | `docs/API.md:14-23` |
| Runtime Lua 5.4, vendored via mlua | `Cargo.toml:15` |
| Command registry = tabel Lua global; event = string; hook ID global | `crates/arang-lua/src/api.rs:27-48`, `:977-1044`, `crates/arang-lua/src/prelude.rs:6-19` |
| Host emit `buffer:change` dengan argumen integer ID | `crates/arang-lua/src/host.rs:411-418` |
| Plugin di-eksekusi dari file `.lua` tanpa metadata | `crates/arang-lua/src/host.rs:161-177` |
| Tidak ada crate `toml` di lockfile; `semver`/`serde` transitif | `Cargo.lock` |

`api_version = 1` hari ini adalah **penanda era API**, bukan nomor kontrak yang bisa di-`if` oleh modul. Angka itu bisa tetap `1` sementara payload event berubah; oleh karena itu modul harus menanyakan kontrak/range host, bukan menebak dari angka ini.

## 3. Tiga lapis versi yang berbeda

| Lapis | Contoh | Siapa menentukan | Aturan |
|---|---|---|---|
| Versi host | `0.1.1` | workspace `Cargo.toml:6` | SemVer 2.0.0; untuk era 0.x, bump minor **boleh** memecah kontrak |
| Versi modul | `0.1.0` | penulis modul | SemVer 2.0.0; perilaku mengikuti contract yang dideklarasikan |
| Versi kontrak API | `lua-api-v0` (Phase 0) | Arang + komunitas lewat spesifikasi | `v0` = eksperimental, boleh breaking; `v1` = baru dijanjikan stabil setelah Phase 6 |

`arang.api_version = 1` tidak masuk tabel ini. Ia tetap ada untuk kompatibilitas introspection, tetapi **dilarang** dipakai sebagai syarat cabang logika di modul. Kalau host kelak menambahkan field baru (mis. `arang.api.contract`), itu adalah **penambahan**, bukan penggantian `api_version`.

## 4. Aturan penerimaan modul

Host menerima modul hanya kalau semua pemeriksaan lolos:

```text
1. schema == "arang/module-manifest/v0"
2. api.contract termasuk daftar kontrak yang didukung host
3. versi host >= api.min_host dan < api.max_host
4. api.lua cocok dengan Lua host (Phase 0: 5.4)
5. semua dependency wajib terpenuhi; tidak ada siklus; tidak ada ID duplikat
6. semua capability yang diminta dikenal DAN bisa diberikan host (A3)
7. compatibility.profiles/platforms mencakup profil & platform aktif
8. provides.commands tidak bentrok dengan command aktif lain
9. lifecycle hook resolvable; entry tidak keluar dari direktori modul
10. field tidak dikenal hanya boleh di bawah [x.<vendor>]
```

Detail aturan 1–10 ada di `docs/specifications/module-manifest-v0.md:165` (bagian "Validasi saat load"). Kegagalan nomor berapa pun → modul ditolak seluruhnya, bukan diaktifkan sebagian. Error wajib menyebut field, nilai, dan alasan.

Kalau aturan ini diwujudkan dalam kode, kembalikan `arang_core::Result`/`Error` yang sudah ada atau error type baru yang jelas di crate extension (RULES). Jangan `panic!`.

### 4.1 Capability dan degradasi

- Default = **deny**. `capabilities.requested` kosong berarti modul mendapat nol hak baru.
- Host boleh memberikan lebih sedikit dari yang diminta hanya kalau A3 menyatakan capability itu opsional untuk modul tersebut. Kalau tidak, tolak.
- Modul tidak boleh memakai API yang butuh capability yang tidak diberikan. Pelanggaran = suspend + error, bukan fallback diam-diam.
- `arang.fs.read/write` saat ini tanpa batas path (`crates/arang-lua/src/api.rs:701-855`); sampai ada enforcement, deklarasi `fs.read`/`fs.write`/`fs.list` di manifest **hanya metadata**, bukan perlindungan.


| Capability | Default plugin biasa |
|---|---|
| `fs.read` | Deny — prefix yang diizinkan |
| `fs.write` | Deny — prefix yang diizinkan |
| `fs.list` | Deny — prefix yang diizinkan |
| `fs.cwd` | Deny |
| `shell.exec` | Deny |
| `runtime.load` | Deny |
| `config.write` | Deny |
| `buffer.edit` | Allow — terbatas buffer milik plugin |
| `command.register` | Allow — namespace prefixed; jangan timpa command bawaan |
| `ui.overlay` | Allow — durasi/zona layar terbatas |
| `event.emit:*` / `event.subscribe:*` | Allow untuk event sendiri namespaced; event sistem butuh izin |
## 5. Jalur migrasi saat kontrak berubah

| Jenis perubahan | Contoh | Prosedur wajib |
|---|---|---|
| Additive, kompatibel | field manifest baru, command baru, event baru | Bump minor host; field lama tetap terbaca; modul lama tidak perlu diubah |
| Breaking di `v0` | payload `buffer:change` berubah dari integer jadi tabel | Tetap `lua-api-v0` **atau** naik ke `lua-api-v1`; naikkan `api.min_host`; catat di release note; host boleh memuat dua adapter kontrak dalam satu rilis transisi |
| Breaking di `v1` (setelah stabil) | rename field, hapus API | Butuh contract baru `lua-api-v2`; `v1` tetap didukung selama dua rilis minor host; pengumuman + log deprecated di kedua rilis |
| Deprecation | API lama masih jalan tapi akan dihapus | Tandai di `docs/API.md` + log host saat modul memakainya; beri `api.contract` pengganti; jangan hapus tanpa periode di atas |
| Penghapusan | API benar-benar hilang | Hanya setelah periode deprecasi; host menolak manifest lama dengan pesan yang menyebut pengganti |
| Perbaikan bug tanpa perubahan kontrak | private behavior host | Bump patch; modul tidak perlu deklarasi ulang |

Contoh konkret: `buffer:change` hari ini membawa integer ID buffer (`crates/arang-lua/src/host.rs:415`). Kalau kontrak baru membawa `{ id, revision }`, modul lama yang meminta `lua-api-v0` tetap menerima integer; modul baru menyatakan `lua-api-v1` dan menerima tabel. Host memilih bentuk payload **berdasarkan kontrak yang dideklarasikan**, bukan berdasarkan versi host atau `arang.api_version`.

Aturan shim: adapter kompatibilitas ditempatkan di `arang-lua`/host atau runtime Lua. `arang-core` tidak boleh mendapat dependency Lua/TUI karena shim (RULES + A1).

## 6. Interoperabilitas tanpa package manager wajib

- Siapa pun boleh menulis parser manifest, loader, resolver dependency, registry, atau package manager. Spesifikasi ini tidak memberi hak eksklusif ke komponen resmi.
- Tingkat kepatuhan yang bisa diklaim implementasi pihak ketiga:
  1. **Reader**: bisa membaca dan memvalidasi field sesuai bagian 4.
  2. **Loader**: bisa mengaktifkan/nonaktifkan modul dengan lifecycle yang benar.
  3. **Full host**: bisa menegakkan capability, kontrak, dan metadata A6.
- Dependency di manifest sengaja tidak punya field `source` wajib. Cara menemukan modul adalah urusan alat masing-masing; host resmi memakai direktori config/plugin yang sudah ada (`crates/arang/src/lib.rs:122-150`).
- Namespace `[x.<vendor>]` dipakai untuk metadata alat tertentu dan harus diabaikan implementasi lain.
- `api.contract` hari ini hanya mendefinisikan `lua-api-v0`. Kontrak runtime lain boleh ditambahkan kemudian lewat spesifikasi baru; daftar kontrak yang didukung host bersifat eksplisit, bukan "apa saja yang ada".
- Komponen resmi (`arang.*`) adalah referensi, bukan keharusan. Modul komunitas boleh menyediakan pengganti dengan ID sendiri dan `compatibility.replaces` bila ingin dinegosiasi host.

## 7. Hubungan dengan A3 dan A6

| Pihak | Kontrak ini mengambil apa | Catatan |
|---|---|---|
| A3 — isolation | Taksonomi capability, default deny, lifecycle cleanup | Manifest hanya `requested`; A3 yang memutuskan `granted`. Penting: recursion limit 16 + `xpcall` + throttling (`crates/arang-lua/src/prelude.rs:32-38`, `:65-79`, `crates/arang-lua/src/host.rs:431-447`) = *error containment*, bukan security containment |
| A6 — event/command | Descriptor typed event + command (id, args schema, capability) | Saat ini event masih string (`crates/arang-lua/src/api.rs:27-48`, `crates/arang-lua/src/host.rs:411-418`) dan command tanpa schema (`crates/arang-lua/src/api.rs:977-1044`). `provides.*` di manifest adalah metadata yang harus diverifikasi A6, bukan implementasi |
| Manifest v0 | Field `api.*`, `dependencies.*`, `compatibility.*`, `lifecycle.*` | Menjadi input bagi kebijakan ini |

A6 juga akan mengganti subscription ID global (`crates/arang-lua/src/prelude.rs:53-63`) dengan subscription ber-owner. Itu prasyarat agar `on_unload` benar-benar bisa mencabut hook; sebelum itu, cleanup hanya bisa diasumsikan.

## 8. Matriks uji kompatibilitas (untuk Phase 1)

| Kasus | Harapan |
|---|---|
| `contract = "lua-api-v1"` sementara host hanya mendukung `v0` | Ditolak sebelum `entry` jalan; error menyebut kontrak yang didukung |
| Versi host `0.2.0`, `max_host = "<0.2.0"` | Ditolak |
| `min_host` lebih tinggi dari versi host | Ditolak |
| Dependency wajib tidak ada | Ditolak; dependency `optional = true` → dilanjutkan dengan degradasi tercatat |
| Siklus A → B → A | Ditolak dengan rantai siklus di pesan error |
| Capability tidak dikenal / tidak bisa diberikan | Ditolak; tidak ada grant diam-diam |
| Profil `embedded` menjalankan modul yang hanya mendukung `full` | Ditolak |
| Dua modul daftarkan command name sama | Modul kedua ditolak, modul pertama tetap aktif |
| `on_activate` melempar error | Rollback semua pendaftaran owner itu; modul lain tetap aktif |
| `on_unload` selesai | Registry owner kosong (command, hook, overlay, keymap); kalau tidak, log.error + tandai modul dirty |
| `api_version = 1` berubah pada host tapi contract sama | Modul tidak berubah perilaku; ini harus terbukti lewat test |

Test di atas deterministik dan tidak memerlukan dependency baru. Hindari path temp berbasis PID kalau harness nanti paralel (catatan A10 soal `crates/arang-lua/tests/runtime.rs:135-174`).

## 9. Keputusan dan trade-off

| Keputusan | Alasan | Trade-off |
|---|---|---|
| TOML, bukan YAML | Cocok dengan ekosistem Rust; tidak butuh parser YAML baru | crate `toml` belum ada di lockfile → harus ditambahkan saat implementasi (rekomendasi, tidak dipasang di Phase 0) |
| Contract ID + rentang host, bukan angka `api_version` | `api_version = 1` hardcoded (`crates/arang-lua/src/api.rs:18`) dan tidak bisa dipakai sebagai janji | Butuh tabel mapping contract→host; lebih ribet tapi jujur |
| Validasi ketat, extension lewat `[x.*]` | Modul salah lebih baik ditolak daripada merusak state | Penulis modul harus mengikuti schema persis |
| Manifest opsional, plugin lama tetap jalan | RULES melarang mengubah bind lama; Phase 0 audit saja | Ada dua jalur kode sampai migrasi selesai |
| Default deny capability | Ekstensi komunitas tidak otomatis tepercaya (PRD §14, A3) | Beberapa plugin lama perlu deklarasi tambahan saat jalur terkelola diwajibkan |
| Tidak ada package manager wajib | PRD §8.4 | Resolusi dependency bisa berbeda antar implementasi; interoperabilitas bergantung pada ID + SemVer yang konsisten |

## 10. Ringkasan untuk orchestrator

- Jangan menjanjikan stabilitas `api_version = 1`: itu angka era API, bukan kontrak.
- Pakai `api.contract` + `min_host`/`max_host` sebagai syarat terima modul.
- `v0` eksperimental: breaking change wajib lewat bump `min_host` dan release note; `v1` baru dapat jendela deprecasi dua minor.
- Semua enforce capability dan cleanup hook masih kerja A3/A6 + host; dokumen ini hanya kontrak, bukan klaim bahwa perilaku itu sudah ada.
