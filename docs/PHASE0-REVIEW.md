# Review Phase 0 — Arang v0.2

Status: **Phase 0 complete** — architecture audit + technical feasibility validation.\
No Rust/Lua code was changed. No commit/push/merge.

This document was written by the orchestrator after 10 `omp` agents worked on tasks A1–A10 in separate worktrees, then the results were integrated here.

## 1. Executive summary

- The **crate** split is correct: `arang-core` is free of `ratatui`, `crossterm`, and `mlua`.
- The **contract** split is not correct yet: `ViewData`/`DrawOp`/`Segment` are still owned by `arang-lua`, and the TUI calls `Host::prepare_view()` directly.
- `arang-core` still depends on `std::fs`, `std::env`, `std::time::Instant`, `std::io::Error`, `std::path`, and `HashMap`. So `no_std` is **not yet feasible**.
- `ropey` 1.6.1 is **not** `no_std`/`alloc-only`. `unicode-width` 0.2.0 is safe.
- Undo/redo is still problematic: `set_line` needs two undo steps, the `Rope` snapshot is cloned on every edit, coalescing uses non-deterministic `Instant::now()`, and the 500-entry history uses `Vec::remove(0)`.
- Current extensions have **error containment**, not **security containment**. `arang.fs` has no path limits, `:lua`/`:source` execute arbitrary code, and the `__arang` global has no owner.
- There are no typed events, command descriptors, job/cancellation, multi-root workspace, module manifest, benchmarks, or property/fuzz/regression harness yet.
- Test baseline: **32 tests passing**, `cargo fmt --all --check` clean. There are no benchmarks at all.

## 2. Documents produced

### Architecture (`docs/architecture/`)

| File | From | Content |
|---|---|---|
| `adr-0001-layer-boundaries.md` | A1 | 5-layer contract, mapping of 4 crates, recommendation of at most 3 new crates in Phase 1, checklist of 10 acceptance criteria |
| `feasibility-no-std.md` | A2 | `std` inventory in the core, `ropey`/`unicode-width` verification, minimal PAL trait, build profile matrix |
| `security-extension-isolation.md` | A3 | Plugin threat model, default-deny capability, module lifecycle, comparison of Lua sandbox vs process vs WASM |
| `text-engine-benchmark-spec.md` | A4 | 7 workloads, metrics, Rope baseline, `TextEngine` contract, decision criteria |
| `transaction-history-contract.md` | A5 | `Operation`/`Transaction`/`Commit`/`History`/`Snapshot`/`Clock`, atomic `set_line` flow, Lua API `arang.buffer.transaction(fn)` |
| `event-command-contract.md` | A6 | Typed events, owner-based subscriptions, `CommandDescriptor`, relationship to A3/A9 |
| `job-workspace-contract.md` | A7 | Job spawn/status/cancel/scheduling, multi-root workspace, migration path from inline to threads |
| `interface-contract.md` | A8 (+ refinement) | Neutral render contract, `RenderFrontend` trait, input→render pipeline map, golden snapshot plan |
| `testing-regression-strategy.md` | A10 | Inventory of 32 tests, gap analysis, recorded key-sequence harness, Phase 1 test order |

### Specifications (`docs/specifications/`)

| File | From | Content |
|---|---|---|
| `module-manifest-v0.md` | A9 (+ refinement) | TOML manifest `arang-module.toml`, required fields, two examples, lifecycle, capabilities aligned with A3 |
| `compatibility-policy.md` | A9 (+ refinement) | `Redesign` policy, contract ID + host ranges, `v0` migration, interoperability without a mandatory package manager |

Raw reports from the 10 agents + 2 refinement agents were not included in the repo; they are stored in `/tmp/opencode/arang-orchestration/reports/` and `/tmp/opencode/arang-orchestration/logs/`.

## 3. Phase 0 agreed decisions

1. **Contracts first, crates later.** Do not create 21 crates at once. New crates only when responsibility boundaries are clear and provide real benefit.
2. **Render contract moves to `arang-core`.** Default choice: start with the `arang-core::view` module; split into `arang-render` only if it is complex enough. `arang-lua` may re-export for compatibility.
3. **PAL is separated.** FS, clock, terminal/input, and resources must leave `arang-core` through adapter traits.
4. **History uses inverse operations, not full `Rope` clones.** Snapshots only for baseline/checkpoint. The clock is injected for determinism.
5. **`set_line` = one transaction.** This change is intentional and must be recorded as an undo behavior change during implementation.
6. **Default-deny capability for community plugins.** Capability names follow A3; the A9 manifest is aligned.
7. **`api_version = 1` is not a stable contract.** Use `contract = "lua-api-v0"` + host ranges, in line with the Redesign strategy.
8. **Phase 1 targets only the `std` profile**: Full, Minimal, Lightweight, Development. Embedded/`no_std` remains separate research.
9. **No final Rope vs Piece Table decision yet.** Must wait for the A4 benchmark.
10. **No mandatory package manager.** The specification may have alternative implementations.

## 4. Recommended Phase 1 order

1. Introduce a neutral render contract in `arang-core` (`view` module) + re-export in `arang-lua`.
2. Extract a minimal PAL (`Fs`, `Clock`, `Input`/`Terminal`, `Resource`) into one adapter crate; remove direct `std::fs`/`std::env`/`Instant` from the core.
3. Implement `Operation`/`Transaction`/`History` with an injectable clock; change `set_line` to one commit.
4. Add typed events + command descriptors in the same contract; do not change the old Lua API destructively.
5. Apply default-deny capability checks in the Rust API; add owners and unload cleanup.
6. Build a text engine benchmark + property/regression harness; **only then** decide Rope vs Piece Table.
7. Optional components follow: search/file-explorer/themes first, then LSP/tree-sitter/terminal/git/debug/completion behind feature flags.

Estimated crate growth: 4 → 6–8 in a targeted way, not 21 at once.

## 5. Risks & open items

- `save()` still mutates `rope` silently without a history/version bump (`buffer.rs:378-384`) — decision needed: normalize in the writer or use `CommitKind::Programmatic`.
- `editor.cwd` and `arang.fs.cwd`/`chdir` can diverge; watch out for the migration to `Workspace.resolve`.
- The new manifest/capability is metadata only; there is no enforcement yet.
- `package.path` is still broad; per-plugin `require` is not yet restricted.
- Process/WASM isolation is still Phase 2+ research.
- Test files use PID-based temp paths (`runtime.rs:135-174`), risking collisions when run in parallel.
- There are no golden render snapshots, property tests, fuzz tests, benchmarks, runtime-compat, platform-specific, or failure-recovery tests yet.

## 6. Repo status

- Workspace: 4 original crates, no new crates yet.
- Working tree changes: only these Phase 0 documents + `plugins/kit.lua`, which was already untracked before.
- Branch: `main` @ `722bed9`.
- Commit/push/merge/tag/PR: **not done**.

## 7. Next steps

Request an orchestrator/user decision before Phase 1 begins:
- approve the Phase 1 order above;
- decide whether `plugins/kit.lua` is committed together with the Phase 0 documents or separately;
- decide whether the raw Phase 0 reports need to be stored in the repo.
