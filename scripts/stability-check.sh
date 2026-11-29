#!/usr/bin/env bash
# Reproducible release gate for Arang: formatting, tests, benchmark, diff.
# Exits nonzero on the first failed stage and prints a compact summary.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

export PATH=/usr/bin:$PATH
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

TMP="$(mktemp -d "${TMPDIR:-/tmp}/arang-stability.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

fail() {
  cat "$1" >&2
  echo "STABILITY: FAIL ($2)" >&2
  exit 1
}

echo "STABILITY: cargo fmt --all --check"
cargo fmt --all --check || fail /dev/null formatting

echo "STABILITY: cargo test --workspace"
cargo test --workspace > "$TMP/tests.log" 2>&1 || fail "$TMP/tests.log" tests
SUMMARY="$(grep '^test result:' "$TMP/tests.log" \
  | awk -F'[ ;]' '{s+=$4; f+=$6; i+=$8} END {printf "%d passed, %d failed, %d ignored", s, f, i}')"
echo "STABILITY: tests $SUMMARY"

echo "STABILITY: cargo run -p arang-core --example text_bench --release"
cargo run -p arang-core --example text_bench --release > "$TMP/bench.log" 2>&1 \
  || fail "$TMP/bench.log" benchmark
grep -E '^(W1|W6)[[:space:]]|^Peak RSS' "$TMP/bench.log" || true

echo "STABILITY: git diff --check"
git diff --check || fail /dev/null "uncommitted whitespace errors"

echo "STABILITY: PASS ($SUMMARY)"
