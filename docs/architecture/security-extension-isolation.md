# Security & Extension Isolation — Arang Phase 0

| Metadata | Value |
|---|---|
| Dokumen | `docs/architecture/security-extension-isolation.md` |
| Task | `a3-extension-isolation` |
| Status | Draft audit (Phase 0) |
| Tanggal | 2026-11-29 |
| Scope | Threat model plugin, skema capability, lifecycle, perbandingan boundary isolasi |

## 1. Ringkasan

Arang saatini menjalankan seluruh perilaku editor dalam satu runtime Lua tunggal yang langsung dijalankan oleh `Host` Rust. Plugin/config dimuat dari berkas sistem tanpa sandbox, dan API `arang.fs` memungkinkan akses path bebas ke seluruh sistem. Hal ini berarti ekstensikujuan komunitas (yang belum tentu tepercaya) punya kapasitas penuh terhadap berkas, proses (melalui chdir/cwd/loadfile), dan state editor lain. Dokumen ini mencatat ancaman berdasarkan kenyataan implementasi saat ini, merumuskan skema capability dengan default deny, menentukan lifecycle load→activate→suspend→unload, membandingkan 3 opsi boundary isolasi, dan membedaskan error containment dari security containment.

## 2. Lingkup dan asumsi

- Sumber kenyataan: kode di worktree ini (`crates/arang-lua/src/`, `runtime/arang/mode.lua`), tidak asumsi tentang direncana Phase 1+.
- Plugin = berkas `.lua` yang dimuat oleh host dari direktori plugin (config/plugins, project `.arang`, runtime, dan `plugin_dir` opsi).
- "Plugin biasa" = ekstensi pihak ketiga yang dijalankan oleh pengguna tanpa audit kode.
- Tidak ada perubahan kode ke repo dalam tugas ini; ini adalah dokumen audit/spec saja.
- Bahasa laporan: Bahasa Indonesia santai.

## 3. Threat model (berdasarkan kenyataan sekarang)

### 3.1 Titik terpapar

| Ancaman | Lokasi kode | Gambaran |
|---|---|---|
| Plugin dimuat otomatis dari direktori sistem | `crates/arang-lua/src/host.rs:161-177` | `plugin_dir` di-scan, semua `.lua` dijalankan via `load_file` tanpa tanda tangan/verifikasi. |
| `package.path` mencakup banyak direktori | `crates/arang-lua/src/host.rs:99-119` | Config dir, `config/plugins`, `.arang` di cwd, dan runtime dir. Plugin dapat `require` modul dari direktori ini tanpa batasan. |
| Eksekusi Lua arbitrer via CLI/runtime | `runtime/arang/mode.lua:781-800` | Command `:lua <chunk>` dan `:source <file>` menjalankan `load`/`loadfile` + `pcall`. Siapa pun yang dapat mengetik perintah dapat menjalankan kode bebas di proses editor. |
| API filesystem tanpa batas path | `crates/arang-lua/src/api.rs:701-855` | `arang.fs.read/write/exists/is_dir/list/walk/cwd/chdir/mkdir/abs` langsung memanggil `std::fs`/`std::env` tanpa sand path, allowlist, atau cek root kerja. |
| Registrasi command global tanpa capability | `crates/arang-lua/src/api.rs:977-1044` | `arang.cmd.register` menambahkan fungsi Lua ke tabel commands global; setiap plugin dapat mendaftarkan command dengan nama apa pun dan menjalankannya. |
| Hook/event global tunggal | `crates/arang-lua/src/prelude.rs:40-51`, `crates/arang-lua/src/host.rs:411-418` | Satu tabel hooks global; `buffer:change` dan event lain diemit ke semua pemandu tanpa scope per-plugin. |
| State Lua tunggal, tidak `Send` | `crates/arang-lua/src/shared.rs:12-21`, `crates/arang-lua/src/host.rs:57-64` | Satu instance `Lua` dibungkus `Rc<RefCell<...>>`; tidak ada isolasi antar plugin di dalam proses. |

### 3.2 Dampak jika plugin kompromi

Karena tidak ada boundary antara plugin, host, dan editor:

1. **Berkas**: baca/tulis sembarang path (`arang.fs.read`, `arang.fs.write`), termasuk konfigurasi sistem, kunci SSH, dan berkas editor lain.
2. **Proses/direktori kerja**: `arang.fs.chdir` + `arang.fs.cwd` mengubah cwd proses seluruh editor, yang memengaruhi resolusi path relatif untuk semua komponen.
3. **Editor**: overwrite command bawaan, tangkap semua event buffer/key, tambah overlay, modifikasi keymap, inject konten buffer sembarang.
4. **Proses host**: eksekusi chunk Lua arbitrer melalui `:lua`/`:source` berarti eksekusi kode setara dengan yang dilakukan oleh proses host itu sendiri (tidak ada sandbox proses).
5. **Kerugian data lain-plugin**: karena state tunggal, satu plugin dapat mengganggu state, command, atau overlay plugin lain.

## 4. Skema capability

Setiap capability memiliki ID, deskripsi, dan default untuk plugin biasa (default deny). Capability dicoret per-plugin melalui manifest (lihat A9) dan dipilih saat aktivasi.

| Capability | Default plugin biasa | Keterangan |
|---|---|---|
| `fs.read:<prefix>` | Deny | Baca berkas hanya di bawah prefix yang diizinkan. |
| `fs.write:<prefix>` | Deny | Tulis berkas hanya di bawah prefix yang diizinkan. |
| `fs.list:<prefix>` | Deny | Daftar direktori hanya di bawah prefix yang diizinkan. |
| `fs.cwd` | Deny | Baca/mengubah working directory proses. |
| `buffer.edit` | Allow (terbatas buffer milik plugin) | Edit buffer; buffer milik editor lain membutuhkan capability sendiri. |
| `command.register` | Allow (namespace prefixed) | Daftarkan command dengan id `plugin.nama`; tidak boleh menimpa command bawaan tanpa izin eksplisit. |
| `ui.overlay` | Allow | Tambah overlay UI; dibatasi durasi/zona layar. |
| `shell.exec` | Deny | Jalankan proses eksternal (belum ada API, tapi direncanakan). |
| `event.emit:*` | Allow (event sendiri) | Emit event dengan prefix plugin; event sistem membutuhkan izin. |
| `event.subscribe:*` | Allow (event sendiri) | Langgan event; event sistem membutuhkan izin. |
| `runtime.load` | Deny | Muat runtime/modul Lua tambahan. |
| `config.write` | Deny | Tuliskan konfigurasi editor. |

**Aturan default deny**: capability yang tidak secara eksplisit diizinkan dalam manifest plugin ditolak saat aktivasi. Plugin yang meminta capability berisiko harus menampilkan peringatan saat instalasi/aktivasi.

## 5. Lifecycle plugin

Setiap plugin melalui tahap berikut. State yang dialokasikan pada masing-masing tahap harus dibersihkan pada tahap sebelumnya saat unload/suspend.

```
load → activate → suspend → (resume) → unload
```

| Tahap | Apa yang terjadi | Apa yang harus dibersihkan saat keluar |
|---|---|---|
| **load** | Baca berkas `.lua`, validasi manifest, sandbox/compile. Tidak ada efek samping editor. | — |
| **activate** | Daftarkan hook, command, overlay, keymap, timer; muat buffer awal jika perlu. | Saat suspend/unload: hapus semua hook (id), command (id/nama), overlay (id), keymap yang didaftarkan, dan batalkan timer. |
| **suspend** | Nonaktifkan sementara tanpa membuang kode. | — |
| **resume** | Kembalikan hook/command/overlay yang sebelumnya dicabut. | — |
| **unload** | Buang semua state terkait plugin dari `__arang` (commands, hooks, overlays, prompts, ui hooks). | Semua: hook, command, overlay, keymap, timer, prompt, buffer terkait plugin. Tidak boleh ada orphan reference ke fungsi/plugin yang sudah dibuang. |

Contoh cleanup yang harus diimplementasi saat unload plugin `X`:

- `__arang.remove_hook(id)` untuk setiap hook yang didaftarkan.
- `__arang.commands[X.<cmd>] = nil` / `arang.cmd.remove`.
- `__arang.remove_overlay(id)`.
- Hapus entri keymap yang dimiliki plugin.
- Batalkan timer/interval yang dimiliki plugin.
- Hapus prompt pending yang dimiliki plugin.
- Jika plugin menyimpan referensi ke buffer lain, lepaskan referensi tersebut.

## 6. Perbandingan opsi boundary isolasi

| Opsi | Cara kerja | Kelebihan | Kekurangan | Rekomendasi Phase 1 |
|---|---|---|---|---|
| **A. Lua sandbox per-modul** | Satu proses Lua, setiap plugin dijalankan dengan `setfenv`/environment tabel terpisah, capability dicek di lapisan API Rust sebelum tindakan dieksekusi. | Mudah diimplementasi, overhead kecil, satu event loop, kompatibel dengan runtime Lua saat ini. | Tidak melindungi dari Lua yang membongkar environment (`_G`, `debug`), tidak mencegah penggunaan CPU/memori berlebih, satu panic/error bisa menurunkan seluruh proses. | **Direkomendasikan untuk Phase 1** sebagai langkah pertama: capability check di API + environment terpisah per plugin. |
| **B. Process isolation** | Setiap plugin dijalankan dalam proses terpisah, berkomunikasi dengan host melalui socket/stdio/JSON-RPC. | Isolasi proses sebenarnya (OS menciptakan boundary), crash plugin tidak membunuh editor, bisa dibatasi sumber daya oleh OS. | Overhead startup/memori, komunikasi lebih lambat, kompleksitas IPC tinggi, Rust `mlua` satu proses sulit dibagi tanpa rewriting signifikan. | Riset untuk Phase 2+, bukan Phase 1. |
| **C. WASM** | Plugin dikompilasi ke WASM, dijalankan dalam runtime WASM dengan capability host yang terbatas. | Sandbox memori yang kuat, portabel, bahasa plugin bebas (tidak hanya Lua). | Membutuhkan runtime WASM baru di Rust, API host harus dirancang ulang, ecosystem Lua saat ini tidak langsung kompatibel. | Riset jangka panjang; tidak untuk Phase 1. |

**Rekomendasi**: mulai dengan **A (Lua sandbox per-modul + capability check di API Rust)** untuk Phase 1 karena biaya migrasi terendah dan langsung menutupi ancaman utama (akses fs bebas, command tanpa batasan). Opsi B dan C dicatat sebagai riset, tidak diimplementasikan sekarang.

## 7. Error containment bukan security containment

Implementasi saat ini sudah memiliki mekanisme error containment, yang sering disalahpahami sebagai isolasi keamanan:

- **Recursion limit 16** pada `__arang.emit` (`crates/arang-lua/src/prelude.rs:65-79`): mencegah loop event tak terhingga, tetapi hanya membatasi kedalami emit, bukan mencegah plugin mencuri berkas.
- **`xpcall` + traceback** pada `__arang.safe` (`crates/arang-lua/src/prelude.rs:32-38`): menangkap error Lua agar editor tidak crash, tetapi error yang ditangkap tetap berada di dalam proses yang sama.
- **Hook error dedup** (`crates/arang-lua/src/host.rs:431-447`): `report_hook_error` mencatat setiap hook hanya sekali agar log tidak terflu, bukan membatasi akses plugin.

Kesimpulan: mekanisme di atas menjaga editor tetap berjalan saat plugin error, **tetapi tidak mencegah plugin berbuat berbahaya**. Security isolation membutuhkan boundary capability (bagian 4 dan 6), bukan hanya penanganan error.

## 8. Implikasi pengujian

Berikut harus diverifikasi sebelum capability enforcement diterapkan:

1. Plugin tidak dapat membaca berkas di luar prefix yang diizinkan (`arang.fs.read` dengan path traversal `../`).
2. Plugin tidak dapat menulis ke luar prefix yang diizinkan.
3. Plugin tidak dapat menimpa command bawaan editor tanpa izin eksplisit.
4. Unload plugin membersihkan semua hook/command/overlay/timer yang terdaftar (tidak ada orphan).
5. Event recursion limit masih aktif setelah capability layer ditambahkan.
6. Satu plugin yang error tidak menghentikan event plugin lain (xpcall tetap berfungsi).

Pengujian ini dilakukan dengan skenario Lua di dalam satu proses; tidak perlu dependency baru.

## 9. Risiko dan yang belum selesai

- Belum ada implementasi capability enforcement di kode; dokumen ini hanya spesifikasi dan threat model.
- Tidak ada format manifest plugin yang resmi (tergantung A9).
- Tidak ada tanda tangan/verifikasi berkas plugin saat load.
- `package.path` masih mencakup direktori luas; membatasi `require` per-plugin membutuhkan perubahan `package.path` per environment Lua.
- Boundary process/WASM belum ditentukan secara teknis detail.

## 10. Rekomendasi untuk orchestrator

1. Terima skema capability (bagian 4) sebagai acakontrak untuk API plugin Phase 1.
2. Pilih opsi A (Lua sandbox per-modul + capability check di API Rust) untuk Phase 1; catat B dan C sebagai riset.
3. Terapkan default deny untuk `fs.read`/`fs.write`/`fs.cwd`/`shell.exec` sebelum plugin komunitas diaktifkan secara default.
4. Pastikan lifecycle unload membersihkan seluruh state plugin (bagian 5) agar tidak ada orphan reference.
5. Jangan menganggap recursion limit/xpcall sebagai isolasi keamanan (bagian 7).

## 11. Daftar file yang disentuh (dokumen baru)

- `docs/architecture/security-extension-isolation.md` (baru) — deliverable a3.

Tidak ada kode sumber yang diubah dalam tugas ini.
