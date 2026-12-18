#!/usr/bin/env bash
# Build the pinned Go dive v0.13.1 binary that the parity tests compare against.
# Requires git and Go. Output: $ORACLE_DIR/dive (or dive.exe on Windows).
set -euo pipefail

VERSION="v0.13.1"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ORACLE_DIR="${ORACLE_DIR:-$ROOT/oracle}"
SRC_DIR="$ORACLE_DIR/src"

mkdir -p "$ORACLE_DIR"
if [ ! -d "$SRC_DIR/.git" ]; then
  git clone --depth 1 --branch "$VERSION" https://github.com/wagoodman/dive.git "$SRC_DIR"
fi

BIN="$ORACLE_DIR/dive"
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*) BIN="$ORACLE_DIR/dive.exe" ;;
esac

(cd "$SRC_DIR" && go build -ldflags "-s -w" -o "$BIN" .)
echo "Oracle built: $BIN"
echo "Run: ORACLE_BIN=\"$BIN\" also=1 scripts/run-parity.sh"
