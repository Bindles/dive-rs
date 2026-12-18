# dive-rs

Rust port of [dive](https://github.com/wagoodman/dive) **v0.13.1**: explore a
container image layer by layer, find wasted space, run CI rules, export JSON,
and browse the image in a terminal UI.

- Crate: `dive-rs` 0.13.1 · binary: `dive`
- Upstream pinned: `wagoodman/dive` tag `v0.13.1` (MIT)
- Spec: [`docs/SPEC.md`](docs/SPEC.md) · Parity notes: [`PARITY.md`](PARITY.md)

## What works

- **CLI**: `dive [IMAGE] [flags]`, `build`, `version`, `completion` (bash, zsh,
  fish, powershell), `help`. Flags: `--source`, `--config`, `-i/--ignore-errors`,
  `-j/--json`, `--ci`, `--ci-config`, `--lowestEfficiency`,
  `--highestWastedBytes`, `--highestUserWastedPercent`, `-v/--version`.
  Help text, completion scripts and error messages match Go v0.13.1
  (cobra output and ANSI codes included).
- **Sources**: `docker-archive` (also `docker-tar://` and
  `docker-archive://path`), `docker`, `podman`.
  - Archive reader: `docker save` layout (layers as `.tar`, `.tar.gz`, config
    and `manifest.json`) and OCI blob layout (`blobs/sha256/...` with gzip,
    zstd or plain tar layers).
  - Engine sources call `docker save <image>` / `podman save <image>` (see
    `PARITY.md` for the difference from the Engine API).
- **Analysis**: layer trees with whiteout (`.wh.`) handling, opaque-dir
  markers ignored like upstream, implicit directories with empty metadata,
  xxhash64 content hashes, Go file modes, efficiency score, wasted bytes,
  per-path inefficiency list, user wasted percent.
- **`--json` export**: same schema and values as Go `dive --json`
  (`layer[]`, `image{sizeBytes, inefficientBytes, efficiencyScore, fileReference}`).
- **CI mode**: the three rules with the same validation, boundaries, messages,
  report layout, ANSI colours and exit codes as upstream.
- **Config file**: same search order (`$XDG_CONFIG_HOME/dive/*.yaml`,
  `$XDG_CONFIG_DIRS`, `~/.config/dive/*.yaml`, `~/.dive.yaml`, or `--config`),
  keys for keybindings, log, filetree, layer and source. `DIVE_*` env vars and
  `CI=true` are honoured.
- **TUI** (ratatui + crossterm): layers pane, file tree with diff colours,
  attributes, collapse, filter, sort by size, aggregated view, details pane,
  configurable keybindings from the config file.

## Build and test

```sh
cargo build --release
cargo test                 # unit + golden CLI tests (no oracle needed)
cargo clippy --all-targets -- -D warnings
```

### Oracle parity tests

```sh
scripts/fetch-oracle.sh    # builds Go dive v0.13.1 into ./oracle/
ORACLE_BIN="$PWD/oracle/dive" cargo test --test parity_oracle
# or the standalone matrix:
ORACLE_BIN="$PWD/oracle/dive" scripts/run-parity.sh
```

The matrix (`tests/fixtures/parity_check.py`) generates archives with
`tests/fixtures/gen_fixtures.py` and compares the Go oracle with this port on
82 scenarios: JSON exports for 11 archives (multi-layer, whiteouts, opaque
dirs, directory deletes, hard/symlinks, setuid/setgid/sticky modes, unicode
names, duplicate entries, equal-size ties, gzip layers, OCI blob layout,
missing history, zero-byte layers), 27 CI scenarios, CLI help/completion/error
cases, config files, env vars and error paths.

## Layout

```
src/archive.rs   docker-archive / OCI archive reader and layer parser
src/tree.rs      file tree, whiteouts, stack, compare-and-mark
src/analyze.rs   efficiency and wasted-space math
src/export.rs    JSON export schema
src/ci.rs        CI rules, evaluator, report
src/config.rs    config search path and YAML keys
src/tui.rs       ratatui terminal UI
src/run.rs       cobra-compatible CLI and command flow
src/humanize.rs  go-humanize Bytes/ParseBytes and xxh64
assets/          help and cobra completion outputs captured from v0.13.1
tests/           unit, golden CLI and oracle-gated differential tests
```
