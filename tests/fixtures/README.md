# Fixtures

- `gen_fixtures.py` — builds the deterministic docker-archive / OCI-archive
  tarballs used by the matrix (docker-save layout, gzip layers, OCI blob
  layout, whiteouts, opaque dirs, special modes, duplicate entries, ties).
- `parity_check.py` — the differential matrix. Usage:
  `python parity_check.py <rust-bin> <go-bin> <workdir>`; prints
  `RESULT: ALL PASS` or the failing scenarios.
- `archives/` — committed copies of the archives referenced by the golden
  tests (`python gen_fixtures.py archives` regenerates all of them).
- `golden/json/*.json` — oracle `dive --json` output for 8 archives.
- `golden/ci/*.stdout` — oracle CI stdout for 6 scenarios, byte for byte
  (ANSI escape codes included). `golden/ci-bad.yaml` is the misconfigured CI
  config used by `misconfigured.stdout`.
