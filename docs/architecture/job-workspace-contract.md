# Kontrak Job & Workspace — Arang Phase 0 (A7)

**Task:** `a7-job-workspace-contract`  
**Deliverable:** `docs/architecture/job-workspace-contract.md`  
**Fase:** Phase 0 — Architecture Audit + Feasibility Validation (dokumen/spec, bukan refactor atau implementasi penuh).  
**Status:** draft untuk review orchestrator. Semua yang diubah baru adalah **kontrak**; tidak ada perubahan perilaku editor yang ada, tidak ada dependency baru, tidak ada 21 crate sekaligus.  
**Bahasa:** Indonesia santai; identitas kode (struct, fungsi, konstanta) ditulis dalam bahasa Inggris.

---

## 0. Ringkasan

Saat ini Arang berjalan sepenuhnya di satu thread: event loop TUI (`poll(100ms)`), satu `Lua` mlua, dan `Rc<RefCell<...>>` untuk `Editor`/`Keymaps`. Tidak ada threading, channel, cancel token, atau pemisahan tugas antar thread. Workspace juga sederhana: satu `cwd` yang diambil sekali saat startup, satu `config_dir`, satu direktori plugin, tanpa multi-root, tanpa deteksi project root, tanpa file discovery service.

Dokumen ini menyusun dua kontrak:

1. **Kontrak Job** — background job/cancellation: spawn, status, cancel token, scheduling, result delivery, resource limit.
2. **Kontrak Workspace** — project root, multi-root, file discovery, state; pengganti `cwd: PathBuf` tunggal.

Keduanya dirancang sebagai *kontrak terlebih dahulu*: tipe dan perilaku ditetapkan di sini, implementasi eksecutor/PAL datang di Phase 1 (incremental). Fase A migrasi tetap single-thread; thread/channel hanya diperkenalkan saat benar-benar diperlukan (lihat Bab 4).

Berkaitan langsung dengan:
- **A1** (batas layer: `arang-core` bebas dari `ratatui`/`crossterm`/`mlua`),
- **A2** (feasibility `no_std`/traits PAL),
- **A3** (threat model & capability eksternal),
- **A5** (transaksi/history: setiap mutasi harus lewat transaksi, bukan job bebas memutar `Editor`),
- **A6** (typed event & command discovery),
- **A9** (manifest module; `arang-job` dan `arang-workspace` dapat jadi modul yang didaftarkan lewat manifest).

---

## 1. Kondisi sekarang (problem) — dengan bukti file:line

### 1.1 Event loop sinkron `poll(100ms)` (`crates/arang-tui/src/app.rs:40-83`)

`run()` → `event_loop(&mut terminal, &mut host)` di `:40-83`. Tiap iterasi:

1. Cek `host.should_quit()` (`:48-50`).
2. Jika `dirty || revision != last_revision`, lakukan `terminal.draw(|frame| host_ref.prepare_view(area.width, area.height))` di `:55-59` dan ambil `host.revision()` di `:52`, `:60`.
3. `event::poll(Duration::from_millis(100))` di `:64`, lalu `event::read()` di `:65`; `host.handle_key(&name)` di `:72`, `host.handle_paste(&text)` di `:75`; `Event::Resize` di `:76` diabaikan.

Implikasi:

- **Tidak ada background work.** Semua eksekusi Lua (runtime, plugin, perintah, hook) berjalan di UI thread dalam `host.handle_key`/`handle_paste`/`host.eval`. Lua yang lama (mis. `arang.fs.walk` berkas banyak, pemformatan besar, pemindai proyek) membeku input dan render sekaligus.
- **`poll(100ms)` hanya cadang input; bukan "tick" background.** Tidak ada timer, tidak ada ticker, tidak ada cara untuk menjalankan tugas di samping UI tanpa membeku loop.
- **Keterikatan render ke `revision`.** Redraw diaktifkan oleh `dirty || revision != last_revision` (`:53`), dan `revision` adalah `u64` dari `Editor.revision()` (`crates/arang-core/src/editor.rs:87`, dipanggil `crates/arang-lua/src/host.rs:257`). Konten teks juga ada `content_revision()` (`editor.rs:91-96`). Render dapat dipicu dari luar UI thread? Tidak — `Host` milik `run` saja, tidak ada `Send`, tidak ada channel masuk.
- **Emit string adalah reentrant dan sinkron.** `host.emit` (`host.rs:288-301`) memanggil `__arang.emit_args` → `__arang.emit` (`prelude.rs:65-79`) dengan batas rekursi 16 (`prelude.rs:66`) dan `__arang.safe` melalui `xpcall` (`prelude.rs:32-38`). Hook error ditangani sekali per nama (`report_hook_error`, `host.rs:442-447`, `hook_errors: RefCell<HashSet<String>>` di `:63`). Ini adalah **error containment** (A3), bukan security containment: rekursi Lua terkontrol, tetapi Rust `RefCell::borrow_mut` yang keluar dari pemanggilan gunting masih akan panic.

### 1.2 `Rc<RefCell<...>>` + satu `Lua`, tidak `Send`

- `crates/arang-lua/src/shared.rs:12-21` — `Shared { editor: Rc<RefCell<Editor>>, keymaps: Rc<RefCell<Keymaps>>, size: Cell<(u16,u16)>, log_path: RefCell<Option<PathBuf>>, config_dir, config_file, runtime_dir }`. `Shared::new` mengembalikan `Rc<Self>` (`:23-39`), dan semua field dibungkus `Rc::new` (`:30`). `Rc`/`Cell`/`RefCell` bukan `Send`/`Sync`.
- `crates/arang-lua/src/host.rs:57-64` — `Host { lua: Lua, shared: Rc<Shared>, runtime_dir, load_errors, config_files, hook_errors: RefCell<HashSet<String>> }`. `Lua::new()` di `:74`; `api::install(&lua, &shared)` di `:75`. `mlua = { version = "0.12", features = ["lua54", "vendored"] }` (root `Cargo.toml:15`) — tanpa fitur `send`, `Lua` adalah `!Send`.
- `host.editor()` mengembalikan klon `Rc<RefCell<Editor>>` (`host.rs:249-251`). `host.revision()` (`:257`) dan `host.prepare_view` (`:562`) sama sekali `&mut self` / `&self` yang mengandalkan `borrow()`/`borrow_mut()` pada `shared.editor` — tidak aman untuk dipanggil paralel, dan `Rc` tidak dapat dikirim antar thread.
- **Nol konkuren di seluruh pohon.** `grep` di semua `.rs` di `crates/`: tidak ada `std::thread`, `thread::spawn`, `mpsc::`, `crossbeam`, `tokio`, `async fn`, `Arc<`, `Mutex`, `RwLock`, atau `AtomicBool`. Antarmuka host (`crates/arang-lua/src/api.rs`) eksklusif sinkron; tidak ada `arang.job`, tidak ada `arang.fs.watch`, tidak ada timer.
- `arang-core` sendiri juga masih men sentuh `std::fs` (`crates/arang-core/src/buffer.rs:3`, `:98`, `:384` untuk `fs::read`/`fs::write`), `std::env::current_dir` (`crates/arang-core/src/editor.rs:59-60`), dan `std::time::Instant` (`crates/arang-core/src/buffer.rs:5`). Ini bertolak belakang dengan aturan RULES ("`arang-core` bebas akses filesystem langsung") — catatan ini untuk A1/A2, dan kontrak di bawah ini **tidak menambah** ketergantungan `arang-core` ke `std::fs` baru.

### 1.3 Kondisi workspace sekarang

- Satu `pub cwd: PathBuf` di `Editor` (`crates/arang-core/src/editor.rs:54`), diisi sekali di `Editor::new()` dari `std::env::current_dir()` (`editor.rs:59-60`), **tidak diperbarui lagi**.
- `arang.cwd` mengembalikan `editor.cwd` (`crates/arang-lua/src/api.rs:257-258`). Tetapi `arang.fs.cwd` (`api.rs:813-819`) dan `arang.fs.chdir` (`api.rs:822-829`) bekerja pada `std::env::current_dir` / `set_current_dir` — **cwd proses**, bukan `editor.cwd`. Kedua cwd bisa divergen; jalur relatif dalam Lua bisa merujuk pada cwd proses yang berbeda dengan cwd editor.
- `arang.fs` (`fs_api`, `api.rs:701-855`) tidak terbatas path: `read` `:705`, `write` `:713`, `exists` `:721`, `is_dir` `:726`, `list` `:732`, `walk` `:752` (default `limit = 5000`, skip `node_modules|target|__pycache__|.git|.hg`; skip hidden kecuali `hidden: true`), `cwd` `:813`, `chdir` `:822`, `mkdir` `:831`, `abs` `:840`. Semua berjalan sinkron di UI thread; tidak ada batasan direktori kerja.
- Satu `config_dir` (`Shared.config_dir: Option<PathBuf>`, `shared.rs:18`), `config_file` (`:19`), `runtime_dir` (`:20`). `setup_package_path` menambahkan `config_dir`, `config_dir/plugins`, `cwd/.arang` (jika `project_config`), dan `runtime_dir` ke `package.path` (`host.rs:99-119`). `load_configs` memuat `config_dir/init.lua`, `cwd/.arang/init.lua`, seluruh `*.lua` di `plugin_dir` (diurutkan, `host.rs:161-177`), dan snippet `-c` (`host.rs:131-180`).
- Resolusi direktori konfigurasi di CLI (`crates/arang/src/lib.rs:121-143`): `--config` (induk berkas), atau `XDG_CONFIG_HOME/arang`, atau `~/.config/arang` (`config_home_dir`, `:332-339`).
- Runtime diekstrak ke cache (`XDG_CACHE_HOME` atau `~/.cache/arang/runtime/<hash>`) di `extract_runtime` (`:290-318`), `cache_home` (`:341-348`).
- **Tidak ada:** multi-root, deteksi project root (`.git`/`.arang`), file discovery service terstruktur, workspace state persistent, atau buffer yang terikat ke root tertentu. `Editor` hanya mengetahui `Vec<Buffer>` dan satu `cwd`.

---

## 2. Kontrak Job (job model)

Kontrak ini didefinisikan di **tabel/bab ini** tanpa implementasi. Lokasi kodenya: tipe inti di `arang-core` (atau crate baru `arang-job` dengan prefix `arang-`, lihat Bab 7), logika threading di PAL adapter, dan binding Lua di `arang-lua` (`arang.job.*`). `arang-core` **tidak** bergantung `mlua`, `ratatui`, atau `std::fs` baru (sesuai RULES).

### 2.1 Tipe inti (skema)

```rust
pub type JobId = u64; // monotonik per sesi; tidak reuse

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobStatus { Queued, Running, Succeeded, Failed, Cancelled, TimedOut }

pub struct JobSpec {
    pub kind: JobKind,                 // FileScan | Shell | Format | Lsp | Noop | Custom
    pub payload: JobPayload,           // data mentah, boleh dikerjakan di luar UI thread
    pub scheduling: Scheduling,        // parallel/serial, prioritas, ketergantungan
    pub limits: ResourceLimits,        // waktu, output, memori (best-effort in-process)
    pub deadline: Option<Deadline>,    // hard timeout
    pub on_result: Option<JobCallback>,// dipanggil di UI thread saat selesai
}

pub struct JobResult {
    pub id: JobId,
    pub status: JobStatus,
    pub output: Vec<u8>,               // hasil baku (stdout/berkas hasil)
    pub error: Option<JobError>,       // kesalahan terkontain; bukan panic yang melucuti
    pub started_at: u64,
    pub finished_at: u64,
    pub usage: ResourceUsage,
    pub seq: u64,                      // urutan penyelesaian untuk ordering
}

pub struct JobEvent {
    pub id: JobId,
    pub status: JobStatus,
    pub output_chunk: Option<Vec<u8>>, // streaming progres, opsional
}
```

`JobPayload` dan callback **tidak boleh** menahan referensi ke `Lua` atau `Editor` (`mlua::Value`/`Function` tidak `Send`). Data yang perlu dibaca di luar thread ditransfer sebagai data mentah (`Vec<u8>`, `Arc<str>`, `PathBuf`, `String`); hasil diterapkan ke editor hanya di UI thread melalui transaksi (A5).

### 2.2 Spawn

```rust
trait JobSpawner {
    fn spawn(&self, spec: JobSpec, token: CancellationToken) -> Result<JobId, JobError>;
    fn status(&self, id: JobId) -> Option<JobStatus>;
    fn cancel(&self, id: JobId) -> bool; // idempoten
}
```

- `spawn` mengembalikan `JobId` segera; eksekusi bisa belum dimulai.
- `spawn_blocking` untuk tugas sinkron berat (baca berkas besar, pemindai); `spawn` untuk tugas yang bisa dibagi/checkpoint.
- Setiap job dapat mencantumkan dependensi `depends_on: Vec<JobId>`; scheduling menunggu dependensi selesai sebelum memulai.

### 2.3 Status

- `status()` mengembalikan snapshot terbaru: `Queued`, `Running`, `Succeeded`, `Failed`, `Cancelled`, `TimedOut`.
- `JobResult` disimpan setelah selesai (hasil atau kesalahan); dapat diakses lewat `result(id)`.
- `JobEvent` dikirim ke antrian event UI saat status berubah (`job:started`, `job:completed`, `job:failed`, `job:cancelled`, `job:timed_out`).

### 2.4 Cancellation token

```rust
pub struct CancellationToken { ... } // klon, murah
pub struct CancellationTokenSource { ... }

impl CancellationToken {
    pub fn is_cancelled(&self) -> bool;
    pub fn check(&self) -> Result<(), JobCancelled>; // error jika dibatalkan
}
```

- **Cancellation bersifat kooperatif.** Job memanggil `token.check()` di titik checkpoint (tiap N berkas, tiap iterasi, sebelum blok I/O berat). Jika dibatalkan, job mengembalikan `Err(JobCancelled)` dan statusnya `Cancelled`, bukan `Succeeded`.
- Tidak ada "kill paksa" di dalam proses. Untuk tugas yang memblokir (I/O proses anak), pembatalan menghentikan proses anak; untuk fungsi Rust murni yang tak berhenti, batasan adalah timeout (hard deadline) — pembalasan paksa memerlukan isolasi proses/WASM (A3), tidak di fase ini.
- `cancel(id)` idempoten; membatalkan job yang sudah selesai adalah no-op; membatalkan induk harus membatalkan anak (job tree) — definisinya ada di sini, implementasi nanti.

### 2.5 Scheduling

- Antrian `Queued` dengan prioritas dan ketergantungan.
- Batasi jumlah pekerja paralel (`max_concurrent`); antrian serial untuk tugas yang mengganggu satu sama lain (mis. dua pemformat berkas yang sama).
- Eksekutor di thread terpisah dari UI thread; UI thread **tidak menunggu** job — hasil datang lewat channel ke antrian `JobEvent` yang drenasi dalam loop utama setiap iterasi (non-blokir).

### 2.6 Result delivery

- Hasil dikirim **sekali** (exactly-once terminal event) ke UI thread, setelah job selesai atau dibatalkan.
- Urutan: `seq` monotonik ditetapkan saat job selesai; konsumen dapat memilih urutan penyelesaian atau urutan pengiriman. Hasil tidak boleh tiba sebelum `spawn` mengembalikan `JobId`.
- Tidak ada reentrancy: pekerja **tidak pernah** memanggil `Lua` atau memutar `Editor` langsung. Hasil diaplikasikan di UI thread sebagai transaksi (A5).
- Streaming: `output_chunk` untuk progres (pemindaian, unduhan), dipisah dari `JobResult` akhir.

### 2.7 Resource limit

```rust
pub struct ResourceLimits {
    pub wall_ms: u64,           // hard timeout
    pub output_bytes: usize,    // batas hasil; melebihi → truncated/dihentikan
    pub max_concurrent: usize,  // per jenis job atau global
    pub memory_bytes: Option<usize>, // best-effort in-process; hard limit butuh isolasi proses (A3)
    pub cpu_ms: Option<u64>,    // kooperatif; tidak dituntaskan in-process
}
```

- Batas dalam proses bersifat kooperatif + best-effort. Hard limit (memori/CPU) butuh proses terpisah — silang ke A3 (Lua sandbox per-modul / process isolation / WASM). Rekomendasi: mulailah dengan `wall_ms` dan `output_bytes` saja.

### 2.8 Bentuk API Lua (usulan, belum diimplementasi)

Additif, tidak mengubah `arang.on/off/emit`, `arang.cwd`, `arang.fs`, atau keymap yang ada:

```lua
local id = arang.job.spawn({ kind = "file_scan", path = ".", limit = 5000 })
local status = arang.job.status(id) -- "queued"|"running"|"succeeded"|"failed"|"cancelled"|"timed_out"
local ok = arang.job.cancel(id)
-- hasil melalui event "job:completed" / "job:failed" dengan payload { id, status, ... }
```

### 2.9 Hubungan dengan A3, A5, A6, A9

- **A3 (capability):** `shell.exec` dipasang sebagai job jenis `Shell` dengan capability `shell.exec` (default deny untuk plugin biasa). Job adalah batas eksekusi: capability dicek saat `spawn`, bukan di dalam pekerja.
- **A5 (transaksi):** pekerja tidak boleh memutar `Editor`; semua hasil yang mengubah teks diterapkan sebagai satu transaksi di UI thread.
- **A6 (typed event):** `job:*` adalah event terklasifikasi dengan `JobEvent`; subscription ID global Lua (`prelude.rs:53-83`) diterapkan ke `job:*` dengan scope unload (baby-bersih saat plugin di-unload).
- **A9 (manifest):** `arang-job` / `arang-workspace` dapat dinyatakan sebagai modul dalam manifest dengan capability deklarasi (`fs.read`, `shell.exec`); interoperabilitas: spesifikasi boleh punya implementasi alternatif.

---

## 3. Kontrak Workspace

Workspace menggantikan `pub cwd: PathBuf` tunggal (`editor.rs:54`) dengan model folder/proyek yang jelas.

### 3.1 Tipe inti (skema)

```rust
pub struct WorkspaceRoot {
    pub id: WorkspaceRootId,
    pub path: PathBuf,       // absolut, kanonikal
    pub kind: RootKind,      // Project | Folder | Workspace
    pub detected: bool,      // deteksi otomatis (mis. .git) atau eksplisit dari CLI
}

pub struct Workspace {
    pub roots: Vec<WorkspaceRoot>,       // multi-root; Phase 1: len == 1 (cwd)
    pub active: Option<WorkspaceRootId>, // root aktif saat ini
    pub state: WorkspaceState,           // sesi, file terbaru, layar, dll.
}
```

- `roots` berurutan; root 0 adalah default. `active` bisa berubah (pindah folder/proyek).
- `WorkspaceRoot.path` selalu absolut; tidak ada `std::env::set_current_dir` untuk meresolusi jalur relatif (cwd proses diabaikan untuk pemisahan tanggung jawab). `arang.fs.chdir` ditandai deprecated/diganti oleh API root (`arang.workspace.resolve(root, "berkas")`).

### 3.2 Project root

- Deteksi otomatis naik ke atas dari `cwd` mencari penanda (`.git`, `.arang`, `arang.toml`/manifest A9). Opt-in; tidak paksa. Jika tidak ditemukan, root = folder yang dibuka.

### 3.3 Multi-root

- Buka beberapa folder dalam satu sesi; setiap root punya config dan state sendiri (`.arang` di dalam root vs direktori konfigurasi global). Buffer dapat terikat ke `root_id`; `Editor` mengetahui `Vec<Buffer>` dengan akar terkait (perlu perubahan `Buffer` — lihat Bab 4).

### 3.4 File discovery

- **Service terpisah dari editor:** `FileDiscovery` dijalankan sebagai job jenis `FileScan` (Bab 2). Streaming hasil lewat `JobEvent`; batalkan saat picker ditutup.
- Aturan: `.gitignore` (jika tersedia), `.arangignore`, hidden, symlink, exclude bawaan (`node_modules`, `target`, `.git`, `.hg`, `__pycache__`), `limit`, dan `hidden`. Gantikan `arang.fs.walk` sinkron untuk pemindaian besar; `fs.list`/`fs.read` tetap untuk operasi kecil.
- Hasil dicache dengan invaliasi saat berkas berubah (event `buffer:change` dari A6).

### 3.5 State & konfigurasi

- **Layer konfigurasi:** global (direktori konfigurasi pengguna) → workspace (root `.arang`) → proyek. Urutan digabungkan ditetapkan di sini; implementasi nanti.
- Direktori runtime terpisah dari konfigurasi (saat ini `runtime_dir` vs `config_dir`, `host.rs:60`, `:18-20`) — tetap seperti sekarang.
- State workspase (sesi, layar terakhir, file terbaru) disimpan di direktori state root atau global; tidak wajib Phase 1.

### 3.6 Bentuk API Lua (usulan)

```lua
local ws = arang.workspace
local roots = ws.roots() -- [{id, path, kind}]
local abs = ws.resolve(id, "src/main.lua")
-- event: "workspace:root_added" / "workspace:root_removed" / "workspace:active_changed"
```

---

## 4. Jalur migrasi bertahap

| Fase | Apa yang dilakukan | Thread/Channel? | Perubahan perilaku? |
|------|-------------------|-----------------|---------------------|
| **A (sekarang → awal Phase 1)** | Tipe `JobId`, `JobStatus`, `JobSpec`, `JobResult`, `CancellationToken`, `Workspace`, `WorkspaceRoot` didefinisikan di `arang-core` (atau `arang-job`). `spawn` di UI thread menjalankan tugas inline dan segera menghasilkan `JobResult` (`Succeeded`/`Failed`); `cancel` tidak berfungsi untuk tugas inline (didokumentasi). `Workspace` melampirkan satu root == `cwd` lama. `arang.job.*` / `arang.workspace.*` terpanggil di Lua tetapi eksekusi tetap sinkron. | Tidak. Tetap satu `Host`, satu `Lua`, `Rc<RefCell>`. | Tidak ada. |
| **B** | Eksektor nyata: pekerja di thread terpisah, `std::sync::mpsc` channel hasil, `Arc`-shared input tak berubah, `JobSpawner` nyata. `Shared` dibelah: bagian yang perlu diakses pekerja diubah ke `Arc<Mutex<...>>` atau dikirim lewat pesan ke UI thread; `Lua` tetap di UI thread (mlua tanpa `send`, tidak pernah dibagikan antar thread). File discovery, search, format, shell menjadi job asli dengan `CancellationToken`. | Ya: thread pekerja + channel hasil. | Tidak pada editor/Lua; hanya tugas latar belakang. |
| **C (nanti)** | Isolasi proses/WASM untuk hard resource limit (A3), `mlua` fitur `send` atau `Lua` per pekerja dengan pemetaan pesan (tidak pernah satu `Lua` bersama antar thread), file watcher. | Lebih banyak. | Membutuhkan uji ulang A3/A5. |

**Yang tetap single-thread selamanya (fase mana pun):** eksekusi Lua, pemutusan event, rendering, dan mutasi `Editor` (selalu lewat transaksi di UI thread).  
**Yang benar-benar butuh thread/channel:** I/O berat, pemindai berkas, pemformatan, LSP/Tree-sitter, shell — tugas yang tidak boleh membeku UI.

---

## 5. Test yang harus ada (tanpa dependency baru)

Semua tes deterministik, tidak pakai `sleep`, dan pakai jam tiruan (`Clock`) serta pemanggil eksektor tiruan. Lokasi usulan: `crates/arang-job/tests/` (atau `crates/arang-core/tests/job_contract.rs` jika belum ada crate baru).

### 5.1 Cancellation

- Batalkan sebelum dimulai → status `Cancelled`, tidak ada hasil, `spawn` tetap mengembalikan `JobId`.
- Batalkan saat berjalan (checkpoint terjangkau) → pekerja berhenti, status `Cancelled`, tidak ada `Succeeded` setelahnya.
- Batalkan setelah selesai → no-op, status tetap `Succeeded`/`Failed`.
- Idempoten: `cancel(id)` dua kali sama saja.
- Batalkan induk → anak juga dibatalkan (job tree).
- Jam tiruan tanpa waktu nyata: tidak ada sleep, tidak ada flaky.

### 5.2 Result ordering

- Hasil dikirim tepat sekali (exactly-once terminal event).
- Tidak ada hasil yang tiba sebelum `spawn` mengembalikan `JobId`.
- `seq` monotonik; urutan penyelesaian terdefinisi (dapat diatur: urutan pengiriman atau urutan penyelesaian).
- Banyak pekerja diantre dengan pekerja tiruan; hasil tiba di UI thread dalam urutan yang dijanjikan; tidak ada reentrancy ke `Lua` dari pekerja.
- `job:*` event terurut relatif terhadap `buffer:change` (A6) — tidak ada campur aduk yang merusak revisi.

### 5.3 Failure recovery

- Pekerja mengembalikan `Err` → status `Failed`, host tetap hidup, `Editor` tidak berubah, kesalahan terkandung (`JobError`, bukan panic melucuti).
- Panic pekerja tiruan → status `Failed`, eksektor tetap berjalan, pekerja berikutnya tetap diantre.
- Kesalahan hook tidak meracuni pekerja berikutnya (dedup seperti `hook_errors`, `host.rs:442-447`).
- Gagal pada `arang.fs` job (berkas tidak terbaca) → `Failed`, bukan crash.
- Pemulihan setelah `cancel` + `timeout`: antrian bersih, tidak ada pekerja yang tertunggu untuk selamanya.

Tambahan yang diusulkan (lihat A10): property-based undo/redo, fuzz `arang.job.spawn` dengan payload acak, golden snapshot render untuk event `job:*`, dan tes kompatibilitas runtime. Tidak ada dependency baru untuk Phase 0; `criterion` hanya sebagai usulan (A4).

---

## 6. Keputusan teknis & trade-off

| Keputusan | Alasan / trade-off |
|---------|-------------------|
| Kontrak dulu, implementasi nanti | Fase 0 adalah audit/spec; tidak ada risiko merusak editor yang jalan. Trade-off: kode belum ada, hanya janji. |
| `arang-core` bebas `mlua`/`ratatui`/`std::fs` baru | Sesuai RULES; core dapat diuji tanpa terminal/Lua. Trade-off: `arang-core` saat ini sudah menyentuh `std::fs` (`buffer.rs:3`, `:98`, `:384`, `editor.rs:60`) — ini disetorkan ke A1/A2, tidak diperburuk di sini. |
| Satu `Lua` tetap di UI thread; tidak dibagikan antar thread | `mlua` tanpa fitur `send` (`Cargo.toml:15`); `Rc<RefCell>` tidak `Send`. Trade-off: pekerja tidak bisa menahan nilai Lua; semua data di-marshal sebagai data mentah. |
| Cancellation kooperatif, tidak ada kill paksa | Hindari state rusak di tengah eksekusi. Trade-off: fungsi Rust yang tak berhenti hanya bisa dihentikan lewat timeout; hard kill butuh isolasi proses (A3). |
| `Workspace.root` absolut, tanpa `set_current_dir` | Cwd proses adalah state global yang rawan (saat ini `arang.fs.chdir` mengubahnya, `api.rs:822`). Trade-off: perilaku `arang.fs.cwd`/`chdir` lama tetap ada untuk kompatibilitas, disarankan tidak digunakan untuk pemisahan workspace. |
| Crate baru hanya jika manfaat nyata | Mulai di `arang-core` (modul job/workspace); pecah menjadi `arang-job`/`arang-workspace` bila executor membesar. Tidak ada 21 crate sekaligus (RULES). |

---

## 7. Non-goals (Phase 0)

- Tidak mengimplementasikan eksektor nyata, thread, atau channel.
- Tidak mengubah perilaku `Editor`, `Host`, event loop, atau `arang.fs` yang ada.
- Tidak ada hard resource limit (memori/CPU) dalam proses; hanya `wall_ms` dan `output_bytes` sebagai usulan.
- Tidak ada sandbox eksternal, process isolation, atau WASM (A3).
- Tidak ada file watcher atau multi-root aktif (dapat dihidupkan nanti tanpa mengubah kontrak).
- Tidak ada package manager; `arang-job`/`arang-workspace` adalah opsi, tidak wajib (PRD §8.4).

---

## Appendix A — Bukti file:line (terverifikasi terhadap worktree)

| Aspek | Berkas:baris | Isi |
|-------|--------------|-----|
| Event loop | `crates/arang-tui/src/app.rs:40-83` | `event_loop`, `poll(100ms)` `:64`, redraw `:53`, `handle_key` `:72` |
| Render pakai `prepare_view` | `crates/arang-tui/src/app.rs:55-59` | `terminal.draw` memanggil `host_ref.prepare_view` |
| `Shared` | `crates/arang-lua/src/shared.rs:12-21` | `Rc<RefCell<Editor>>`, `Rc<RefCell<Keymaps>>`, `Cell`, `RefCell`, `Rc<Self>` |
| `Host` | `crates/arang-lua/src/host.rs:57-64` | `lua: Lua`, `shared: Rc<Shared>`, `hook_errors: RefCell<...>` |
| `Lua::new` | `crates/arang-lua/src/host.rs:74` | satu state Lua, mlua tanpa fitur `send` |
| `host.editor()` | `crates/arang-lua/src/host.rs:249-251` | klon `Rc<RefCell<Editor>>` |
| `host.revision()` | `crates/arang-lua/src/host.rs:257` | `shared.editor.borrow().revision()` |
| `host.emit` | `crates/arang-lua/src/host.rs:288-301` | emit string ke `__arang.emit_args` |
| `after_call` + `buffer:change` | `crates/arang-lua/src/host.rs:411-419` | emit setelah Lua kembali |
| `report_hook_error` | `crates/arang-lua/src/host.rs:442-447` | throttling error per nama hook |
| `setup_package_path` | `crates/arang-lua/src/host.rs:99-119` | `config_dir`, `plugins`, `.arang`, `runtime_dir` ke `package.path` |
| `load_configs` | `crates/arang-lua/src/host.rs:131-180` | config, project config, plugin scan, `-c` |
| Plugin scan | `crates/arang-lua/src/host.rs:161-177` | `fs.read_dir`, filter `*.lua`, diurutkan |
| `arang.on/off/emit` | `crates/arang-lua/src/api.rs:27-48` | event string Lua |
| `arang.fs` | `crates/arang-lua/src/api.rs:701-855` | read/write/walk/cwd/chdir/mkdir/abs, tanpa batas path |
| `arang.cwd` | `crates/arang-lua/src/api.rs:257-258` | `editor.cwd` |
| `arang.fs.chdir` | `crates/arang-lua/src/api.rs:822-829` | `std::env::set_current_dir` (cwd proses) |
| `Editor.cwd` | `crates/arang-core/src/editor.rs:54`, `:59-60` | satu `cwd`, diisi sekali dari `std::env::current_dir` |
| `revision` / `content_revision` | `crates/arang-core/src/editor.rs:87`, `:91-96` | revisi editor dan konten |
| `__arang.emit` / `safe` / `next` | `crates/arang-lua/src/prelude.rs:65-79`, `:32-38`, `:13,17` | batas rekursi 16, `xpcall`, id monotonik |
| `Action` / `Outcome` | `crates/arang-core/src/keymap.rs:9-42` | perintah kernel, tanpa kemampuan |
| Tidak ada konkuren | `grep` seluruh `crates/**/*.rs` | tidak ada `thread`, `mpsc`, `tokio`, `Arc`, `Mutex`, `async` |

---

## Appendix B — Rekomendasi crate & layer (untuk integrasi)

Sesuai RULES dan PRD §11:

- Tipe job/workspace: `arang-core` (modul) atau crate baru `arang-job` / `arang-workspace` dengan prefix `arang-`; bukan 21 crate sekaligus.
- `arang-core` tetap bebas `ratatui`, `crossterm`, `mlua`, dan akses filesystem langsung baru. Abstraksi FS/clock/terminal diletakkan di PAL adapter (A2), bukan core.
- Lua tetap runtime utama untuk perilaku; core tidak bergantung Lua. Binding `arang.job.*` / `arang.workspace.*` hidup di `arang-lua`.
- Setiap API publik baru mengembalikan `arang_core::Result`/`Error` yang sudah ada, atau error type baru yang jelas di crate sendiri.
- Semua bind Lua baru bersifat **additif**; tidak mengubah `arang.on/off/emit`, `arang.cwd`, `arang.fs`, keymap, atau `__arang` yang ada. Ini dicatat di laporan A7 untuk integrasi orchestrator.
