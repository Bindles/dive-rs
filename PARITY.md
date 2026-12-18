# Parity notes: dive-rs vs dive v0.13.1

Oracle: Go `dive v0.13.1` built from source with `scripts/fetch-oracle.sh`.
Matrix: `tests/fixtures/parity_check.py` — **82 scenarios, all pass**
(JSON exports, CI runs, CLI, config, env and error paths).

## Verified

| Surface | How it is checked | Result |
|---|---|---|
| `--json` export | 11 archives, deep JSON equality against oracle output | equal |
| Efficiency / wasted bytes / user wasted percent | included in the JSON comparison above | equal |
| Whiteouts (`.wh.file`, `.wh.dir`), opaque dirs ignored like upstream, missing-target whiteout | `deep.tar`, `simple.tar`, `whiteout-missing.tar` | equal |
| gzip layers, OCI blob layout (gzip/plain sniffing), `.tar.gz` layer names | `simple-gz.tar`, `simple-oci.tar` | equal |
| History mapping (empty layers, missing history, multi-line commands, `/bin/sh -c ` prefix strip) | `simple.tar`, `short-history.tar`, `single.tar` | equal |
| File metadata: Go `os.FileMode` bits, uid/gid, symlink/hardlink type flags, implicit dirs | `deep.tar` (setuid/setgid/sticky, unicode, spaces, duplicates) | equal |
| CI rules, boundaries, units (`1kB`, `74KiB`, `0.076MB`, `1,000 b`), disabled, misconfigured, report text and ANSI colours, exit codes | 27 CI scenarios (golden stdout in `tests/fixtures/golden/ci/`) | equal |
| CLI help, `help <cmd>`, `completion <shell>`, unknown flag/shorthand errors, missing args, `--version` | exact stdout/stderr/exit comparisons | equal (see version note) |
| Config file search/keys, `--config`, unknown keys, `DIVE_SOURCE`, `CI=true` | config/env scenarios | equal |
| Error paths: unknown source, missing archive, not-a-tar, `docker` missing for `build` | stdout/stderr-first-line/exit comparisons | equal |

## Deliberate differences (recorded, not hidden)

1. **Version string.** The oracle is built from source without ldflags, so it
   prints `dive No version provided`. Release binaries print `dive v0.13.1`;
   dive-rs prints `dive v0.13.1`.
2. **YAML error text.** Invalid YAML messages come from `yaml.v3` upstream and
   `serde_yaml` here. Exit codes and the surrounding lines match; the library
   detail text differs. `config --config` errors are prefixed
   `While parsing config:`, CI errors `ci configuration error:`.
3. **OS error text.** Missing files print the platform error text (Rust
   `No such file or directory (os error 2)` vs Go
   `open x: The system cannot find the file specified.`). The first line
   (`cannot fetch image`) and exit code match.
4. **JSON float formatting.** Go writes `"efficiencyScore": 1`, serde writes
   `1.0`; parsed JSON is equal. Go also HTML-escapes `<`, `>`, `&` in strings;
   serde does not. Neither appears in normal image metadata.
5. **OCI archive without `manifest.json`.** Upstream builds the layer order
   from Go map iteration (random). dive-rs sorts the blob names, so the order
   is deterministic but can differ from a given upstream run.
6. **Engine sources.** `docker` and `podman` run `docker save <image>` /
   `podman save <image>` and parse the stream. Upstream `docker` talks to the
   Docker Engine API over the socket; `podman` already shells out to
   `podman image save`. Not exercised against a live daemon in this pass.
7. **`dive build`.** Runs `docker build -q <args>` (podman likewise) and then
   saves the returned image id. Not exercised against Docker here; only the
   no-docker error path is verified.
8. **TUI.** A working ratatui UI with the documented panes, diff colours,
   filter, collapse, aggregate toggle, attribute toggle, sort toggle and the
   default keybindings from `cmd/root.go` (plus config overrides). It is not a
   gocui clone: layout dimensions, theme colours, mouse support, file
   extraction (`ctrl+e`) and wrap toggle (`ctrl+p`) are not implemented, and
   scripted PTY snapshot parity with Go was not tested.

## Not ported

- `dive config locations` and the `oci-dir`, `oci-archive`, `registry`,
  `containerd`, `containers-storage` sources listed in the catalog spec **do
  not exist in v0.13.1**; the oracle has only `docker`, `podman`,
  `docker-archive` and the subcommands `build`, `completion`, `help`,
  `version`. dive-rs matches the v0.13.1 surface.
- Real Docker/Podman engine integration and live registry pulls (see 6, 7).
- Exact gocui screen parity for the TUI (see 8).
