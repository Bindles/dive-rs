//! Oracle-gated parity test: runs the full differential matrix against the Go v0.13.1 binary.
//! Skipped when ORACLE_BIN is not set.

use std::path::PathBuf;
use std::process::Command;

#[test]
fn oracle_parity_matrix() {
    let Ok(oracle) = std::env::var("ORACLE_BIN") else {
        eprintln!("ORACLE_BIN not set; skipping oracle parity matrix");
        return;
    };
    if !PathBuf::from(&oracle).exists() {
        panic!("ORACLE_BIN points to a missing file: {oracle}");
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let script = manifest
        .join("tests")
        .join("fixtures")
        .join("parity_check.py");
    let work = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("parity-work");
    let status = Command::new("python")
        .arg(&script)
        .arg(env!("CARGO_BIN_EXE_dive"))
        .arg(&oracle)
        .arg(&work)
        .status()
        .expect("run python parity_check.py");
    assert!(status.success(), "differential parity matrix failed");
}
