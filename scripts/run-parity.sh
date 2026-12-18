#!/usr/bin/env bash
# Run the differential parity matrix: Go dive oracle vs dive-rs.
# Usage: ORACLE_BIN=/path/to/dive scripts/run-parity.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ORACLE_DIR="${ORACLE_DIR:-$ROOT/oracle}"
ORACLE_BIN="${ORACLE_BIN:-$ORACLE_DIR/dive}"
[ -f "$ORACLE_BIN.exe" ] && ORACLE_BIN="$ORACLE_BIN.exe"

if [ ! -x "$ORACLE_BIN" ] && [ ! -f "$ORACLE_BIN" ]; then
  echo "Oracle binary not found: $ORACLE_BIN (run scripts/fetch-oracle.sh first)" >&2
  exit 2
fi

cd "$ROOT"
cargo build --quiet
BIN="$ROOT/target/debug/dive"
[ -f "$BIN.exe" ] && BIN="$BIN.exe"
WORK="$ROOT/target/parity-work"
python tests/fixtures/parity_check.py "$BIN" "$ORACLE_BIN" "$WORK"
