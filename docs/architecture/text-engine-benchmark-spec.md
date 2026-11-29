# Benchmark Spec — Text Engine: Rope vs Piece Table

> **Task:** A4 — `a4-text-engine-bench-spec`
> **Phase:** 0 — Architecture Audit + Feasibility Validation (Arang v0.2)
> **Status:** Draft (ready for review as the Phase 0 deliverable)

## Summary

- A **reproducible** benchmark spec for choosing Arang's initial text representation between **Rope** (`ropey` 1.6.1) and **Piece Table**.
- Decision target: whether Arang can stick with optimizations around `Rope` in Phase 1, or must swap to Piece Table.
- All workloads, metrics, source baseline, `TextEngine` contract design, experiment plan, and decision criteria are mapped from the current implementation state.

## 1. Workload

### W1 — Sequential insert (typing burst)

Simulates a keystroke burst. Initial buffer: ~10.000 lines × 80 char.

- Insert 200 chars consecutively at the end of the buffer (fast typist).
- Insert 1 char per keystroke at random cursor positions within a small range.

**Note:** this also triggers `time-to-first-edit` measurement after the burst.

### W2 — Random insert / delete

- Target buffer: ~1 MB (≈ 10.000 lines).
- 10.000 random operations: insert 1–20 chars of text at random positions, or delete a random range.

### W3 — Large-file open

- Open a large 5–10 MB file (generated log / fixture).
- Measure: time-to-first-edit (ms) from `Buffer::from_file` completing until the first edit operation is valid, and peak memory (MB).

### W4 — Unicode / emoji / mixed-width

- Buffer contains emoji (including ZWJ sequences), CJK, combining marks, mixed-width text.
- Insert / delete / slice at char boundaries (e.g. before/after an emoji).

### W5 — CRLF

- Insert/delete operations on CRLF text (`normalize_newlines` in `buffer.rs`).

### W6 — Undo / redo

- Burst of 300 edits → undo/redo latency per step (p50/p95).
- Also measure full snapshot cost (`Rope::clone`) per edit.

### W7 — Search

- Substring scan throughput on a large buffer (e.g. 1 MB, short needle).
- Baseline: convert `text()`/`lines()` to `String` → scan.

## 2. Metrics

| Metric | Definition | Target / what is measured |
|---|---|---|
| Edit latency | ms per insert/delete operation (p50/p95) | ms |
| Peak memory | peak allocation / RSS while the workload runs (MB) | MB |
| Time-to-first-edit (TTFE) | ms from buffer ready → first successful edit | ms |
| Undo/redo latency | ms per undo/redo (p50/p95) | ms |
| Throughput | ops/s, or chars/s (1-char insert) | ops/s |

All latency is measured at the core operation layer (not an editor `Instant::now` wrapper) to separate snapshot/history cost from storage cost itself.

## 3. Current Baseline

All file:line pointers are from the Phase 0 worktree (`wt/a4`).

| # | Component | Location | Content |
|---|---|---|---|
| 1 | `HISTORY_LIMIT` + `COALESCE` | `crates/arang-core/src/buffer.rs:48-49` | History cap 500; coalesce window 400 ms via `Instant::now()` (wall clock → **non-deterministic**) |
| 2 | `Rope::clone()` per non-coalesced edit | `crates/arang-core/src/buffer.rs:267-292` | `snapshot()` (fn at `:267`) copies the full `Rope` → clone per edit; `push_history` at `:275`; coalescing can skip the snapshot |
| 3 | History cap `Vec::remove(0)` O(n) | `crates/arang-core/src/buffer.rs:48`, `:285-287` | `undo.remove(0)` when depth > 500 → O(n) shift |
| 4 | `text()` / `line()` → `String` | `crates/arang-core/src/buffer.rs:109-127` | `rope.to_string()` / `rope.line(i).to_string()` + strip newline → full allocation |
| 5 | `set_line` two history steps | `crates/arang-core/src/editor.rs:386-396` | delete_range + insert_at → two undo steps (two snapshots) |

Additional notes:

- `ropey` 1.6.1 (`~/.cargo/registry/src/*/ropey-1.6.1/`) already uses a **tree-based rope** (`src/tree/`: `Node`, `edit_chunk_at_char`, `remove_char_range`, `split`). Its internal structure is already incremental; the current overhead is the **full `Rope::clone()`** on every snapshot and the **`String` conversion** on reads (`text`/`line`).
- Coalescing uses `Instant::now()` (monotonic wall clock) → non-deterministic for benchmarks; it needs to be replaced with a deterministic counter/time marker (technical issue related to A5).

## 4. `TextEngine` Contract Design (for backend swapping)

To allow two backends (Rope / Piece Table) to be swapped without touching other callers, the proposed contract:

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

Design decisions:

1. **Char-based indexing** (Unicode scalar) — consistent with Arang's cursor model (`col` counts chars, not bytes/display columns).
2. All read operations (`text`, `line`, `slice`) **return `String`** — allocation cost is standardized in the benchmark harness, not scattered across backends.
3. Each backend keeps its own internal representation (`Rope` inside the `RopeBackend` wrapper, Piece Table inside the `PieceTableBackend` wrapper).
4. `Buffer` eventually holds `Box<dyn TextEngine>` (or a generic `E: TextEngine`) so backend swaps do not touch editor logic.

## 5. Experiment Plan

1. Add the `TextEngine` contract + two backends in a new crate `arang-text` **or** an `arang-core::text` module.
2. Wire the first backend into `Buffer` (Rope first — no behavior change).
3. Run benchmarks for both backends on workloads W1–W7.
4. Compare p50/p95, peak memory, undo/redo, throughput.

## 6. Decision Criteria

- **Keep Rope** if: small-insert p95 (< 10k lines) < 1 ms, undo/redo linear in depth, reasonable peak memory.
- **Evaluate / swap to Piece Table** if: insert p95 rises significantly, peak memory is high, or undo/redo is not linear.
- **No swap** if the baseline is already satisfactory after coalesce/snapshot optimization.

## 7. Proposal to Use `criterion` (without installing)

- Add `crates/arang-core/benches/text_engine.rs` (group: `rope` vs `piece` backend).
- `cargo bench -p arang-core --bench text_engine`.
- Initial config: `warm_up_time = 3s`, `measurement_time = 10s`, `sample_size = 100`.
- Custom metrics: latency per op + peak memory (sampling VmHWM from `/proc/<pid>/status`) because standard criterion focuses on timing.

## 8. Preliminary Conclusion

- No numerical data yet; this deliverable is only the **spec** so the experiment is reproducible.
- The swap to Piece Table is not decided; the decision is deferred until Phase 0 benchmark results are available.

---
**Document Status:** Task A4 — benchmark spec draft.\
**Next step:** implement the bench crate + second backend (Task A10 / Phase 1 spike).
