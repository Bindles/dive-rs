# dive-rs — spec

Copied from the catalog spec `docs/specs/22-dive.md` (C:\project\Port\Go).
The port matches the oracle surface of v0.13.1; where the spec names features
that do not exist in v0.13.1 (other sources, `config locations`), see
`PARITY.md`.

---

# 22 · dive

| Field | Value |
|---|---|
| Rank | #22 of 50 · 54,813 stars · 17 Dec 2026 |
| Upstream | https://github.com/wagoodman/dive |
| License | MIT (permissive) |
| Upstream release | v0.13.1 |
| Go module | `github.com/wagoodman/dive` · go 1.26.8 |
| Category | Container image analysis TUI / CI CLI |
| Port folder | `C:\project\Port\Go\dive-rs` · own git repo |
| Cargo package / binaries | `dive-rs` / `dive` |
| Wave | 1 |
| Effort | M |

## What it is

dive explores a container image layer by layer. It shows a file tree with
changes per layer (added, modified, removed), image and layer sizes, the
command that created each layer, wasted space (data duplicated across
layers), and an efficiency score. It can also run in CI mode to enforce
thresholds and write a JSON analysis report.

## Upstream surface to match

### CLI (`dive`)

- `dive <image>` (image tag, id or digest; source via `--source` or scheme
  prefix).
- Subcommands: `dive build [flags] -- <docker build args>`? (build then
  analyze), `dive config locations` (print config search paths), `dive
  version`? `dive --version`, `dive --help`. Capture full tree/flags from
  `dive --help` and each subcommand.
- Flags (v0.13.1): `--source` / scheme prefix, `--platform`,
  `--json <path>` (skips UI, writes analysis JSON; each layer `id` is the
  layer diff ID, same as `digestId`), `--ci`, `--ci-config <path>`,
  `--lowestEfficiency`, `--highestWastedBytes`, `--highestUserWastedPercent`
  (if still present as flags), `--ignore-errors` (deprecated, no effect but
  still accepted), `--config`? (verify), `--version`, `--help`.
- Sources: `docker`, `podman`, `docker-archive`, `oci-archive`, `oci-dir`,
  `registry`, `containerd`, `containers-storage`, `auto` (files on disk
  first, then docker, podman, containerd, containers-storage, then registry).
  Scheme form `<source>://<image>` and typed form `<source>:<path>` for file
  sources (e.g. `dive oci-dir:./layout`). Single colon is image:tag; `auto`
  reports the chosen source.
- Multi-platform images: `--platform linux/arm64` selects the variant.
- Archive sources (`docker save` tar, OCI archive/layout) work without any
  container engine; the release docker image lacks some sources (verify
  which, and report the same error).

### Config files

- Search order (from README): `./.dive.yaml`, `./.dive/config.yaml`,
  `~/.dive.yaml`, `$XDG_CONFIG_HOME/dive/config.yaml`,
  `$XDG_CONFIG_DIRS/dive/config.yaml`; `.yml` accepted; only files named
  `config.yaml` in the `dive` config directories; `dive config locations`
  prints the list with found state.
- Config keys: `keybindings` (groups `app`, `layer`, `filetree`, `filter`?
  with key lists for `quit`, `up`, `down`, `pageUp`, `pageDown`, `first`,
  `last`, `toggle`, `filter`, `expand`, `openFile`, `toggleHiddenFiles`, ...;
  verify names from README/defaults), `log` (`path`? `level`?), `source`
  default, `platform`? `ignore-errors` (deprecated, accepted), `ui`?
- CI config (`--ci-config`, default `.dive-ci.yaml`? verify): `rules`:
  `lowestEfficiency` (0-1 ratio, fails if efficiency < value),
  `highestWastedBytes` (e.g. `20MB`, base image layer excluded from total),
  `highestUserWastedPercent` (0-1 ratio, wasted space / user space). `--ci`
  runs the analysis, prints the result table, exits non-zero on rule failure
  (verify exit code; README: "If the efficiency is measured below X%, mark
  as failed").

### Analysis model and UI

- Image parsing: manifest/config history, layer tar extraction (gzip, zstd?
  layers can be uncompress in OCI), diff IDs, per-layer file changes with
  whiteouts (`.wh.<file>`, `.wh..wh..opq` opaque directories), hard links,
  symlinks, directory entries, permissions, file sizes, removing base image
  layer concept (the first layer from `FROM` is excluded from total image
  size in CI notes: "the base image layer is NOT included in the total image
  size" — for wasted bytes; verify exact formulas in source).
- Efficiency formula: `efficiency = 1 - wastedSpace / totalImageSize`? and
  "user wasted percent" = wasted space / total size of user layers. Verify
  exact formulas and rounding from `dive` source and lock with fixtures.
- Wasted space: sum of duplicate file content across layers (same path,
  later layer overrides size? file content counted once; verify upstream
  algorithm for files changed/added across layers, hardlinks, whiteouts).
- TUI: two panes: layers list (on the left, top-to-bottom) with layer size
  and command; file tree (right) with aggregated or per-layer view; file
  details pane; filter bar; keybindings: `Tab` switch pane, arrows/`j`/`k`,
  `PgUp`/`PgDn`, `Home`/`End`?, `Ctrl+A`? toggle aggregated layer view,
  `Space` collapse/expand? `Ctrl+F`/`/` filter files, `Ctrl+U`? clear
  filter, `Esc` exit filter, `Ctrl+C`/`q` quit; verify from `keybindings.go`
  and README.
- `--json` report: schema with image size, wasted bytes, efficiency,
  user wasted percent, layers array (`index`, `id` = diff ID, `digestId`,
  `size`, `command`, `created`?, `files` with path, size, mode, link,
  isDir, isDeleted, isAdded...). Capture the exact JSON schema from Go
  `dive --json` output fixture.

## Parity requirements

1. Analysis parity: for a fixture set of images (built or archived tarballs
   covering multi-layer builds, whiteouts, opaque dirs, symlinks, hardlinks,
   empty files, large files, zstd/gzip layers, multi-arch index, Windows or
   foreign layers if accepted), `dive --json` output from Rust equals Go
   (normalized JSON, keys/order-insensitive deep equality) — layer ids,
   sizes, file lists, efficiency, wasted bytes and percent.
2. CI parity: same exit codes and same CI result output for pass/fail
   thresholds inclusive/exclusive boundaries; `--ci-config` path override;
   deprecated `--ignore-errors` accepted with no effect like upstream.
3. Config parity: search order from `dive config locations`, YAML parsing
   of all documented keys, defaults, errors for invalid YAML/unknown
   keybindings; `.dive.yaml` and `dive/config.yaml` variants.
4. CLI parity: flags/defaults from `--help`, source scheme parsing (auto
   detection order and reported source), `--platform` selection, error
   messages for missing image/engine (match wording shape and exit codes).
5. TUI parity: scripted PTY sessions (tab, navigate, toggle aggregated view,
   filter text, quit) yield the same visible screen content after each step
   (rendering normalized for terminal size) as Go dive v0.13.1.
6. Sources: docker (mock or real engine), docker-archive, oci-archive,
   oci-dir, registry (mock registry), podman/containerd/containers-storage
   (via their APIs/sockets or documented same errors when unavailable), auto.

## Deliberate limits

- Building images in `dive build` shells out to the same Docker CLI as
  upstream; the Rust port runs the same build command and then analyzes the
  result. BuildKit behavior is Docker's, not ours.
- containerd and containers-storage sources depend on the local engine's
  gRPC/content APIs; tests use mocked endpoints and Linux CI where available.
- Exact colors and spinner timing in the TUI are not gated; final screen
  text/layout after events is.
- Windows container images and exotic layer media types follow upstream
  support; unsupported media types produce the same style of error.

## Rust design

- Single crate `dive-rs` (or small workspace `core` + `cli`) with modules:
  - `cli` (clap with custom flag names/defaults matching; subcommands build,
    config locations, version),
  - `config` (search path logic mirroring upstream, serde_yaml schema,
    keybinding table with defaults and merge),
  - `source` (trait `ImageSource` -> `Image` with layers/ordered file maps;
    implementations: `docker_archive` (tar), `oci_archive`, `oci_dir`,
    `registry` (OCI distribution spec via `oci-client`/manual),
    `engine_docker` (bollard or Docker CLI export), `engine_podman`
    (Docker-compatible API), `containerd`/`containers_storage` (best effort
    or same error surface), `auto` detection),
  - `analyze` (layer parsing via `tar` + `flate2` + `zstd`; whiteout
    handling; file tree; efficiency/wasted calculations exactly matching
    upstream),
  - `ci` (rules, formatted report, exit codes),
  - `report` (JSON serialization schema identical to Go),
  - `tui` (ratatui + crossterm: layer list, file tree with aggregated mode,
    details, filter, help bar; theme),
  - `build` (delegate to docker CLI with passthrough args).
- Dependencies: `clap`, `serde`, `serde_json`, `serde_yaml`, `tokio`,
  `bollard`, `tar`, `flate2`, `zstd`, `oci-client`, `reqwest`, `ratatui`,
  `crossterm`, `unicode-width`, `anyhow`/`thiserror`, `tracing`, `dirs`,
  `walkdir`, `byte-unit` or own size parser (`20MB` units).
- Data model: `Layer` (index, diff_id, digest_id, size, command, files:
  `HashMap<PathBuf, FileInfo>`), `FileInfo` (size, mode, link, is_dir,
  flags added/modified/removed/deleted), `Image` with computed tree.

## Parity verification

- Golden fixtures: generate `docker save`/OCI archives (checked into test
  fixtures or built in CI with Docker) and compare `dive --json` output from
  Go v0.13.1 and Rust (deep equality, tolerant to array order only where
  upstream order is map iteration—preserve order via upstream-style sorted
  keys).
- CI rule fixture table: threshold values around boundaries; compare stdout
  table and exit code.
- Config search tests with temp HOME/XDG dirs and cwd fixtures; compare
  `dive config locations` output.
- PTY snapshot tests for scripted key sequences at fixed terminal sizes.
- Source tests: local archives, mock registry HTTP server (manifest, blobs,
  indexes), Docker Engine API mock for image save/inspect; auto-detection
  order verified with a fake environment.
- Error-path tests: missing image, bad archive, non-docker platform.

## Milestones

| Milestone | Content | Gate |
|---|---|---|
| M1 | CLI/config, archive + OCI + registry sources, layer parsing, analysis engine | `--json` parity on archive fixtures |
| M2 | CI mode + config locations + analysis formulas | CI fixture table + config tests |
| M3 | TUI (layers, file tree, details, filter, keybindings config) | PTY snapshot parity |
| M4 | Docker/podman engine sources, `dive build`, auto-detect, multi-platform, polish | Source matrix + `build` E2E |

## Risks

- Exact wasted space and efficiency formulas (base layer exclusion, duplicate
  handling) must be lifted from upstream source and locked by fixtures, not
  guessed.
- Terminal rendering parity has minor differences across ratatui and gocui;
  normalize whitespace and compare content/order, then tighten.
- Registry/engine sources need mocked APIs for deterministic tests.

## References

- Repo: https://github.com/wagoodman/dive
- README: CI integration, keybindings, UI configuration, sources table
- Upstream analysis code: `dive/filetree`, `dive/image`, `dive/update`
