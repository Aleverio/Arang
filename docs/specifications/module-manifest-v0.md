# Module Manifest v0 — spesifikasi interoperabilitas

**Status:** draft Phase 0. Spesifikasi ini belum diimplementasikan dan tidak mengubah kode, bind, atau dependency mana pun.  
**Pemilik keputusan:** Arang Phase 0 (task A9). Bagian capability mengikuti A3; bagian command/event mengikuti A6.  
**Tujuan:** format manifest yang bisa dipakai implementasi loader mana pun, tanpa package manager wajib.

---

## 1. Ruang lingkup dan istilah

- **Modul**: satu unit distribusi yang bisa diaktifkan/dinonaktifkan. Bisa berupa plugin, runtime alternatif, komponen (syntax, picker), theme, atau dukungan bahasa.
- **Manifest**: file `arang-module.toml` di direktori modul. Isinya metadata + deklarasi, **bukan** kode dan **bukan** jaminan keamanan.
- **Host**: pihak yang membaca manifest, memvalidasi, memutuskan grant, dan memanggil hook. Host resmi adalah `arang-lua`, tapi spesifikasi ini tidak mengharuskannya.
- **Produksi vs konsumsi**: modul mendeklarasikan `requested`; host yang memutuskan `granted`. Manifest tidak pernah berisi `granted` karena itu kebijakan host.

Yang **tidak** diatur di sini: cara mengunduh modul, format registry, format lockfile, tanda tangan kriptografi, dan mekanisme pembayaran. Itu wilayah komunitas.

## 2. Keadaan sekarang (bukti kode)

| Fakta | Bukti |
|---|---|
| Versi host = `0.1.1`; Lua = 5.4 via mlua | `Cargo.toml:6`, `Cargo.toml:15` |
| `arang.version` diambil dari `CARGO_PKG_VERSION`, `arang.api_version` angka tetap `1` | `crates/arang-lua/src/api.rs:17-18` |
| Plugin di-scan sebagai `*.lua` di `<config>/plugins`, diurutkan, lalu dieksekusi satu per satu | `crates/arang-lua/src/host.rs:161-177` |
| `package.path` mencakup config, `config/plugins`, project `.arang`, dan runtime | `crates/arang-lua/src/host.rs:99-119` |
| `arang.fs.read/write/exists/is_dir/list/walk` memakai path apa adanya tanpa batas | `crates/arang-lua/src/api.rs:701-855` |
| `:lua` dan `:source` mengeksekusi chunk arbitrer | `runtime/arang/mode.lua:781-800` |
| Registry `__arang` global: `commands`, `hooks`, `overlays`, `prompts`, `ui`; ID global monoton | `crates/arang-lua/src/prelude.rs:6-19` |
| Command di-register/dicari/remove lewat tabel global Lua, tanpa schema argumen | `crates/arang-lua/src/api.rs:977-1044`, `crates/arang-lua/src/prelude.rs:40-51` |
| Event masih string: `arang.on/off/emit`, host emit `buffer:change` dengan integer ID | `crates/arang-lua/src/api.rs:27-48`, `crates/arang-lua/src/host.rs:411-418` |
| Kernel hanya punya `Action { name, args }`, bukan descriptor command | `crates/arang-core/src/keymap.rs:9-42` |
| Config dir, plugin dir, dan flag CLI menentukan sumber modul | `crates/arang/src/lib.rs:23-35`, `crates/arang/src/lib.rs:122-150` |
| Tidak ada crate `toml` di lockfile; `semver`/`serde` hanya transitif | `Cargo.lock` (tidak ada entri `name = "toml"`; entri `semver` dan `serde` ada) |

**Konsekuensi:** manifest v0 bersifat **additif**. Plugin lama `plugins/*.lua` tetap jalan seperti sekarang (tidak ada bind yang diubah). Manifest baru tidak otomatis membuat `arang.fs` aman; enforcement capability adalah kerja A3/host.

## 3. Format file

- Nama: `arang-module.toml`, satu file per modul, UTF-8, TOML 1.0.
- Kunci memakai `snake_case`. Field yang tidak dikenal **ditolak**, kecuali berada di bawah namespace `[x.<vendor>]` (diabaikan implementasi lain).
- Path relatif terhadap direktori manifest. `entry` wajib relatif dan tidak boleh mengandung `..`.
- Semua field bertipe string, array of string, atau tabel seperti ditulis di bawah. Tidak ada ekspresi/evaluasi di manifest.

### 3.1 Field

Tujuh kelompok yang harus ada di format ini: **identity** (`module.id`), **version** (`module.version`), **dependency declarations** (`dependencies.*`), **API contract range** (`api.contract` + `api.min_host`/`api.max_host`), **capability declarations** (`capabilities.*`), **compatibility metadata** (`compatibility.*`), dan **lifecycle hooks** (`lifecycle.*`).

| Field | Wajib | Tipe / aturan | Fungsi |
|---|---|---|---|
| `schema` | ya | literal `arang/module-manifest/v0` | Versi spesifikasi; beda nilai → ditolak |
| `module.id` | ya | identifier unik, lowercase, dotted, ≤128 char | Identitas. `arang.*` reserved untuk modul resmi |
| `module.name` | ya | string, ≤80 char | Nama tampilan, boleh Bahasa Indonesia |
| `module.version` | ya | SemVer 2.0.0 tanpa prefix `v` | Versi modul |
| `module.kind` | ya | `plugin` / `runtime` / `component` / `theme` / `language` | Menentukan jalur aktivasi |
| `module.entry` | ya | path relatif ke file Lua | Titik masuk; hook dirujuk sebagai fungsi yang diekspor entry ini |
| `module.description` | tidak | string | Keterangan singkat |
| `module.authors` | tidak | array string | Credit |
| `module.license` | ya | SPDX identifier | Contoh `Apache-2.0`, `MIT` |
| `module.homepage`, `module.repository` | tidak | URL | Metadata, tidak dipakai loader |
| `api.contract` | ya | `lua-api-v0` untuk Phase 0 | Kontrak runtime/API, bukan angka `api_version` |
| `api.min_host`, `api.max_host` | ya | SemVer requirement | Rentang versi host yang didukung; `max_host` wajib |
| `api.lua` | tidak | `5.4` di Phase 0 | Versi Lua yang diharapkan |
| `dependencies.<id>.version` | ya per entri | SemVer requirement | Ketergantungan; kunci = `module.id` |
| `dependencies.<id>.optional` | tidak | bool, default `false` | `true` → boleh degradasi kalau tidak ada |
| `dependencies.<id>.purpose` | tidak | string | Alasan, dipakai pesan error |
| `capabilities.requested` | tidak | array nama capability | Hak yang diminta; **default deny** bila kosong |
| `capabilities.scopes.<name>` | tidak | tabel | Parameter scope, mis. prefix untuk `fs.read`/`fs.write`/`fs.list` |
| `compatibility.profiles` | tidak | array `full`/`minimal`/`lightweight`/`embedded`/`development` | Profil build yang didukung (PRD §10) |
| `compatibility.platforms` | tidak | array `linux`/`macos`/`windows`/`embedded` | Target yang didukung |
| `compatibility.replaces`, `compatibility.conflicts` | tidak | array `module.id` | Negosiasi antar modul alternatif |
| `lifecycle.<hook>` | tidak | nama fungsi di `entry`, mis. `M.on_load` | Hook; tidak boleh inline Lua |
| `provides.commands.<name>` | tidak | tabel `{ args = [...], capability = "..." }` | Metadata command untuk A6/discovery |
| `provides.events.<name>` | tidak | tabel `{ args = [...] }` | Metadata event typed untuk A6 |
| `x.<vendor>.*` | tidak | bebas | Extension namespace; diabaikan host resmi |

Nama capability yang dipakai di dokumen ini sudah diselaraskan dengan A3 pada perapian ini: `fs.read`, `fs.write`, `fs.list`, `fs.cwd`, `shell.exec`, `runtime.load`, `config.write`, `buffer.edit`, `command.register`, `ui.overlay`, dan event kustom namespaced (`event.emit:*` / `event.subscribe:*` dengan event bernama `<module.id>:<event>`, mis. `statusclock:tick`, `syntax:rules:changed`). Default deny untuk plugin biasa: `fs.read`, `fs.write`, `fs.list`, `fs.cwd`, `shell.exec`, `runtime.load`, `config.write`. `buffer.edit`, `command.register`, `ui.overlay`, dan event sendiri namespaced default **bukan** deny (tidak semua sistem event: butuh izin eksplisit). Capability di luar daftar ini tidak digunakan; nama baru diurusi lewat A3, bukan di sini.

### 3.2 Contoh minimal — modul komunitas

Contoh ilustratif, bukan modul yang sudah ada di repo:

```toml
schema = "arang/module-manifest/v0"

[module]
id = "com.example.statusclock"
name = "Status Clock"
version = "0.1.0"
kind = "plugin"
entry = "init.lua"
description = "Jam di statusline"
license = "MIT"

[api]
contract = "lua-api-v0"
min_host = "0.1.1"
max_host = "<0.2.0"
lua = "5.4"

[dependencies]
"arang.syntax" = { version = ">=0.1, <0.2", optional = true }

[capabilities]
requested = ["command.register", "event.subscribe:*", "ui.overlay"]

[compatibility]
profiles = ["full", "minimal", "development"]
platforms = ["linux", "macos", "windows"]

[lifecycle]
on_activate = "M.on_activate"
on_unload = "M.on_unload"

[provides.commands]
"statusclock.toggle" = { args = [], capability = "command.register" }

[provides.events]
"statusclock:tick" = { args = ["epoch:int"] }

[x.example]
update_url = "https://example.invalid/arang-modules.json"
```

### 3.3 Contoh — modul resmi (referensi)

Modul resmi adalah implementasi referensi, bukan satu-satunya pilihan. Contoh ini "membungkus" `runtime/arang/syntax.lua` yang sekarang di-`require` dari `runtime/init.lua:19`; saat ini **belum** punya manifest:

```toml
schema = "arang/module-manifest/v0"

[module]
id = "arang.syntax"
name = "Syntax highlighting (referensi)"
version = "0.1.0"
kind = "component"
entry = "syntax.lua"
description = "Aturan highlight bawaan"
license = "Apache-2.0"

[api]
contract = "lua-api-v0"
min_host = "0.1.1"
max_host = "<0.2.0"
lua = "5.4"

[dependencies]

[capabilities]
requested = ["event.subscribe:*"]

[compatibility]
profiles = ["full", "minimal"]
platforms = ["linux", "macos", "windows"]

[lifecycle]
on_activate = "M.setup"
on_unload = "M.teardown"

[provides.events]
"syntax:rules:changed" = { args = ["filetype:string"] }
```

Prefix `arang.` sengaja dilindungi: host menolak modul komunitas yang mengklaimnya, supaya tidak menyamar sebagai komponen resmi.

## 4. Validasi saat load

Host wajib menolak modul sebelum mengeksekusi `entry` kalau ada satu saja aturan ini terlanggar:

1. `schema` tidak persis `arang/module-manifest/v0`.
2. `module.id` tidak cocok pola `^(arang|[a-z0-9-]+)(\.[a-z0-9-]+)+$`, duplikat dengan modul aktif, atau memakai `arang.*` tanpa penanda resmi.
3. `module.version` bukan SemVer valid; `api.max_host` tidak ada; `min_host`/`max_host` tidak bisa di-parse.
4. `api.contract` tidak termasuk kontrak yang didukung host (Phase 0: hanya `lua-api-v0`).
5. Versi host di luar `[min_host, max_host)`; `api.lua` tidak cocok dengan Lua host.
6. Dependensi wajib tidak terpenuhi, ada siklus, atau modul bergantung pada dirinya sendiri.
7. Capability yang diminta tidak dikenal / tidak bisa diberikan host. Opsi `optional = true` pada dependensi tidak otomatis membuat capability opsional — itu lewat kebijakan A3.
8. `entry` keluar dari direktori modul atau hook tidak resolvable menjadi fungsi setelah `require`.
9. ID command di `provides.commands` bentrok dengan command aktif lain; nama event tidak diawali segmen `module.id` (disarankan, bukan hard error di v0).
10. Field tidak dikenal di luar `[x.<vendor>]`.

Error harus menyebut field yang salah dan alasannya. Kalau nanti diimplementasikan di Rust, pakai `arang_core::Result` / error type baru di crate extension (RULES: kontrak teknis minimal), bukan `panic!` atau string error mentah.

## 5. Lifecycle dan cleanup

Urutan: **load → activate → suspend → resume → unload**. `suspend`/`resume` boleh berulang; `unload` terminal (harus `load` ulang untuk aktif lagi).

| Fase | Host melakukan | Modul melakukan |
|---|---|---|
| `load` | Baca + validasi manifest, resolusi dependensi, hitung grant capability. Belum jalankan kode modul. | — |
| `activate` | `require(entry)`, panggil `lifecycle.on_activate`, daftarkan command/hook/overlay/keymap dengan **owner tag**. | Pasang hook, command, keymap; jangan menyentuh file di luar scope. |
| `suspend` | Nonaktifkan hook/keymap/overlay milik owner, panggil `on_suspend`. Simpan state. | Hentikan kerja aktif, jangan buka file baru. |
| `resume` | Aktifkan kembali, panggil `on_resume`. | Pulihkan state. |
| `unload` | Panggil `on_unload`, lalu verifikasi registry owner kosong. | Cabut semua yang dipasang. |

Cleanup yang wajib dibuktikan (API hari ini ada di kolom kanan):

| Yang dipasang | Cara cabut sekarang |
|---|---|
| Command | `arang.cmd.remove` — `crates/arang-lua/src/api.rs:1012-1020` |
| Hook/event | `arang.off(id)` — `crates/arang-lua/src/api.rs:35-42` |
| Overlay | `arang.ui.remove_overlay(id)` — `docs/API.md:115` |
| Keymap | `arang.key.unbind` / `arang.key.clear` — `docs/API.md:88-95` |
| Prompt callback | batalkan prompt aktif — `docs/API.md:117-118` |
| Timer/job | **belum ada API**; ini kontrak untuk A7, bukan klaim saat ini |

Risiko konkret: `__arang.commands`/`hooks`/`overlays` saat ini global dan ID-nya monoton tanpa owner (`crates/arang-lua/src/prelude.rs:6-19`, `:40-63`, `:85-95`). Tanpa owner tag, host tidak bisa membuktikan "registry owner kosong" setelah unload. Itu perubahan host yang diperlukan saat implementasi, **bukan** tanggung jawab penulis modul dan **bukan** bagian Phase 0.

Aturan kegagalan: kalau `on_activate` gagal, host harus melakukan rollback (hapus semua yang sudah didaftarkan owner itu) dan melaporkan satu error. Modul lain yang sudah aktif tidak boleh ikut mati. Error hook sudah di-throttle per nama di `crates/arang-lua/src/host.rs:431-447`; itu *error containment*, bukan jaminan isolasi (lihat A3).

## 6. Migrasi dari plugin lama

- Plugin `plugins/*.lua` tanpa manifest tetap dimuat lewat jalur lama (`crates/arang-lua/src/host.rs:161-177`) dan ditandai `unmanaged` di log.
- Modul dengan manifest memakai jalur terkelola. Keduanya boleh berdampingan di v0.
- `unmanaged` **tidak** diberi capability baru; ia memakai perilaku yang sudah ada hari ini. Ini keputusan kompatibilitas sengaja: tidak mengubah bind lama (RULES).
- Saat capability enforcement aktif (setelah A3), jalur `unmanaged` bisa dikunci lewat flag host baru — tambahan, bukan penghapusan jalur lama.

## 7. Non-goal dan batas klaim

- Manifest **bukan** sandbox. `arang.fs` masih tanpa batas path (`crates/arang-lua/src/api.rs:701-855`) dan `:lua`/`:source` masih arbitrer (`runtime/arang/mode.lua:781-800`).
- Manifest **bukan** bukti modul aman. Itu domain A3 + kebijakan host.
- Tidak ada package manager resmi, tidak ada registry wajib, tidak ada format lockfile wajib. Spesifikasi ini cukup untuk implementasi alternatif membuat alatnya sendiri.
- Belum ada parser TOML di dependency worktree; kalau implementasi nanti butuh, itu rekomendasi dependency terpisah dan **tidak dipasang** di Phase 0.

## 8. Hubungan dengan dokumen lain

- **A3** (`docs/architecture/security-extension-isolation.md`): pemilik taksonomi capability, default deny, dan boundary. Manifest hanya mendeklarasikan permintaan.
- **A6** (`docs/architecture/event-command-contract.md`): pemilik descriptor command/event typed. `provides.commands` dan `provides.events` di sini adalah metadata yang dikonsumsi kontrak itu.
- **`docs/specifications/compatibility-policy.md`**: aturan kapan host menerima atau menolak manifest ini, dan jalur migrasi saat kontrak berubah.
- **PRD §8**: spesifikasi terbuka untuk implementasi alternatif; komponen resmi = referensi, bukan monopoli.
