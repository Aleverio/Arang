//! Benchmark harness untuk text engine Arang (std-only, tanpa criterion).
//!
//! Jalankan:
//!   cargo run -p arang-core --example text_bench --release

use std::fs;
use std::hint::black_box;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use arang_core::{Buffer, Cursor};

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn gen_range(&mut self, upper: usize) -> usize {
        if upper <= 1 {
            0
        } else {
            (self.next_u64() as usize) % upper
        }
    }
}

struct BenchStats {
    id: &'static str,
    name: &'static str,
    samples: usize,
    ops_per_sample: usize,
    p50: Duration,
    p95: Duration,
    min: Duration,
    max: Duration,
}

fn percentile(sorted: &[Duration], num: usize, den: usize) -> Duration {
    assert!(!sorted.is_empty());
    let idx = ((sorted.len() * num).saturating_add(den - 1) / den)
        .saturating_sub(1)
        .min(sorted.len() - 1);
    sorted[idx]
}

fn measure<F>(
    id: &'static str,
    name: &'static str,
    warmup: usize,
    samples: usize,
    ops_per_sample: usize,
    mut run_once: F,
) -> BenchStats
where
    F: FnMut(usize),
{
    for i in 0..warmup {
        run_once(i);
    }
    let mut durations = Vec::with_capacity(samples);
    for i in 0..samples {
        let start = Instant::now();
        run_once(i);
        durations.push(start.elapsed());
    }
    durations.sort_unstable();
    BenchStats {
        id,
        name,
        samples,
        ops_per_sample,
        p50: percentile(&durations, 50, 100),
        p95: percentile(&durations, 95, 100),
        min: durations[0],
        max: durations[durations.len() - 1],
    }
}

fn make_ascii_lines(line_count: usize, cols: usize, line_ending: &str) -> String {
    let pattern = "abcdefghijklmnopqrstuvwxyz0123456789_ABCDEFGHIJKLMNOPQRSTUVWXYZ ";
    let pat_bytes = pattern.as_bytes();
    let mut out = String::with_capacity(line_count * (cols + line_ending.len()));
    for line in 0..line_count {
        for c in 0..cols {
            out.push(pat_bytes[(line + c) % pat_bytes.len()] as char);
        }
        out.push_str(line_ending);
    }
    out
}

fn bench_ttfe_empty() -> BenchStats {
    measure("TTFE", "Buffer::new -> first insert", 5, 40, 1, |i| {
        let mut buf = Buffer::new(i as u64 + 1);
        buf.insert_text("a", 0);
        black_box(buf.rope.len_chars());
    })
}

fn bench_w1_sequential_insert() -> BenchStats {
    let base = make_ascii_lines(1_000, 80, "\n");
    measure("W1", "Sequential insert (5000 chars)", 2, 25, 5_000, |_| {
        let mut buf = Buffer::from_text(1, "w1.txt", &base);
        let end = buf.char_to_cursor(buf.rope.len_chars());
        buf.set_cursor(end);
        for step in 0..5_000u64 {
            let ch = if step % 80 == 79 { "\n" } else { "x" };
            buf.insert_text(ch, step * 50);
        }
        black_box(buf.rope.len_chars());
    })
}

fn bench_w2_random_insert_delete() -> BenchStats {
    let base = make_ascii_lines(3_000, 80, "\n");
    let words = ["alpha", "beta", "gamma_12", "delta", "\n", "xyz"];
    measure(
        "W2",
        "Random insert/delete (2000 ops)",
        2,
        25,
        2_000,
        |iter| {
            let mut buf = Buffer::from_text(1, "w2.txt", &base);
            let mut rng = Rng::new(0x9E37_79B9_7F4A_7C15 ^ (iter as u64 + 1));
            for step in 0..2_000u64 {
                let len = buf.rope.len_chars();
                if len > 32 && (rng.next_u64() & 1) == 1 {
                    let start_idx = rng.gen_range(len - 16);
                    let del_len = 1 + rng.gen_range(12);
                    let start = buf.char_to_cursor(start_idx);
                    let end = buf.char_to_cursor((start_idx + del_len).min(len));
                    let removed = buf.delete_range(start, end, step * 500);
                    black_box(removed);
                } else {
                    let pos = rng.gen_range(len + 1);
                    let cursor = buf.char_to_cursor(pos);
                    let chunk = words[rng.gen_range(words.len())];
                    buf.insert_at(cursor, chunk, step * 500);
                }
            }
            black_box(buf.rope.len_chars());
        },
    )
}

fn bench_w3_large_file_open() -> BenchStats {
    // ~3.0 MB in-memory text (38,400 lines x 81 bytes).
    let large = make_ascii_lines(38_400, 80, "\n");
    measure("W3", "Large-file open (3 MB) + TTFE", 2, 20, 1, |_| {
        let mut buf = Buffer::from_text(1, "large.log", &large);
        buf.insert_text("#", 0);
        black_box(buf.rope.len_chars());
    })
}

fn bench_w4_unicode_emoji() -> BenchStats {
    let line = "こんにちは世界 café e\u{0301} 👨‍👩‍👧‍👦 🚀✨ Arang テキスト\n";
    let base = line.repeat(200);
    let tokens = ["🦀", "漢字", "e\u{0301}", "👨‍👩‍👧‍👦", "α"];
    measure(
        "W4",
        "Unicode/emoji middle edits (1000 ops)",
        2,
        30,
        1_000,
        |iter| {
            let mut buf = Buffer::from_text(1, "unicode.txt", &base);
            let mut rng = Rng::new(0xA5A5_5A5A_1234_5678 ^ (iter as u64 + 1));
            for step in 0..1_000u64 {
                let len = buf.rope.len_chars();
                let mid = len / 2;
                let span = (len / 4).max(1);
                let at = mid.saturating_sub(span / 2) + rng.gen_range(span);
                let cursor = buf.char_to_cursor(at);
                if (step & 1) == 0 {
                    let tok = tokens[rng.gen_range(tokens.len())];
                    buf.insert_at(cursor, tok, step * 500);
                } else if at + 2 < len {
                    let end = buf.char_to_cursor(at + 2);
                    let removed = buf.delete_range(cursor, end, step * 500);
                    black_box(removed);
                }
            }
            black_box(buf.rope.len_chars());
        },
    )
}

fn bench_w5_crlf() -> BenchStats {
    let crlf_text = make_ascii_lines(2_500, 80, "\r\n");
    measure("W5", "CRLF normalize + 500 line ops", 2, 30, 500, |iter| {
        let mut buf = Buffer::from_text(1, "crlf.txt", &crlf_text);
        let mut rng = Rng::new(0xDEAD_BEEF_CAFE_0001 ^ (iter as u64 + 1));
        for step in 0..500u64 {
            let lines = buf.line_count();
            let target_line = rng.gen_range(lines);
            if (step & 1) == 0 {
                buf.insert_at(Cursor::new(target_line, 0), "prefix\r\n", step * 500);
            } else if lines > 1 {
                buf.delete_line(target_line, step * 500);
            }
        }
        black_box(buf.line_count());
    })
}

fn bench_w6_undo_redo() -> BenchStats {
    let base = make_ascii_lines(500, 80, "\n");
    let cycles = 200usize;
    measure(
        "W6",
        "Undo/redo (200 non-coalesced cycles)",
        2,
        30,
        cycles * 2,
        |_| {
            let mut buf = Buffer::from_text(1, "undo.txt", &base);
            for i in 0..cycles {
                let line = i % 400;
                buf.insert_at(Cursor::new(line, 0), "edit_", (i as u64 + 1) * 1_000);
            }
            let mut undone = 0usize;
            for _ in 0..cycles {
                if buf.undo() {
                    undone += 1;
                }
            }
            let mut redone = 0usize;
            for _ in 0..cycles {
                if buf.redo() {
                    redone += 1;
                }
            }
            black_box((undone, redone, buf.rope.len_chars()));
        },
    )
}

fn bench_w7_search() -> BenchStats {
    let mut text = make_ascii_lines(12_000, 80, "\n");
    for pos in (0..text.len()).step_by(40_000) {
        if text.is_char_boundary(pos) {
            text.insert_str(pos, "NEEDLE_ARANG_BENCH ");
        }
    }
    let buf = Buffer::from_text(1, "search.txt", &text);
    measure("W7", "Substring scan (~1 MB buffer)", 3, 30, 1, |_| {
        let full = buf.text();
        let hits = full.match_indices("NEEDLE_ARANG_BENCH").count();
        black_box(hits);
    })
}

fn read_vm_hwm_mb() -> Option<f64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            let kb_str = rest.trim().strip_suffix("kB")?.trim();
            let kb: u64 = kb_str.parse().ok()?;
            return Some(kb as f64 / 1024.0);
        }
    }
    None
}

fn utc_date_ymd() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400) + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let doe = (days - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}")
}

fn print_row(s: &BenchStats) {
    let p50_ms = s.p50.as_secs_f64() * 1_000.0;
    let p95_ms = s.p95.as_secs_f64() * 1_000.0;
    let min_ms = s.min.as_secs_f64() * 1_000.0;
    let max_ms = s.max.as_secs_f64() * 1_000.0;
    let throughput = if s.p50.as_secs_f64() > 0.0 {
        (s.ops_per_sample as f64) / s.p50.as_secs_f64()
    } else {
        0.0
    };
    println!(
        "{:<4} | {:<38} | {:>7} | {:>9.4} | {:>9.4} | {:>9.4} | {:>9.4} | {:>12.1} ops/s",
        s.id, s.name, s.samples, p50_ms, p95_ms, min_ms, max_ms, throughput
    );
}

fn main() {
    let date = utc_date_ymd();
    let cmd = "cargo run -p arang-core --example text_bench --release";

    println!("Arang Text Engine Benchmark (Rope + inverse-op history baseline)");
    println!("Date (UTC): {date}");
    println!("Command   : {cmd}");
    println!();
    println!(
        "{:<4} | {:<38} | {:>7} | {:>9} | {:>9} | {:>9} | {:>9} | {:>18}",
        "ID",
        "Workload",
        "Samples",
        "p50 (ms)",
        "p95 (ms)",
        "min (ms)",
        "max (ms)",
        "Throughput (p50)"
    );
    println!("{}", "-".repeat(120));

    let results = [
        bench_ttfe_empty(),
        bench_w1_sequential_insert(),
        bench_w2_random_insert_delete(),
        bench_w3_large_file_open(),
        bench_w4_unicode_emoji(),
        bench_w5_crlf(),
        bench_w6_undo_redo(),
        bench_w7_search(),
    ];

    for r in &results {
        print_row(r);
    }

    println!();
    match read_vm_hwm_mb() {
        Some(mb) => println!("Peak RSS (VmHWM): {mb:.2} MB"),
        None => println!("Peak RSS (VmHWM): unavailable"),
    }
}
