//! Golden CLI parity tests. The golden files were captured from the Go v0.13.1 oracle.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_dive")
}

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
}

fn tmp_out(name: &str) -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let _ = fs::create_dir_all(&p);
    p.push(format!("{name}-{}.json", std::process::id()));
    let _ = fs::remove_file(&p);
    p
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run(args: &[&str]) -> Out {
    let output = Command::new(bin())
        .args(args)
        .current_dir(fixtures())
        .env_remove("CI")
        .env_remove("DIVE_SOURCE")
        .env_remove("DIVE_IGNORE_ERRORS")
        .output()
        .expect("run dive");
    Out {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        stderr: String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n"),
    }
}

fn read_fixture(rel: &str) -> String {
    fs::read_to_string(fixtures().join(rel))
        .unwrap_or_else(|e| panic!("read {rel}: {e}"))
        .replace("\r\n", "\n")
}

fn json_eq(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value::*;
    match (a, b) {
        (Number(x), Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(fx), Some(fy)) => fx == fy,
            _ => x == y,
        },
        (Array(x), Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| json_eq(p, q))
        }
        (Object(x), Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).map(|w| json_eq(v, w)).unwrap_or(false))
        }
        _ => a == b,
    }
}

#[test]
fn json_export_matches_oracle_golden() {
    let cases = [
        "simple",
        "deep",
        "many",
        "clean",
        "single",
        "simple-gz",
        "simple-oci",
        "whiteout-missing",
    ];
    for name in cases {
        let out = tmp_out(&format!("export-{name}"));
        let out_s = out.to_str().unwrap();
        let archive = format!("archives/{name}.tar");
        let r = run(&["--source", "docker-archive", "--json", out_s, &archive]);
        assert_eq!(r.code, 0, "{name}: stderr={}", r.stderr);
        assert!(
            r.stdout.contains("Analyzing image..."),
            "{name}: stdout={}",
            r.stdout
        );
        let got: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&out).unwrap()).unwrap();
        let want: serde_json::Value =
            serde_json::from_str(&read_fixture(&format!("golden/json/{name}.json"))).unwrap();
        assert!(
            json_eq(&got, &want),
            "{name}: JSON differs from oracle golden"
        );
        let _ = fs::remove_file(&out);
    }
}

#[test]
fn scheme_forms_select_archive_source() {
    for prefix in ["docker-archive://", "docker-tar://"] {
        let out = tmp_out("scheme");
        let out_s = out.to_str().unwrap();
        let arg = format!("{prefix}archives/clean.tar");
        let r = run(&[&arg, "--json", out_s]);
        assert_eq!(r.code, 0, "stderr={}", r.stderr);
        // The alias docker-tar:// is reported with the canonical name upstream prints.
        assert!(r
            .stdout
            .contains("Image Source: \x1b[0mdocker-archive://archives/clean.tar"));
        let got: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&out).unwrap()).unwrap();
        let want: serde_json::Value =
            serde_json::from_str(&read_fixture("golden/json/clean.json")).unwrap();
        assert!(json_eq(&got, &want));
        let _ = fs::remove_file(&out);
    }
}

#[test]
fn ci_golden_outputs() {
    let cases: &[(&[&str], i32, &str)] = &[
        (
            &["--ci", "--source", "docker-archive", "archives/clean.tar"],
            0,
            "golden/ci/pass-default.stdout",
        ),
        (
            &["--ci", "--source", "docker-archive", "archives/simple.tar"],
            1,
            "golden/ci/fail-default.stdout",
        ),
        (
            &[
                "--ci",
                "--lowestEfficiency",
                "0.95",
                "--highestWastedBytes",
                "1kB",
                "--highestUserWastedPercent",
                "0.01",
                "--source",
                "docker-archive",
                "archives/simple.tar",
            ],
            1,
            "golden/ci/flags-fail.stdout",
        ),
        (
            &[
                "--ci",
                "--ci-config",
                "golden/ci-bad.yaml",
                "--source",
                "docker-archive",
                "archives/clean.tar",
            ],
            1,
            "golden/ci/misconfigured.stdout",
        ),
        (
            &[
                "--ci",
                "--lowestEfficiency",
                "disabled",
                "--highestUserWastedPercent",
                "disabled",
                "--source",
                "docker-archive",
                "archives/simple.tar",
            ],
            0,
            "golden/ci/disabled-all.stdout",
        ),
        (
            &["--ci", "--source", "docker-archive", "archives/deep.tar"],
            1,
            "golden/ci/deep.stdout",
        ),
    ];
    for (args, code, golden) in cases {
        let r = run(args);
        assert_eq!(r.code, *code, "args={args:?} stderr={}", r.stderr);
        assert_eq!(r.stdout, read_fixture(golden), "args={args:?}");
    }
}

#[test]
fn help_version_and_completion_assets() {
    let r = run(&["--help"]);
    assert_eq!(r.code, 0);
    assert_eq!(r.stdout, read_fixture("../../assets/help.txt"));
    for topic in [
        "help",
        "help build",
        "help version",
        "help help",
        "help completion",
    ] {
        let args: Vec<&str> = topic.split(' ').collect();
        let r = run(&args);
        assert_eq!(r.code, 0, "{topic}");
        assert!(!r.stdout.is_empty(), "{topic}");
    }
    assert_eq!(
        run(&["help", "build"]).stdout,
        read_fixture("../../assets/build-help-cmd.txt")
    );
    for (shell, asset) in [
        ("bash", "completion-bash.sh"),
        ("zsh", "completion-zsh.sh"),
        ("fish", "completion-fish.fish"),
        ("powershell", "completion-powershell.ps1"),
    ] {
        let r = run(&["completion", shell]);
        assert_eq!(r.code, 0, "{shell}");
        assert_eq!(
            r.stdout,
            read_fixture(&format!("../../assets/{asset}")),
            "{shell}"
        );
    }
    // Unknown completion shell prints the completion help (cobra behaviour) and exits 0.
    let r = run(&["completion", "tcsh"]);
    assert_eq!(r.code, 0);
    assert!(r
        .stdout
        .starts_with("Generate the autocompletion script for dive"));
    for args in [vec!["version"], vec!["--version"], vec!["-v"]] {
        let r = run(&args);
        assert_eq!(r.code, 0);
        assert_eq!(r.stdout, "dive v0.13.1\n");
    }
}

#[test]
fn cli_error_shapes() {
    let r = run(&[]);
    assert_eq!(r.code, 1);
    assert_eq!(r.stdout, "No image argument given\n");

    let r = run(&["--source", "nosuch", "--json", "x.json", "foo"]);
    assert_eq!(r.code, 1);
    assert_eq!(r.stdout, "unable to determine image source: nosuch\n");

    let r = run(&["--nope"]);
    assert_eq!(r.code, 1);
    assert_eq!(r.stdout, "unknown flag: --nope\n");
    assert!(r
        .stderr
        .starts_with("Error: unknown flag: --nope\nUsage:\n  dive [IMAGE] [flags]\n"));
    assert!(r.stderr.ends_with("command.\n\n"));

    let r = run(&["-z"]);
    assert_eq!(r.code, 1);
    assert_eq!(r.stdout, "unknown shorthand flag: 'z' in -z\n");

    let r = run(&["a", "b"]);
    assert_eq!(r.code, 1);
    assert_eq!(r.stdout, "accepts at most 1 arg(s), received 2\n");

    let r = run(&["--ci=maybe"]);
    assert_eq!(r.code, 1);
    assert!(r
        .stdout
        .contains("invalid argument \"maybe\" for \"--ci\" flag"));

    let r = run(&["--source"]);
    assert_eq!(r.code, 1);
    assert_eq!(r.stdout, "flag needs an argument: --source\n");
}

#[test]
fn archive_error_paths() {
    let out = tmp_out("missing");
    let out_s = out.to_str().unwrap();
    let r = run(&[
        "--source",
        "docker-archive",
        "--json",
        out_s,
        "archives/nope.tar",
    ]);
    assert_eq!(r.code, 1);
    assert!(r.stdout.contains("Image Source: "));
    assert!(r.stderr.starts_with("cannot fetch image\n"));
    assert!(!out.exists());

    // Garbage input: upstream prints the tar error to stdout and exits 1.
    let garbage = tmp_out("garbage");
    fs::write(&garbage, b"this is not a tar archive\n".repeat(40)).unwrap();
    let r = run(&[
        "--source",
        "docker-archive",
        "--json",
        out_s,
        garbage.to_str().unwrap(),
    ]);
    assert_eq!(r.code, 1);
    assert!(
        r.stdout.ends_with("archive/tar: invalid tar header\n"),
        "{}",
        r.stdout
    );
    assert!(r.stderr.is_empty());
    let _ = fs::remove_file(&garbage);
}

#[test]
fn config_file_message_and_unknown_keys() {
    let cfg = tmp_out("cfg");
    fs::write(
        &cfg,
        "keybinding:\n  quit: q\nunknown-key: 1\nfiletree:\n  pane-width: 0.7\n",
    )
    .unwrap();
    let out = tmp_out("cfgout");
    let r = run(&[
        "--config",
        cfg.to_str().unwrap(),
        "--source",
        "docker-archive",
        "--json",
        out.to_str().unwrap(),
        "archives/single.tar",
    ]);
    assert_eq!(r.code, 0, "stderr={}", r.stderr);
    assert!(r
        .stdout
        .starts_with(&format!("Using config file: {}\n", cfg.display())));
    let got: serde_json::Value = serde_json::from_str(&fs::read_to_string(&out).unwrap()).unwrap();
    let want: serde_json::Value =
        serde_json::from_str(&read_fixture("golden/json/single.json")).unwrap();
    assert!(json_eq(&got, &want));
    let _ = fs::remove_file(&cfg);
    let _ = fs::remove_file(&out);
}
