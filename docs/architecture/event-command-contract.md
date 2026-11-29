# Kontrak Event & Command — Arang

**Task:** A6 — `a6-event-command-contract`  
**Deliverable:** `docs/architecture/event-command-contract.md`  
**Status:** spesifikasi Phase 0, **bukan implementasi**. Jangan mengimplementasikan kode berdasarkan dokumen ini.  
**Bahasa:** kode dan identitas teknis ditulis dalam Bahasa Inggris; narasi dalam Bahasa Indonesia.

---

## 0. Latar belakang

A6 merupakan bagian Phase 0 — Architecture Audit (lihat PRD v0.2 §16 dan RULES). Audit ini menyusuri implementasi saasat (`arang-core`, `arang-lua`, `arang-tui`, `arang`) dan mencoret batas antara **event system** (PRD §6.5) dan **command system** (PRD §6.6) yang saat ini masih dominan di sisi Lua.

Rantai keterkaitan penting yang harus diingat saat membaca dokumen ini:

- `arang-core` bebas dari `ratatui`, `crossterm`, `mlua`, dan filesystem langsung (kontrak RULES §16; ditinjau ulang di a1).
- Lua adalah runtime untuk perilaku, bukan ketergantungan wajib portable core (PRD §7).
- Setiap API publik baru mengembalikan `arang_core::Result`/`Error` yang ada, atau error type baru yang jelas di crate sendiri (RULES §16).
- Integrasi dengan A3 (capability/security, `docs/architecture/security-extension-isolation.md`) dan A9 (module manifest, `docs/specifications/module-manifest-v0.md`) dijelaskan di bagian 5, tapi keduanya diluar cakupan implementasi task ini.

---

## 1. Kondisi sekarang (audit dengan bukti file:line)

### 1.1 Event masih berupa string Lua

`arang.on(event, fn) -> id`, `arang.off(id)`, `arang.emit(event, ...)` terdaftar di:

- `crates/arang-lua/src/api.rs:27-48` — `arang.on` memanggil `__arang.add_hook(event, fn)` (Lua `add_hook`), `arang.off(id)` memanggil `__arang.remove_hook(id)`, `arang.emit(event, ...)` memanggil `__arang.emit_args` → `__arang.emit`. `event` selalu `String`; payload adalah `Variadic<mlua::Value>` yang dikemas manual ke table integer-indexed (`api.rs` fungsi `emit`, sekitar baris 87-102).
- `crates/arang-lua/src/prelude.rs` — implementasi murni Lua:
  - `__arang.next_id` counter global (baris 12), `__arang.next()` (baris 16-19) menghasilkan ID increment satu counter bersama untuk hook, command (`__fn_N`, baris 40-44), dan overlay (`__arang.add_overlay`, baris 85-90).
  - `__arang.add_hook(event, fn) -> id` (baris 53-58), `__arang.remove_hook(id)` (baris 59-63). Tidak ada `off` berdasarkan nama event; hanya `off(id)`. ID tidak terikat pada pemanggil/module yang memasangnya.
  - `__arang.emit(event, ...)` (baris 65-80): snapshot daftar handler sebelum dipanggil, `emit_depth > 16` → rekursi ditolak (`prelude.rs:65-79`), setiap handler dipanggil melalui `__arang.safe` → `xpcall` + `__arang.report` (`prelude.rs:24-38`) = **error containment**, bukan security containment (seperti dicatat A3 bagian "isi wajib" poin terakhir).
- Host Rust memanggil emit melalui string (`crates/arang-lua/src/host.rs:288-299`), contoh event `buffer:change` di `host.rs:415` (dipanggil dari `after_call` di `host.rs:409-419`) setelah membandingkan `content_revision` sebelum/sesudah pemanggilan; payload hanya `{ id_buffer }`.
- Event lain yang dipakai saat ini: `startup` (`host.rs:93`), `buffer:open` (`host.rs:193` dan `api.rs:303`), `command` (`host.rs:334`), `key` (`host.rs:365`), `paste` (`host.rs:382`), `buffer:save` (`api.rs:331-338`), `buffer:close` (`api.rs:351-353`), `quit` (`crates/arang-tui/src/app.rs:36`), `mode:change` (`runtime/arang/mode.lua:129`, dipanggil dari Lua runtime, bukan core).
- UI hooks adalah saluran terpisah dari event: `gutter`, `highlight`, `statusline`, `cmdline` (`host.rs:422-432` dan pemakaian `host.rs:601`, `658-665`, `693`, `733`, `772`). Prompt events adalah saluran ketiga (`__arang.prompt_event`, `prelude.rs:97-110`; pemrosesan Rust `host.rs:388-408`).
- Overlays juga terpisah (`__arang.add_overlay`/`remove_overlay`, `prelude.rs:85-91`).
- `docs/API.md:19-21` dan daftar built-in event di `docs/API.md` bagian `arang` tertera; beberapa event terdaftar di dokumentasi belum ada implementasi sebaliknya dan sebaliknya (perlu disinkronkan saat kontrak ini direalisasikan).

**Kekurangan terlihat dari kode (bukan pendapat):**

1. Nama event string mentah → kesalahan ketik (`arang.on("buffer:chanhe", ...)`) diam-diam tidak berfungsi; tidak ada validasi skema nama.
2. Payload tidak bertipe → setiap handler membongkar `...` secara manual; tidak ada dokumentasi machine-readable tentang bentuk payload per event.
3. Plugin dapat memalsukan event inti: `arang.emit("buffer:change", ...)` dari Lua bekerja sama seperti event yang berasal dari host.
4. Tidak ada `once`, tidak ada filter, tidak ada prioritas, tidak ada unsubscribe otomatis saat module dimuat ulang/dihapus; `next_id` adalah satu counter global untuk semua jenis pencatatan.
5. Handler error ditangkap (`xpcall` + `__arang.report`) tapi tidak mencegah handler lain berjalan; snapshot menjaga konsistensi saat emit bersarang.

### 1.2 Command registry masih di Lua; core hanya tahu `Action{name, args}`

- Registry perintah berada di tabel Lua `__arang.commands` (`crates/arang-lua/src/prelude.rs:7`); `arang.cmd.register(name, function)` di `crates/arang-lua/src/api.rs:977-985`; `arang.cmd.run(name, args)` → `__arang.dispatch` (`api.rs:991-1003`); `arang.cmd.exists` (`api.rs:1004-1012`); `arang.cmd.remove` (`api.rs:1013-1021`); `arang.cmd.list` (`api.rs:1023-1042`). Semua nama adalah `String`; argumen diteruskan sebagai array `mlua::Value`; tidak ada skema argumen, tidak ada validasi, tidak ada metadata penemuan, tidak ada kemampuan (capability), tidak ada pemilik module.
- `__arang.add_command(fn)` menghasilkan nama sintetik `"__fn_" .. next()` (`prelude.rs:40-44`; dipakai `arang.key.bind` saat binding target berupa fungsi Lua, `api.rs:113-118`). Nama sintetik ini tidak terdokumentasi dan tidak dapat ditemukan (`cmd.list` hanya mengambil `Value::Function`, jadi ia ikut muncul dalam daftar).
- `Host::dispatch` (`host.rs:303-337`) memanggil `dispatch` Lua; command tidak dikenal → pesan `"unknown command: {name}"`; error handler → log + pesan ke editor; selalu memproduksi event `command` setelah dispatch (`host.rs:334`).
- Kernel (`arang-core`) hanya mengenal:

```rust
pub struct Action {
    pub name: String,
    pub args: Vec<String>,
}
```

(`crates/arang-core/src/keymap.rs:9-14`) — nama perintah + argumen sekaligus `String`, tidak ada skema, tidak ada validasi, tidak ada capability, tidak ada deskripsi. `Keymaps` memetakan `map name → key sequence → Action` (`keymap.rs:44-50`). `feed(key) -> Outcome::{Pending, Action, Replay, Unhandled}` (`keymap.rs:132-171`) tidak tahu apakah perintah yang di-binding benar-benar terdaftar; kernel tidak tahu mode (`keymap.rs:1-5`: "The kernel knows nothing about modes").

- `arang.cmd.register` melalui `add_command` memungkinkan penimpaan nama yang sudah ada tanpa peringatan (`commands.set(name, function)`).
- `:lua` / `:source` dieksekusi secara bebas (`runtime/arang/mode.lua` sekitar 781-800); relevan untuk batas keamanan (A3), bukan untuk kontrak command itu sendiri.

### 1.3 Kesimpulan audit

Event dan command saat ini bekerja, tetapi 계약 (kontrak) antara caller dan handler adalah konvensi Lua informal: nama string, argumen positional, payload bebas, dan pemulisan manual di setiap sisi. Kontrak baru di bagian 2-4 bertujuan mengetik event, menambahkan deskriptor perintah, dan menyatukan lifecycle berlangganan — semua secara **additif** sehingga `arang.on/off/emit` dan `arang.cmd.*` saat ini tetap bekerja selama transisi.

---

## 2. Kontrak event typed (usulan)

### 2.1 Prinsip desain

1. Event inti_kernel didefinisikan di `arang-core` (bebas Lua/mlua), lalu di-konversi ke Lua di batas `arang-lua`.
2. Setiap event punya nama kanonis (string) untuk kompatibilitas Lua dan varian enum di Rust untuk pemanggilan langsung Rust.
3. Payload per varian ditetapkan sebagai struct Rust dengan jenis yang jelas; konversi ke table Lua dilakukan di `arang-lua`.
4. Event kustom dari plugin diberikan varian `Custom` dengan nama namespaced (`plugin.<module-id>.<nama-event>`); nama event inti (misal `buffer:change`) dikhususkan untuk kernel/host agar plugin tidak dapat memalsukannya.
5. Semua jaminan emit yang ada dipertahankan: snapshot handler sebelum eksekusi, urutan pendaftaran (FIFO), isolasi error per handler, batas rekursi 16.

### 2.2 Enumerasi event inti (usulan)

Berikut varian `Event` usulan dan pemetaan ke event string yang ada sekarang:

| Varian Rust | Nama string Lua | Payload usulan | Sumber saat ini |
|---|---|---|---|
| `Event::Startup` | `startup` | kosong | `host.rs:93` |
| `Event::Quit` | `quit` | `{ code?: i32 }` | `crates/arang-tui/src/app.rs:36` |
| `Event::Key` | `key` | `{ key: CanonicalKey }` | `host.rs:365` |
| `Event::Paste` | `paste` | `{ text: String }` | `host.rs:382` |
| `Event::Command` | `command` | `{ id: CommandId, args?: ... }` | `host.rs:334` (hanya nama saat ini) |
| `Event::BufferOpen` | `buffer:open` | `{ id: BufferId }` | `host.rs:193`, `api.rs:303` |
| `Event::BufferClose` | `buffer:close` | `{ id: BufferId }` | `api.rs:351-353` |
| `Event::BufferSave` | `buffer:save` | `{ id: BufferId, path: PathBuf }` | `api.rs:331-338` |
| `Event::BufferChange` | `buffer:change` | `{ id: BufferId, revision?: u64 }` | `host.rs:409-419` (hanya id saat ini) |
| `Event::ModeChange` | `mode:change` | `{ from?, to: String }` | `runtime/arang/mode.lua:129` (dari Lua) |
| `Event::Custom { name, payload }` | `plugin.*` | bebas | `arang.emit` dari plugin |

Catatan:
- `mode:change` saat ini dipicu dari runtime Lua, bukan dari host Rust; pemindahan pembangkitnya ke host adalah opsi implementasi, bukan syarat kontrak ini.
- `BufferChange` saat ini hanya mengirim id buffer setelah `content_revision` berubah. Payload tambahan (`revision`, detail perubahan) direkomendasikan sebagai ekstensi additif; detail undo/redo dipegang A5.
- `Custom` perlu namespace agar tidak bentrok dengan event inti; enforce di batas Rust-Lua.

Skema Rust (ilustratif, belum diimplementasikan):

```rust
//! arang-core: event typed contract (draft)
use arang_core::Value; // sudah ada: Bool/Int/Float/Str

pub type BufferId = u64;
pub type EventSeq = u64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Startup,
    Quit { code: Option<i32> },
    Key { key: String },        // CanonicalKey newtype di fase lanjut
    Paste { text: String },
    Command { id: String, args: Vec<Value> },
    BufferOpen { id: BufferId },
    BufferClose { id: BufferId },
    BufferSave { id: BufferId, path: String },
    BufferChange { id: BufferId, revision: Option<u64> },
    ModeChange { from: Option<String>, to: String },
    Custom { name: String, payload: Vec<Value> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventEnvelope {
    pub seq: EventSeq,
    pub event: Event,
    pub origin: EventOrigin, // Core | Host | Plugin(ModuleId) | Frontend
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventOrigin { Core, Host, Plugin(String), Frontend }
```

Filter langganan (`EventFilter`) cocokkan berdasarkan varian dan/atau nama string untuk event kustom.

### 2.3 Garansi pengiriman (dihasilkan dari perilaku saat ini)

1. Snapshot handler pada saat emit; handler yang terdaftar selama emit tidak dipanggil dalam emit yang sama.
2. Urutan pemanggilan = urutan pendaftaran (FIFO).
3. Error satu handler tidak menghentikan handler lain (snapshot + `xpcall`-setara di sisi Rust).
4. Batas rekursi emit tetap diterapkan (saat ini 16) untuk mencegah loop tak terbatas.
5. Event tidak melewati batas proses/thread saat ini (lihat a7 untuk model job); event adalah mekanisme dalam proses.

---

## 3. Lifecycle berlangganan (usulan)

### 3.1 Masalah saat ini

- `arang.on` / `add_hook` mengembalikan id numerik global; pemanggilan harus secara manual melalui `arang.off(id)`.
- Tidak ada pemilik (owner) per langganan: saat module dimuat ulang atau dihapus, tidak ada pembersihan otomatis hook, perintah, overlay, keymap binding, atau prompt yang sama module daftarkan (lihat A3 daftar pembersihan: hook, command, overlay, keymap, timer).
- Satu counter `next_id` digunakan untuk hook, command sintetik, dan overlay (`prelude.rs:12, 16-19, 40-44, 85-90`).

### 3.2 Kontrak langganan yang diusulkan

| Elemen | Deskripsi |
|---|---|
| `Subscription` | `{ id, filter, owner: ModuleId, once, state }` |
| `SubscriptionId` | ID numerik, counter per jenis atau global dengan tagnamespace |
| `UnloadScope` | lingkup pemilik langganan: `Module(ModuleId)` (default), `Global`, atau `Buffer(BufferId)` |
| Status langganan | `Active`, `Suspended` (module di-suspend: langganan dipertahankan tapi tidak dikirim), `Removed` |
| `subscribe(filter, handler, scope) -> SubscriptionId` | menggantikan `arang.on`; otomatis mencatat owner |
| `unsubscribe(id)` | menggantikan `arang.off(id)` |
| `unsubscribe_all(owner)` | dipanggil host saat module unload/suspend; membersihkan hook, perintah, binding keymap milik module, overlay, prompt, dan UI hook yang tercatat |

Aturan penting:
- Setiap `arang.on` baru secara default terikat pada module yang sedang dimuat (diketahui Rust saat `require`/load file); langganan yang dibuat di luar konteks module mendapatkan owner `Global`.
- Module yang di-suspend: semua langganannya berstatus `Suspended`; tidak menerima event. `resume` mengaktifkan kembali.
- Module yang di-unload: `unsubscribe_all(owner)`; juga hapus perintah yang didaftarkan module itu di `__arang.commands`, binding keymap yang merujuk pada perintah tersebut, overlay milik module, dan prompt aktif milik module (checklist pembersihan di A3).

Integrasi dengan A7 (job/workspace): langganan tidak boleh menyimpan referensi `Rc<RefCell>` lintas thread; saat model job diperkenalkan, langganan merupakan bound-to-host-thread atau melalui channel (detail di a7, di luar cakupan A6).

---

## 4. Deskriptor perintah (usulan)

### 4.1 Masalah saat ini

Perintah hanya nama string dalam tabel Lua; caller tidak tahu apakah perintah ada kecuali mencoba `arang.cmd.run` dan menerima `"unknown command"`; tidak ada skema argumen, tidak ada deskripsi untuk UI penemuan (command palette), tidak ada syarat kemampuan, dan tidak ada pencatatan siapa yang mendaftarkan perintah.

### 4.2 `CommandDescriptor` (ilustratif)

```rust
//! arang-core: command descriptor (draft)

pub struct CommandDescriptor {
    pub id: CommandId,            // namespaced, stabil: "arang.buffer.save" / "plugin.foo.lint"
    pub title: String,            // label user-facing, Bahasa Indonesia
    pub description: Option<String>,
    pub category: Option<String>, // grup penemuan, misal "Buffer", "Format", "Plugin: foo"
    pub aliases: Vec<String>,
    pub keywords: Vec<String>,
    pub args_schema: ArgSchema,   // daftar ArgSpec: nama, tipe, required, default, deskripsi
    pub capability: Option<CapabilityRequirement>, // lihat A3; default deny untuk plugin biasa
    pub when: Option<ContextFilter>, // konteks eksekusi, misal buffer aktif, bukan read-only
    pub source: ModuleId,         // module yang mendaftarkan
    pub hidden: bool,             // sembunyikan dari command palette
}

pub struct ArgSpec {
    pub name: String,
    pub r#type: ArgType,          // Str | Int | Bool | Float | optional Value
    pub required: bool,
    pub default: Option<Value>,   // arang_core::Value sudah ada (Bool/Int/Float/Str)
    pub description: Option<String>,
    pub enum_values: Option<Vec<Value>>,
}

pub enum CapabilityRequirement { None, Any(Vec<Capability>), All(Vec<Capability>) }
```

`Capability` menggunakan nama skema A3 (contoh: `fs.read`, `fs.write`, `buffer.edit`, `command.register`, `ui.overlay`, `shell.exec`). Default deny untuk plugin biasa berarti `command.register` sendiri membutuhkan kemampuan, dan pemanggilan perintah dengan `capability` dicocokkan dengan daftar kemampuan yang diberikan pada pemanggil (detail enforcing di A3, bukan di sini).

### 4.3 Perintah vs `Action` di kernel

`Action{name, args}` di `keymap.rs:9-14` dipertahankan sebagai referensi level keymap. Di fase berikutnya, `name` diartikan sebagai `CommandId`; `args` (`Vec<String>`) dipertahankan untuk kompatibilitas binding lama, sedangkan deskriptor menyediakan skema yang lebih kaya. Kernel tetap tidak tahu apakah `CommandId` terdaftar; pemeriksaan ketersediaan dilakukan oleh host/Lua saat dispatch (seperti saat ini), atau oleh core saat registry dipindahkan ke `arang-core` (keputusan implementasi, tidak di sini).

### 4.4 API Lua (additif, kompatibel mundur)

API yang ada tidak diubah; yang ditambahkan:

- `arang.cmd.register(name, fn, opts?)` — `ops` opsional berisi deskriptor parsial (`title`, `description`, `category`, `capability`, `when`, `hidden`); jika diabaikan, deskriptor sintetis dengan `hidden = true`.
- `arang.cmd.describe(id) -> descriptor | nil` — metadata penemuan.
- `arang.cmd.list_descriptors() -> list[descriptor]` — untuk command palette.
- `arang.cmd.list()` dipertahankan (daftar nama).

Perintah anonim `__fn_N` (dari `arang.key.bind` dengan fungsi) mendapatkan deskriptor sintetis `source = "__keymap"`, `hidden = true`.

---

## 5. Integrasi dengan A3 (capability) dan A9 (manifest)

### 5.1 Dengan A3 — capability & isolasi ekstensi

- `CommandDescriptor.capability` adalah titik integrasi langsung dengan skema kemampuan A3 (`fs.read`, `fs.write`, `buffer.edit`, `command.register`, `ui.overlay`, `shell_exec`, dst.). Perintah yang dideklarasikan membutuhkan kemampuan tertentu hanya dapat dipanggil oleh module yang memiliki kemampuan tersebut; plugin biasa default deny.
- Langganan event juga dapat mengaitkan kebutuhan kemampuan (misal langganan `buffer:change` memerlukan `buffer.read` — keputusan A3). Event yang dipublikasikan oleh host tetap dikirimkan; pemfilteran berdasarkan kemampuan dilakukan saat mendaftarkan langganan, bukan saat emit (menjaga sederhana dan konsisten dengan model error containment A3, bukan security containment).
- Emisi event kustom: plugin boleh mempublikasikan event di namespace `plugin.<module-id>.*`; memalsukan nama event inti (`buffer:change`, `command`, dst.) ditolak di batas Rust-Lua.
- Daftar pembersihan unload dari A3 diperluas dengan langganan event: hook/event, perintah, binding keymap, overlay, prompt, UI hook, timer.

### 5.2 Dengan A9 — module manifest & kebijakan kompatibilitas

Manifest modul (A9) mendeklarasikan secara statis apa yang dimodul butuhkan dan berikan:

- `id`, `version`, `arang.api` (rentang versi API yang kompatibel; `api_version = 1` saat ini di `api.rs:18` **tidak** dijanjikan permanen sesuai keputusan Redesign PRD; lihat `docs/specifications/compatibility-policy.md`),
- `capabilities` — daftar kemampuan yang diminta (diselaraskan dengan skema A3),
- `commands` — daftar `CommandDescriptor` tanpa handler (id, title, args_schema, capability, dst.),
- `events.emits` / `events.listens` — nama event yang dipublikasikan dan dimaksudkan didengarkan,
- lifecycle hooks yang tersedia (load → activate → suspend → unload, A3).

Pada saat pemuatan, host (atau layer manifest) memvalidasi: setiap perintah yang didaftarkan runtime cocok dengan `commands` dalam manifest; setiap langganan event cocok dengan `events.listens`; kemampuan yang diminta sesuai kebijakan pemberian pengguna. Collision ID dicegah dengan namespacing `arang.*` untuk inti dan `plugin.<module-id>.*` (atau id modul) untuk ekstensi.

Deskriptor perintah dari bagian 4 adalah representasi runtime dari entri `commands` dalam manifest A9; event enum dari bagian 2 adalah representasi runtime dari `events.*` dalam manifest. Kedua dokumen itu bersama-sama membentuk antarmuka modul yang dapat diverifikasi tanpa mengimplementasikan paket manager (sesuai PRD §8.4: Arang tidak mewajibkan satu package manager).

---

## 6. Tabel mapping: sekarang → kontrak usulan

| Aspek | Sekarang | Kontrak A6 (usulan) |
|---|---|---|
| Nama event | String bebas Lua | `Event` enum di `arang-core` + nama kanonis |
| Payload event | `Variadic<Value>` bebas | Struct terdefinisi per varian; konversi di `arang-lua` |
| Palsuan event inti | Boleh dari Lua | Dilarang di batas; `Custom` namespaced untuk plugin |
| ID langganan | Counter global `__arang.next_id` | `SubscriptionId` dengan owner/module |
| Unsubscribe | Manual `arang.off(id)` | `unsubscribe(id)` + `unsubscribe_all(owner)` otomatis saat unload/suspend |
| Lifecycle langganan | Tidak ada | `Active` / `Suspended` / `Removed` |
| Registry perintah | Tabel Lua `__arang.commands` | `CommandDescriptor` terdefinisi, tersimpan di core atau Lua (keputusan implementasi) |
| Skema argumen | Tidak ada | `ArgSchema` / `ArgSpec` dengan tipe dan default |
| Kemampuan perintah | Tidak ada | `capability` yang merujuk skema A3 |
| Metadata penemuan | Tidak ada | `title`, `description`, `category`, `aliases`, `keywords`, `hidden` |
| Pemilik perintah/binding | Tidak tercatat | `source: ModuleId` |
| Emisi `command` event | Nama saja | Diperluas dengan `id` dan `args` (additif) |

---

## 7. Yang tidak dilakukan dalam task ini

- Tidak ada perubahan kode di `crates/` atau `runtime/`.
- Tidak ada implementasi `CommandRegistry`, `Event` enum, atau API Lua baru.
- Tidak ada dependensi baru (tanpa `criterion`, tanpa crate baru; lihat RULES §16 poin 3 dan poin 22).
- Penentuan apakah registry pindah ke `arang-core` atau tetap di `arang-lua` ditunda ke fase implementasi; kontrak di sini dirancang agar bekerja dengan kedua opsi.

---

## 8. Verifikasi bukti referensi

Referensi file:line di dokumen ini telah dicek terhadap worktree saat ini:

- `crates/arang-lua/src/api.rs:27-48` (`arang.on/off/emit`), `:18` (`api_version = 1`), `:113-118` (`add_command`), `:303` (`buffer:open` emit), `:331-338` (`buffer:save`), `:351-353` (`buffer:close`), `:977-1044` (`cmd_api`).
- `crates/arang-lua/src/host.rs:93` (`startup`), `:193` (`buffer:open`), `:288-299` (`Host::emit`), `:303-337` (`Host::dispatch`), `:334` (`command` emit), `:365` (`key`), `:382` (`paste`), `:388-408` (prompt events), `:409-419` (`after_call` → `buffer:change` di `:415`), `:422-432` (UI hooks), `:601`, `:658-665`, `:693`, `:733`, `:772`.
- `crates/arang-lua/src/prelude.rs:7` (`commands` table), `:12` (`next_id`), `:16-19` (`next`), `:24-38` (`safe`/`report`), `:40-44` (`add_command`), `:46-51` (`dispatch`), `:53-63` (`add_hook`/`remove_hook`), `:65-80` (`emit` + rekursi 16), `:81-83` (`emit_args`), `:85-91` (`add_overlay`/`remove_overlay`), `:97-110` (`prompt_event`).
- `crates/arang-core/src/keymap.rs:9-14` (`Action`), `:32-42` (`Outcome`), `:44-50` (`Keymaps`), `:132-171` (`feed`).
- `crates/arang-core/src/value.rs:1-...` (`Value::Bool/Int/Float/Str`).
- `crates/arang-lua/src/shared.rs` (`Rc<RefCell<Editor>>`, non-`Send`; relevan A7).
- `crates/arang-tui/src/app.rs:36` (`quit` emit).
- `runtime/arang/mode.lua:129` (`mode:change`), sekitar `:781-800` (`:lua` / `:source`).
- `docs/API.md:19-21` dan daftar built-in event.

Catatan: beberapa baris dalam `docs/API.md` mencantumkan event yang terdaftar tetapi tidak selalu memiliki implementasi emit terpusat (misal event yang berasal dari runtime Lua); hal ini dicatat untuk disinkronisasi saat implementasi fase berikutnya, bukan bagian dari cakupan A6.

---

## 9. Rencana verifikasi saat implementasi (catatan untuk fase selanjutnya)

Ketika kontrak ini direalisasikan, verifikasi minimal:

1. `cargo test -p arang-core -p arang-lua` lulus tanpa regresi pada `arang.on/off/emit`, `arang.cmd.*`, dan `keymap` tests yang ada.
2. Setiap event baru memiliki satu satuan tes yang memvalidasi bentuk payload di batas Lua.
3. Tes regression urutan key-sequensi (diusulkan A10) mencakup `Outcome::Action`, `Replay`, `Pending`, `Unhandled` dengan `CommandId` baru.
4. Tidak ada dependensi baru ditambahkan tanpa persetujuan orchestrator (RULES §16 poin 3).
