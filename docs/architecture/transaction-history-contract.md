# Transaction Contract & History — Arang Phase 0

| Metadata | Value |
|---|---|
| Task | A5 — `a5-transaction-contract` |
| Status | Audit draft + contract design (Phase 0) |
| Target implementation | Phase 1 — Kernel Foundation |
| Scope | `arang-core` (`buffer`, `editor`), Lua API `arang.buffer`, `buffer:change` event |
| Out of scope | Actual implementation, new dependencies, Rope vs Piece Table benchmark (see A4) |

This document is a contract, not code. Its goal is for the Parallel Rewrite to have one definition
of "one edit = one undo step" before the text engine backend is replaced.

---

## 1. Summary

Current state: Arang's history is a **full `Rope` snapshot per edit**, with
coalescing based on `Instant::now()`. `Editor::set_line` performs a separate delete + insert,
so one line change requires two undos. The proposed
contract: **Transaction = one commit = one undo step**, history stores
inverse operations (not the entire text), and the clock is injected so history
behavior is deterministic in tests.

Key decisions:

- `Operation` is expressed in char offsets + text, not `ropey` types, so the
  Rope/Piece Table backend from A4 can be swapped.
- Snapshots are only for baseline/reset/explicit checkpoint, not the everyday edit path.
- Explicit grouping in the core; coalescing only for `Typing`, using `Tick`
  from a clock that can be faked.
- Lua sees a transaction as the closure `arang.buffer.transaction(fn)`; it does not
  see `Commit`, inverse ops, or `Rope`.

---

## 2. Evidence of current state (file:line audit)

| Fact | Evidence |
|---|---|
| History is a `Vec<Snapshot>` containing `Rope` clones | `crates/arang-core/src/buffer.rs:41-46`, `:63-66`, `:267-273` |
| Every edit (non-coalesced) pushes a full snapshot | `buffer.rs:169-174` (`replace_text`), `:180-195` (`insert_at`), `:198-220` (`delete_range`), `:275-292` (`push_history`) |
| Limit of 500, eviction uses `Vec::remove(0)` O(n) | `buffer.rs:48`, `:285-287` |
| Coalescing uses `Instant::now()` + a 400 ms window | `buffer.rs:5`, `:49`, `:277-282` |
| `redo` has no limit; cleared on every push | `buffer.rs:64`, `:289`, `:314-323` |
| `undo`/`redo` swap snapshots, restore cursor + `modified` | `buffer.rs:294-323` |
| `set_line` = `delete_range` then `insert_at` | `crates/arang-core/src/editor.rs:386-396` |
| `version` increases on every `push_history`, used by the host for `buffer:change` | `buffer.rs:276`; `editor.rs:86-99`; `crates/arang-lua/src/host.rs:411-418` |
| `save()` mutates `rope` (adds `\n`) without history/version | `buffer.rs:373-390` |
| `set_text_clean()` clears history without a note | `buffer.rs:396-402` |
| Current undo tests only cover roundtrip + basic coalescing | `buffer.rs:472-491`; `crates/arang-lua/tests/runtime.rs:117-123` |
| Kernel errors are sufficient: `Message`, `Invalid`, `NotFound`, `Io` | `crates/arang-core/src/error.rs:5-25` |
| No property-test dev-dependency | `Cargo.toml` (workspace deps only), `crates/arang-core/Cargo.toml` |

There are no public `Operation`, `Transaction`, `History`, or `Snapshot` structs
in `crates/arang-core/src/lib.rs:8-21`. `Snapshot` is a private struct in
`buffer.rs`.

---

## 3. Problems to solve

### M1 — `set_line` is not atomic (history integrity)

`editor.rs:386-396`:

```rust
buffer.delete_range(start, end); // push_history(Delete)
buffer.insert_at(start, &text);  // push_history(Insert)
```

`EditKind::Delete` followed by `EditKind::Insert` are different, so `push_history` does not
merge them (`buffer.rs:278-282`). From "abc" to "xyz":

- undo #1 → "" (snapshot before insert),
- undo #2 → "abc" (snapshot before delete).

A single Lua action `arang.buffer.set_line(1, "xyz")` (`crates/arang-lua/src/api.rs:458-467`)
requires two undos. This violates the expectation of "one command = one undo step".

Note: if the line is empty or the text is empty, one of the operations returns early,
so the step count becomes 1. This inconsistency alone is enough to make tests
flaky if an explicit contract is not written.

### M2 — Full snapshot per edit (memory + latency)

`buffer.rs:267-273` clones the entire `Rope` on every commit. For large files,
edit cost grows linearly with document size. This is also noted in A4
as the benchmark baseline. The transaction design must eliminate full clones
from the normal edit path; otherwise, the Rope vs Piece Table benchmark will measure
snapshot cost, not engine cost.

### M3 — Real clock in the core (non-deterministic)

`buffer.rs:277-282` uses `Instant::now()` to decide coalescing. Two
runs with identical event sequences can produce different commit counts
depending on the scheduler, GC, or machine speed. The current coalescing test
(`buffer.rs:472-480`) only passes because three inserts occur within <400 ms —
not because the behavior is guaranteed.

### M4 — History limit is asymmetric and expensive

`HISTORY_LIMIT = 500` is only used for `undo`; `redo` is unbounded
(`buffer.rs:48`, `:285-287`, `:314-323`). `Vec::remove(0)` eviction shifts
500 elements every time the limit is exceeded. After an undo and a new edit, `redo.clear()`
discards the future without a note — this is indeed common editor behavior, but
the contract must be written down so it does not change accidentally during a refactor.

### M5 — No atomicity for compound operations

`delete_range` and `insert_at` can be called separately. There is no mechanism
for "all ops succeed or none do". Currently both operations are infallible,
but once the engine is replaced (A4) or new allocation/error validation is added,
a partial edit could enter the buffer without a consistent commit. `Editor::set_line`
also calls `touch()` once (`editor.rs:394`), while `version` increases twice —
the `buffer:change` event fires only once, but history says there were two edits.

### M6 — Silent mutation during `save()`

`buffer.rs:378-384` adds `\n` to `rope` if the file does not end with a newline,
without `push_history()` and without bumping `version`. This means undo cannot
restore the pre-save state, and the host does not think the content changed.
This is not a Phase 0 priority bug, but the contract must state whether this is
"non-undoable normalization" or a hidden operation. Recommendation:
make it an explicit `Operation::SetText` marked `CommitKind::Programmatic`,
or move normalization to the writer only (buffer text unchanged).

### M7 — Cross-buffer history is not yet conceptualized

`Editor` has multiple buffers (`editor.rs:40-56`), but each `undo(id)`
touches only one buffer (`editor.rs:344-360`). If a command like
"delete 3 buffers at once" is added later, there is no way to create a single undo step
covering all three. The contract below provides a multi-buffer `Transaction`,
but Phase 1 may implement the single-buffer case first.

---

## 4. Contract definitions

### 4.1 `Operation` — smallest reversible unit

Char offsets are chosen because the cursor→char conversion already exists in
`buffer.rs:137-155`, and `ropey` also uses char indices. Not bytes, not
display cells (that is the job of `util::display_col`).

```rust
pub type Offset = usize; // char index, not byte / display cell

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operation {
    /// Insert text at `at`.
    Insert { at: Offset, text: Arc<str> },
    /// Delete `len` chars starting at `at`. The removed text is stored as the inverse.
    Delete { at: Offset, len: Offset },
    /// Replace one range. This is *one* operation, not Delete + Insert.
    Replace { at: Offset, len: Offset, text: Arc<str> },
    /// Explicit bulk load / reset. Not for interactive editing.
    SetText { text: Arc<str> },
}
```

`Arc<str>` is used so text can be shared between an operation and its inverse without
cloning the buffer contents. `Delete` does not store text in `Operation`, but
`AppliedOperation` stores the inverse containing the text that was actually removed.

```rust
#[derive(Clone, Debug)]
pub struct AppliedOperation {
    pub forward: Operation,
    pub inverse: Operation, // Insert(at, removed_text) for Delete/Replace
    pub cursor_before: Cursor,
    pub cursor_after: Cursor,
}
```

Application rule: the engine reads the state **before** the operation, computes
`inverse`, then mutates. If the mutation fails, the state is unchanged and no
`AppliedOperation` enters history.

### 4.2 `Transaction` — one commit, one undo step

```rust
pub struct Transaction<'a> {
    engine: &'a mut dyn TextEngine, // concept from A4; Phase 1 may use Buffer
    ops: Vec<AppliedOperation>,
    kind: CommitKind,
    group: Option<GroupId>,
    cursor_before: Cursor,
    modified_before: bool,
    committed: bool,
}

pub enum CommitKind {
    Typing,       // boleh coalesce
    Command,      // from Lua command / keymap; not coalesced
    Programmatic, // load, save, plugin; not coalesced
    Checkpoint,   // pakai snapshot, lihat §4.4
}
```

Core API:

- `Transaction::insert(&mut self, at, text) -> Result<(), Error>`
- `Transaction::delete(&mut self, at, len) -> Result<String, Error>`
- `Transaction::replace(&mut self, at, len, text) -> Result<(), Error>`
- `Transaction::commit(self) -> Result<Option<CommitId>, Error>` — `None` for a
  transaction with no text changes.
- `Transaction::abort(self)` — roll back all ops already applied.

All methods return `arang_core::Result`; there is no new error type in
Lua. Errors used: `Error::Invalid` for an active transaction/invalid range,
`Error::NotFound` for undo/redo on empty history.

Invariants:

1. One committed `Transaction` produces **exactly one** `Commit` in
   history, regardless of the number of `Operation`s inside it.
2. A transaction with no text changes produces no commit and does not increase
   `version`.
3. Nested transactions **flatten** into the outermost transaction: an inner `commit()`
   only marks completion, it does not push history. This prevents Lua helpers from creating
   extra undo steps.
4. The cursor and `modified` before the transaction are stored in `Commit` and
   restored on undo. A cursor move alone is not an edit and does not
   enter history.
5. A transaction must not survive across a tick of the Lua event loop. `Host::after_call`
   (`host.rs:411-418`) may reject/report a transaction that is still open.
6. `version` is increased **once per commit**, not once per operation. The
   `buffer:change` event remains one per tick, as now.

### 4.3 `History` — data structure and commit rules

```rust
pub struct Commit {
    pub id: CommitId,
    pub kind: CommitKind,
    pub ops: Vec<AppliedOperation>, // application order
    pub cursor_before: Cursor,
    pub cursor_after: Cursor,
    pub modified_before: bool,
    pub modified_after: bool,
    pub tick: Tick,
    pub group: Option<GroupId>,
}

pub struct History {
    undo: VecDeque<Commit>, // replacing Vec::remove(0) in buffer.rs:285-287
    redo: VecDeque<Commit>,
    limit: usize,                  // 500, symmetric for undo & redo
    last: Option<CommitMeta>,      // kind, tick, buffer id, group
    clock: Box<dyn Clock>,
}
```

Behavior:

- `commit(tx)`: push to `undo`, clear `redo`, save `last`. If `undo.len() >
  limit`, pop from the front in O(1). `redo` is also limited by `limit` with the same rule.
- `undo()`: pop from the back of `undo`, invert `ops` in **reverse** order, push
  the corresponding commit to `redo`, restore `cursor_before` and
  `modified_before`.
- `redo()`: pop from the back of `redo`, apply `ops` in **original** order, push back to
  `undo`.
- `undo`/`redo` return `Result<bool>` at the `Editor` layer for compatibility
  with the current API (`editor.rs:344-360`, `api.rs:610-624`).
- An error during undo/redo must not consume the commit: the new commit is returned to
  the stack if restoration fails midway.
- A newly created commit always breaks coalescing (the `last` state is reset),
  just as the current `restore()` resets `last_kind`/`last_edit`
  (`buffer.rs:299-300`).

### 4.4 `Snapshot` — when allowed and when not

```rust
pub struct Snapshot {
    text: Arc<str>, // or neutral engine handle; Phase 1 may use Rope
    cursor: Cursor,
    modified: bool,
    version: u64,
    source: SnapshotSource, // Baseline | Reset | Checkpoint | Test
}
```

**Allowed:**

- baseline when a buffer is created/loaded (`buffer.rs:78-105`);
- explicit reset via `set_text_clean()` (`buffer.rs:396-402`) — which already
  means "discard history";
- reload from disk declared non-undoable by the caller;
- checkpoint when a single transaction changes a large portion of the document (e.g. > 1/3
  of the length or > an absolute threshold) and the engine cannot represent the
  inverse cheaply. **One snapshot per transaction**, not per operation;
- test/fixture assertions.

**Not allowed:**

- normal edit path / typing (this is the root of M2);
- as a replacement for grouping — a snapshot does not make `set_line` a single
  undo step;
- as a side effect of `save()` (`buffer.rs:373-390`); newline normalization
  must be an explicit operation or not change the buffer at all;
- as a replacement for `Commit` in interactive history. A snapshot that enters history must
  be given `CommitKind::Checkpoint` so tests can distinguish it.

Trade-off: inverse ops are cheaper and better suited to engine swaps, but
require ordering discipline (apply forward, undo in reverse) and `Delete` must
store the removed text. Snapshots are simpler and robust against transformation
bugs, but O(n) per edit. Choice: inverse ops for the main path, snapshots as explicit checkpoints.

### 4.5 Clock — replacing `Instant::now()`

```rust
pub type Tick = u64;

pub trait Clock {
    fn tick(&self) -> Tick; // monotonic, disuplai host; bukan dinding waktu
}

pub const COALESCE_TICKS: Tick = 400; // interpretasi: ms bila SystemClock
```

- Production implementation: an adapter that converts system monotonic time to
  `u64` ms. It may live in the core for Phase 1, or move to a platform
  adapter per A1/A2 — what matters is that the core does not call `Instant::now()`
  directly.
- Test implementation: `FakeClock` with `advance(n)`. Tests control ticks
  completely; no `sleep`, no flakiness.
- Coalescing happens only if: `kind == Typing`, same buffer, no explicit
  boundary yet, `tick - last.tick <= COALESCE_TICKS`, and the same `group`.
  `Command`/`Programmatic`/`Checkpoint` never coalesce.
- An explicit transaction `group` overrides the clock: all ops in that
  group are one commit, period. The clock only decides whether a new commit may
  merge with the previous commit.

---

## 5. Group/commit design: `set_line` as one transaction

Proposed flow for `editor.rs:386-396`:

1. Resolve buffer + clamp the line number as now.
2. Text sanitization (`\n`/`\r` → spaces) stays here, not in the engine.
3. Compute `at = line_to_char(line)` and `len = line_char_len(line)` once
   (old conversions in `buffer.rs:137-141`, `:129-131`).
4. Open `Transaction::new(..., CommitKind::Command)`.
5. A single `tx.replace(at, len, text)` call → one `AppliedOperation`.
6. `tx.commit()` → one `Commit`; `version` increases once; `touch()` once.
7. The host sees `content_revision` change and emits one `buffer:change`
   (`host.rs:411-418`).

Edge cases that must remain correct:

| Case | Operation | First undo |
|---|---|---|
| old line "abc" → "xyz" | `Replace` | back to "abc" |
| old line "abc" → "" | `Delete` | back to "abc" |
| old line "" → "abc" | `Insert` | back to "" |
| line number out of range | clamp as in `editor.rs:388` | unchanged |

Rollback: if `replace` fails midway (new engine, OOM, validation),
`Transaction::abort` reverses the ops already applied, no commit
enters history, and the cursor and `modified` return to their initial values.

Multi-buffer: `Transaction` may collect ops from several buffers;
`Commit` stores `affected_buffers`. `undo(id)` with `id = Some` reverses only
the commit's portion for that buffer; `id = None` (active) follows the same
rules as now. Phase 1 may limit transactions to one buffer
and reject `Some(other)` with `Error::Invalid` — this is not a permanent
exception, just an initial implementation limit.

---

## 6. Lua integration — without leaking Rust

### 6.1 Compatible (no old API changes)

- `arang.buffer.set_line`, `insert`, `delete`, `set_lines`, `undo`, `redo`
  (`docs/API.md:57-71`, `api.rs:423-441`, `:458-467`, `:610-624`) keep the
  same signature and external behavior.
- Visible change: `set_line` needs **one** `undo`, not two.
  `runtime/arang/mode.lua:993-996` (`u` → `buf.undo()`) does not need to change.
- `buffer:change` remains one event per input tick, not one per internal
  operation.

### 6.2 Additional API (additive, to be implemented in Phase 1)

```lua
-- All arang.buffer.* calls inside the closure go into one commit.
local commit_id = arang.buffer.transaction(function()
  arang.buffer.insert("foo")
  arang.buffer.set_line(1, "bar")
end)

-- Explicit kind: "typing" | "command" | "programmatic"
arang.buffer.transaction(function()
  -- ...
end, { kind = "command" })
```

Contract:

- The closure is called synchronously within one host call. Nested `transaction`
  calls flatten into the outermost one.
- If the closure errors, the transaction is aborted (rolled back) and the error is forwarded to
  the caller. No commit, no `buffer:change`.
- Return value: `commit_id` (opaque integer) or `nil` if there are no
  changes. `commit_id` is only for logging/debugging; `undo`/`redo` remain
  buffer-based.
- There is no Lua API for `Operation`, inverses, `Snapshot`, `Commit`, or
  `Rope`. There is no `begin()`/`end()` that can hang across callbacks —
  a closure is chosen so the lifecycle is clear and fits `Rc<RefCell<...>>`
  in `crates/arang-lua/src/shared.rs:12-21`.
- No new capability. A plugin that already has `buffer.edit` access
  (see A3) can use transactions; grouping does not raise privileges.
- Later, when typed events (A6) land, `buffer:change` may carry
  `commit_id` and `kind` as additional fields. Phase 0 does not change the
  current string event.

---

## 7. Required tests

All tests use already-available dependencies (std + ropey + mlua). No
`proptest`, `criterion`, or new crates in Phase 0.

| Test | Location | What it proves |
|---|---|---|
| `set_line_is_one_undo_step` | `crates/arang-core/src/editor.rs` (unit) | "abc" → set_line("xyz") → undo = "abc"; redo = "xyz". Catches M1. |
| `set_line_empty_and_newline_cases` | same | Empty line / empty text / `\n` → spaces cases still take one step. |
| `transaction_rollback_on_error` | `crates/arang-core/src/buffer.rs` or `history` module | Second op fails → text, cursor, `modified`, history unchanged. |
| `nested_transactions_flatten` | same | Two nested transactions → `history_depth()` increases by 1. |
| `coalescing_uses_fake_clock` | `history` module | tick 0 `"a"` + tick 100 `"b"` → 1 step; tick 0 + tick 500 → 2 steps. Repeat 100× with identical results. Catches M3. |
| `commit_increments_version_once` | `editor.rs` | `set_line` increases `buffer.version` by exactly 1; host emits one `buffer:change`. |
| `history_limit_evicts_front` | `history` module | 501 commits → length 500, oldest gone, 500th undo does not panic. |
| `redo_limit_is_symmetric` | `history` module | redo does not grow without bound. |
| `save_normalization_is_explicit` | `buffer.rs` | No silent `rope` mutation; if it remains, it must be recorded as `CommitKind::Programmatic`. |
| `property_undo_redo_roundtrip` | `history` module | Deterministic PRNG (std-only LCG), 1000 seeds × 40 ops: text == shadow model at every step; undo all == initial; redo all == final; interleaved undo/redo matches the stack model. Includes Unicode, emoji, CRLF. |
| `lua_transaction_groups_edits` | `crates/arang-lua/tests/runtime.rs` | Two edits in a closure → one undo in Lua. |
| `lua_transaction_error_leaves_buffer_untouched` | same | Closure error → old text intact, history depth unchanged. |

Property test note: use `Vec<char>` as the shadow model, not `String`
byte slices, so offsets and Unicode align with the char index contract.
The generator must include insert/delete/replace at random offsets, including
out-of-range offsets to test clamping/errors. Seeds are printed on failure
so cases can be reproduced. `proptest` may be proposed later, but is not
installed in Phase 0.

---

## 8. Migration order (Phase 1, no new crates)

1. Add module `crates/arang-core/src/history.rs` (still inside
   `arang-core`, not a 21st crate) containing `Operation`, `AppliedOperation`,
   `Commit`, `History`, `Clock`, `FakeClock`.
2. Introduce `Clock`/`Tick`; replace `Instant::now()` in `buffer.rs:277` and
   `COALESCE` (`buffer.rs:49`) with `COALESCE_TICKS`.
3. Change `Buffer` edit methods to go through `Transaction`; replace history `Vec`
   with `VecDeque`.
4. Change `Editor::set_line` to one `Replace`; ensure `version` increases once.
5. Write core tests from §7 before touching Lua.
6. Add `arang.buffer.transaction(fn)` in `api.rs` + guard in
   `host.rs:411-418`.
7. Write Lua runtime tests.
8. Only after that, connect to the `TextEngine` trait from A4 for
   benchmarking; the `Operation` contract is deliberately engine-neutral.

This order keeps the old editor working: steps 1-5 do not change
behavior except for the `set_line` undo step count (the fix that was requested).

---

## 9. Relationship to other tasks

- **A1** — this contract stays in the `Kernel`; the production `Clock` may be
  part of the Platform Abstraction. No dependency on `ratatui`/`mlua`.
- **A2** — the `Clock` trait reduces `std::time` usage in the core; `Arc<str>`
  still needs `alloc`, so `no_std` remains research (see A2).
- **A3** — transactions use the existing `buffer.edit` capability;
  no new filesystem/shell paths are opened.
- **A4** — `Operation` uses char offsets + text, not `ropey::Rope`,
  so Rope and Piece Table can be swapped. Benchmarks must measure
  `Operation` application, not snapshot cloning.
- **A6** — `buffer:change` remains one per tick; it may later become a typed event
  with `commit_id`/`kind` fields.
- **A10** — deterministic clock tests and undo/redo property tests go into the
  regression strategy checklist.

---

## 10. Risks and recommendations for the orchestrator

1. **Undo behavior changes (intentionally).** `set_line` previously needed two
   undos, now one. This is a fix, but it must be noted in the changelog when
   Phase 1 is implemented so it is not mistaken for a regression.
2. **`save()` still mutates silently.** `buffer.rs:378-384` was not touched in Phase 0.
   Decide: normalize newlines only in the writer, or make it an explicit commit.
3. **Multi-buffer transactions are not implemented.** The contract is
   prepared; Phase 1 may reject them initially with `Error::Invalid`.
4. **`Arc<str>` vs `String`.** `Arc` avoids cloning text when the inverse
   is stored, but adds reference counting. For small files this overhead
   is small; for very large edits, measure it in the A4 benchmark before locking it in.
5. **Coalescing window is still in ms.** `Tick = u64` and `COALESCE_TICKS = 400`
   preserve the current typing UX; tests use a fake clock, so they do not
   depend on real time. If the host later uses event-count ticks
   instead of ms, the constant must be recalibrated — do not change it silently.
6. **No new dependencies are installed.** `proptest`/`criterion`
   are only recommendations; a std-only property-test harness is sufficient for Phase 1.

---

## 11. Affected acceptance checklist

- [x] Text correctness / integrity — inverse op contract + property tests.
- [x] Consistent undo/redo — one commit = one undo step, reverse rule.
- [x] Lua controls behavior via API — transaction closure, without
      leaking Rust implementation details.
- [x] Measurable performance — snapshot cloning removed from the edit path; A4
      measures the actual engine.
- [ ] Actual implementation — deliberately not done in Phase 0.
