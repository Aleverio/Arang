# Hasil Benchmark Text Engine — Baseline Rope & Inverse-Op History

- **Tanggal (UTC):** 2026-11-29
- **Task:** P1F — Benchmark & Regression Harness
- **Spesifikasi mesin (`uname -a`):** `Linux OneBest 7.3.6-3-cachyos #1 SMP PREEMPT_DYNAMIC Fri, 27 Nov 2026 07:43:35 +0000 x86_64 GNU/Linux`
- **Command:** `cargo run -p arang-core --example text_bench --release`

## Status Keputusan Backend (Rope vs Piece Table)

Dokumen ini mencatat **baseline implementasi saat ini: `ropey::Rope` + inverse-operation `History`**.

**Keputusan Rope vs Piece Table DITUNDA.** Backend kedua (Piece Table) belum diimplementasikan sehingga belum ada perbandingan head-to-head. Tidak ada klaim pemenang di dokumen ini.

## Raw Output (`cargo run -p arang-core --example text_bench --release`)

```text
Arang Text Engine Benchmark (Rope + inverse-op history baseline)
Date (UTC): 2026-11-29
Command   : cargo run -p arang-core --example text_bench --release

ID   | Workload                               | Samples |  p50 (ms) |  p95 (ms) |  min (ms) |  max (ms) |   Throughput (p50)
------------------------------------------------------------------------------------------------------------------------
TTFE | Buffer::new -> first insert            |      40 |    0.0043 |    0.0066 |    0.0024 |    0.0080 |     230893.6 ops/s
W1   | Sequential insert (5000 chars)         |      25 |   17.2236 |   20.6343 |   16.9340 |   23.1849 |     290299.4 ops/s
W2   | Random insert/delete (2000 ops)        |      25 |   13.6847 |   15.2468 |   13.3115 |   15.3397 |     146149.1 ops/s
W3   | Large-file open (3 MB) + TTFE          |      20 |    5.6226 |    6.4422 |    5.2372 |    6.4589 |        177.9 ops/s
W4   | Unicode/emoji middle edits (1000 ops)  |      30 |    8.5431 |   10.1059 |    7.8079 |   10.2194 |     117053.4 ops/s
W5   | CRLF normalize + 500 line ops          |      30 |    3.5582 |    4.0920 |    3.4725 |    4.2953 |     140519.9 ops/s
W6   | Undo/redo (200 non-coalesced cycles)   |      30 |    1.3603 |    1.5960 |    1.3485 |    1.8756 |     294046.3 ops/s
W7   | Substring scan (~1 MB buffer)          |      30 |    0.3939 |    0.4140 |    0.3897 |    0.4148 |       2538.6 ops/s

Peak RSS (VmHWM): 12.15 MB
```

## Threshold Regresi (terhadap baseline di atas)

| Metrik | Baseline terukur | Batas regresi (toleransi) |
|---|---|---|
| TTFE p95 (`Buffer::new -> first insert`) | `0.0066 ms` | Tidak lebih lambat > 10% (atau tetap < `0.01 ms` pada host sekelasnya) |
| W1 p95 (`Sequential insert 5000 chars`) | `20.6343 ms` | Maksimal +10% (`<= 22.6977 ms`) |
| W2 p95 (`Random insert/delete 2000 ops`) | `15.2468 ms` | Maksimal +10% (`<= 16.7715 ms`) |
| W3 p95 (`Large-file open 3 MB + TTFE`) | `6.4422 ms` | Maksimal +10% (`<= 7.0864 ms`) |
| W4 p95 (`Unicode/emoji middle edits 1000 ops`) | `10.1059 ms` | Maksimal +10% (`<= 11.1165 ms`) |
| W5 p95 (`CRLF normalize + 500 line ops`) | `4.0920 ms` | Maksimal +10% (`<= 4.5012 ms`) |
| W6 p95 (`Undo/redo 200 non-coalesced cycles`) | `1.5960 ms` | Maksimal +10% (`<= 1.7556 ms`) |
| W7 p95 (`Substring scan ~1 MB buffer`) | `0.4140 ms` | Maksimal +10% (`<= 0.4554 ms`) |
| Peak RSS (`VmHWM`) | `12.15 MB` | Maksimal +15% (`<= 13.97 MB`) |
