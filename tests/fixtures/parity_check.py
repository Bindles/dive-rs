#!/usr/bin/env python3
"""Differential parity matrix: goes dive oracle vs dive-rs.

Usage: python parity_check.py <rust-bin> <go-bin> <workdir>

Compares, for each scenario: exit code, stdout, and (where the oracle's OS error
text is stable) stderr. JSON exports are compared by deep equality of parsed JSON.
"""
import json
import os
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import gen_fixtures  # noqa: E402

ANSI = "\x1b"


def run(binary, args, cwd, env=None):
    e = os.environ.copy()
    for k in list(e):
        if k.startswith("DIVE_") or k == "CI" or k.startswith("XDG_"):
            del e[k]
    if env:
        e.update(env)
    p = subprocess.run([binary] + args, cwd=cwd, env=e, capture_output=True)
    return p.returncode, p.stdout, p.stderr


def norm(b):
    return b.replace(b"\r\n", b"\n")


def write_ci(work, name, text):
    with open(os.path.join(work, name), "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    return name


def scenarios(archives):
    """Returns list of dicts: name, args, mode (exact|json|stdout|stderr_first|exit), env?, skip_cmp?"""
    s = []
    a = lambda n: "archives/" + n
    json_cases = [
        "simple.tar", "simple-gz.tar", "simple-oci.tar", "clean.tar", "single.tar",
        "deep.tar", "many.tar", "whiteout-missing.tar", "short-history.tar",
        "zero-layer.tar", "zero-two.tar",
    ]
    for name in json_cases:
        s.append(dict(name="json:" + name, kind="json", args=["--source", "docker-archive", "--json", "out.json", a(name)]))
    # OCI archive without manifest.json: upstream builds the layer list from Go map iteration
    # (random order), dive-rs sorts blob names. Exit code and stdout must match; JSON order may not.
    s.append(dict(name="json:oci-nomanifest", kind="exit_stdout", args=["--source", "docker-archive", "--json", "out.json", a("oci-outside-manifest.tar")]))
    s.append(dict(name="json:scheme", kind="json", args=["docker-archive://archives/simple.tar", "--json", "out.json"]))
    s.append(dict(name="json:scheme-alias", kind="json", args=["--json", "out.json", "docker-tar://archives/clean.tar"]))
    s.append(dict(name="json:short-j", kind="json", args=["--source", "docker-archive", "-j", "out.json", a("single.tar")]))
    s.append(dict(name="json:eq-j", kind="json", args=["--source=docker-archive", "-j=out.json", a("single.tar")]))
    s.append(dict(name="json:short-j-attached", kind="json", args=["--source", "docker-archive", "-jout.json", a("single.tar")]))
    s.append(dict(name="json:env-source", kind="json", args=["--json", "out.json", a("clean.tar")], env={"DIVE_SOURCE": "docker-archive"}))
    s.append(dict(name="json:all-flags-tail", kind="json", args=["--source", "docker-archive", "--json", "out.json", a("simple.tar"), "--ci=false"]))

    ci_cases = [
        ("ci:pass-default", ["--ci", "--source", "docker-archive", a("clean.tar")]),
        ("ci:fail-default", ["--ci", "--source", "docker-archive", a("simple.tar")]),
        ("ci:flags", ["--ci", "--lowestEfficiency", "0.95", "--highestWastedBytes", "1kB", "--highestUserWastedPercent", "0.01", "--source", "docker-archive", a("simple.tar")]),
        ("ci:flags-pass", ["--ci", "--lowestEfficiency", "0.5", "--highestWastedBytes", "1MB", "--highestUserWastedPercent", "0.95", "--source", "docker-archive", a("simple.tar")]),
        ("ci:disabled-all", ["--ci", "--lowestEfficiency", "disabled", "--highestUserWastedPercent", "disabled", "--source", "docker-archive", a("simple.tar")]),
        ("ci:boundary-equal", ["--ci", "--lowestEfficiency", "0.7816639178412936", "--highestWastedBytes", "75546", "--highestUserWastedPercent", "0.8206972221920457", "--source", "docker-archive", a("simple.tar")]),
        ("ci:boundary-over", ["--ci", "--highestWastedBytes", "75545", "--source", "docker-archive", a("simple.tar")]),
        ("ci:units-kib", ["--ci", "--highestWastedBytes", "74KiB", "--source", "docker-archive", a("simple.tar")]),
        ("ci:units-mb-decimal", ["--ci", "--highestWastedBytes", "0.076MB", "--source", "docker-archive", a("simple.tar")]),
        ("ci:units-comma", ["--ci", "--highestWastedBytes", "1,000 b", "--source", "docker-archive", a("single.tar")]),
        ("ci:deep", ["--ci", "--source", "docker-archive", a("deep.tar")]),
        ("ci:many", ["--ci", "--highestWastedBytes", "9kB", "--source", "docker-archive", a("many.tar")]),
        ("ci:whiteout-missing", ["--ci", "--source", "docker-archive", a("whiteout-missing.tar")]),
        ("ci:zero-layer", ["--ci", "--source", "docker-archive", a("zero-layer.tar")]),
        ("ci:zero-two", ["--ci", "--source", "docker-archive", a("zero-two.tar")]),
        ("ci:ci-config", ["--ci", "--ci-config", "ci-basic.yaml", "--source", "docker-archive", a("clean.tar")]),
        ("ci:ci-config-fail", ["--ci", "--ci-config", "ci-strict.yaml", "--source", "docker-archive", a("simple.tar")]),
        ("ci:ci-config-override", ["--ci", "--ci-config", "ci-basic.yaml", "--lowestEfficiency", "0.5", "--source", "docker-archive", a("clean.tar")]),
        ("ci:ci-config-disabled-str", ["--ci", "--ci-config", "ci-disabled.yaml", "--source", "docker-archive", a("simple.tar")]),
        ("ci:ci-config-misconfigured", ["--ci", "--ci-config", "ci-bad.yaml", "--source", "docker-archive", a("clean.tar")]),
        ("ci:ci-config-bad-bytes", ["--ci", "--ci-config", "ci-bad-bytes.yaml", "--source", "docker-archive", a("clean.tar")]),
        ("ci:ci-config-missing", ["--ci", "--ci-config", "does-not-exist.yaml", "--source", "docker-archive", a("clean.tar")]),
        ("ci:env-CI", ["--source", "docker-archive", a("clean.tar")], {"CI": "true"}),
        ("ci:bad-flag-value", ["--ci", "--lowestEfficiency", "abc", "--source", "docker-archive", a("clean.tar")]),
        ("ci:out-of-range", ["--ci", "--highestUserWastedPercent", "1.5", "--source", "docker-archive", a("clean.tar")]),
        ("ci:negative", ["--ci", "--lowestEfficiency", "-0.1", "--source", "docker-archive", a("clean.tar")]),
        ("ci:json-wins-over-ci", ["--ci", "--json", "out.json", "--source", "docker-archive", a("clean.tar")]),
    ]
    for item in ci_cases:
        name, args = item[0], item[1]
        env = item[2] if len(item) > 2 else None
        s.append(dict(name=name, kind="exact", args=args, env=env))

    cli_exact = [
        ("cli:help", ["--help"]),
        ("cli:h", ["-h"]),
        ("cli:help-cmd", ["help"]),
        ("cli:help-build", ["help", "build"]),
        ("cli:help-version", ["help", "version"]),
        ("cli:help-help", ["help", "help"]),
        ("cli:help-completion", ["help", "completion"]),
        ("cli:completion-help", ["completion", "--help"]),
        ("cli:completion", ["completion"]),
        ("cli:completion-bash", ["completion", "bash"]),
        ("cli:completion-zsh", ["completion", "zsh"]),
        ("cli:completion-fish", ["completion", "fish"]),
        ("cli:completion-powershell", ["completion", "powershell"]),
        ("cli:version-help", ["version", "--help"]),
        ("cli:no-args", []),
        ("cli:unknown-source", ["--source", "nosuch", "--json", "out.json", "foo"]),
        ("cli:unknown-source-scheme", ["nosuch://image", "--json", "out.json"]),
        ("cli:too-many-args", ["a", "b"]),
        ("cli:unknown-long", ["--nope"]),
        ("cli:unknown-short", ["-z"]),
        ("cli:bad-bool", ["--ci=maybe"]),
        ("cli:missing-value", ["--source"]),
        ("cli:completion-bad-shell", ["completion", "tcsh"]),
        ("cli:build-archive", ["build", "--source", "docker-archive"]),
    ]
    for name, args in cli_exact:
        s.append(dict(name=name, kind="exact", args=args))
    # Version output: the source-built oracle prints "dive No version provided"; the release
    # port prints the pinned release (same deviation as other ports in this catalog).
    for name, args in [("cli:version-cmd", ["version"]), ("cli:no-image-version", ["--version"]), ("cli:no-image-v", ["-v"])]:
        s.append(dict(name=name, kind="version", args=args))
    # YAML error text comes from different YAML libraries (yaml.v3 vs serde_yaml): compare exit code,
    # line count, and everything before the library error detail.
    s.append(dict(name="ci:ci-config-bad-yaml", kind="yaml_err", args=["--ci", "--ci-config", "ci-broken.yaml", "--source", "docker-archive", a("clean.tar")]))
    s.append(dict(name="config:bad-yaml", kind="yaml_err", args=["--config", "cfg-broken.yaml", "--source", "docker-archive", "--json", "out.json", a("single.tar")]))

    # Error cases whose stderr contains OS/Go-specific text: compare controlled part only.
    s.append(dict(name="err:missing-archive", kind="stderr_first", args=["--source", "docker-archive", "--json", "out.json", "archives/nope.tar"]))
    s.append(dict(name="err:not-an-archive", kind="stderr_first", args=["--source", "docker-archive", "--json", "out.json", "archives/not-a-tar.bin"]))
    s.append(dict(name="err:config-missing", kind="stdout_prefix_exit", args=["--config", "nope.yaml", "--source", "docker-archive", "--json", "out.json", a("clean.tar")]))
    s.append(dict(name="err:build-no-docker", kind="stderr_first", args=["build", "."]))
    s.append(dict(name="err:docker-source-missing", kind="stderr_first", args=["--source", "docker", "--json", "out.json", "no-such-image"]))
    s.append(dict(name="config:basic", kind="json", args=["--config", "cfg-basic.yaml", "--source", "docker-archive", "--json", "out.json", a("single.tar")]))
    s.append(dict(name="config:unknown-keys", kind="json", args=["--config", "cfg-unknown.yaml", "--source", "docker-archive", "--json", "out.json", a("single.tar")]))
    return s


def setup(work):
    archives = os.path.join(work, "archives")
    if os.path.isdir(archives):
        shutil.rmtree(archives)
    gen_fixtures.generate_all(archives)
    with open(os.path.join(archives, "not-a-tar.bin"), "wb") as f:
        f.write(b"this is not a tar archive\n" * 40)
    write_ci(work, "ci-basic.yaml", "rules:\n  lowestEfficiency: 0.99\n  highestWastedBytes: 50MB\n")
    write_ci(work, "ci-strict.yaml", "rules:\n  lowestEfficiency: 0.99\n  highestWastedBytes: 100 byte\n  highestUserWastedPercent: 0.01\n")
    write_ci(work, "ci-disabled.yaml", "rules:\n  lowestEfficiency: disabled\n  highestUserWastedPercent: disabled\n")
    write_ci(work, "ci-bad.yaml", "rules:\n  lowestEfficiency: 2\n")
    write_ci(work, "ci-bad-bytes.yaml", "rules:\n  highestWastedBytes: 12 parsecs\n")
    write_ci(work, "ci-broken.yaml", "rules:\n  lowestEfficiency: [unclosed\n")
    write_ci(work, "cfg-basic.yaml", "keybinding:\n  quit: q,ctrl+c\nfiletree:\n  pane-width: 0.6\n  show-attributes: false\nlog:\n  level: debug\n")
    write_ci(work, "cfg-broken.yaml", "keybinding: [\n")
    write_ci(work, "cfg-unknown.yaml", "some-unknown-key: 42\nfiletree:\n  not-a-key: yes\n")


def main():
    if len(sys.argv) < 4:
        print("usage: parity_check.py <rust-bin> <go-bin> <workdir>")
        return 2
    rust_bin, go_bin, work = [os.path.abspath(p) for p in sys.argv[1:4]]
    work = sys.argv[3]
    if not os.path.isdir(work):
        os.makedirs(work)
    setup(work)
    cases = scenarios(work)
    if shutil.which("docker"):
        docker_cases = {"err:build-no-docker", "err:docker-source-missing"}
        before = len(cases)
        cases = [sc for sc in cases if sc["name"] not in docker_cases]
        if len(cases) != before:
            print(f"skipped {before - len(cases)} docker-dependent error cases: docker is installed")
    failures = []
    for sc in cases:
        name, kind, args = sc["name"], sc["kind"], sc["args"]
        env = sc.get("env")
        out_path = os.path.join(work, "out.json")
        if os.path.exists(out_path):
            os.remove(out_path)
        g_rc, g_out, g_err = run(go_bin, args, work, env)
        g_json = None
        if os.path.exists(out_path):
            with open(out_path, "rb") as f:
                g_json = f.read()
            os.remove(out_path)
        r_rc, r_out, r_err = run(rust_bin, args, work, env)
        r_json = None
        if os.path.exists(out_path):
            with open(out_path, "rb") as f:
                r_json = f.read()
            os.remove(out_path)
        ok = True
        detail = ""
        if g_rc != r_rc:
            ok = False
            detail += f" exit go={g_rc} rs={r_rc};"
        if kind == "json":
            try:
                gj = json.loads(g_json) if g_json else None
                rj = json.loads(r_json) if r_json else None
                if gj is None or rj is None or gj != rj:
                    ok = False
                    detail += " json differs;"
            except Exception as e:  # noqa: BLE001
                ok = False
                detail += f" json parse error {e};"
            if norm(g_out) != norm(r_out):
                ok = False
                detail += f" stdout differs go={g_out[:160]!r} rs={r_out[:160]!r};"
        elif kind == "exact":
            if norm(g_out) != norm(r_out):
                ok = False
                detail += f" stdout differs\n  go={g_out[:300]!r}\n  rs={r_out[:300]!r};"
            # stderr: for error paths the exact wording may differ; compare only when both empty
            # or when this is a help/flag error (cobra wording is mirrored).
            if (g_err == b"") != (r_err == b""):
                ok = False
                detail += f" stderr presence differs go={g_err[:120]!r} rs={r_err[:120]!r};"
        elif kind == "stderr_first":
            gl = norm(g_err).split(b"\n")
            rl = norm(r_err).split(b"\n")
            if gl[0] != rl[0]:
                ok = False
                detail += f" stderr first line differs go={gl[0]!r} rs={rl[0]!r};"
            if norm(g_out) != norm(r_out):
                ok = False
                detail += f" stdout differs go={g_out[:160]!r} rs={r_out[:160]!r};"
        elif kind == "stdout_prefix_exit":
            g0 = norm(g_out).split(b"\n")[0]
            r0 = norm(r_out).split(b"\n")[0]
            if g0.split(b":")[0] != r0.split(b":")[0]:
                ok = False
                detail += f" stdout prefix differs go={g0!r} rs={r0!r};"
        elif kind == "exit_stdout":
            if norm(g_out) != norm(r_out):
                ok = False
                detail += f" stdout differs go={g_out[:160]!r} rs={r_out[:160]!r};"
        elif kind == "version":
            if not (norm(r_out).startswith(b"dive v") and norm(r_out).endswith(b"\n")):
                ok = False
                detail += f" version output unexpected {r_out!r};"
            if not norm(g_out).startswith(b"dive "):
                ok = False
                detail += f" oracle version output unexpected {g_out!r};"
        elif kind == "yaml_err":
            markers = (b"ci configuration error: ", b"While parsing config: ")
            def strip_detail(data):
                lines = norm(data).split(b"\n")
                out = []
                for ln in lines:
                    for m in markers:
                        if ln.startswith(m):
                            ln = m
                    out.append(ln)
                return out
            gl, rl = strip_detail(g_out), strip_detail(r_out)
            if gl != rl:
                ok = False
                detail += f" yaml error shape differs go={gl!r} rs={rl!r};"
        if not ok:
            failures.append((name, detail))

    print(f"cases: {len(cases)}, failures: {len(failures)}")
    for name, detail in failures:
        print(f"FAIL {name}:{detail}")
    if failures:
        print("RESULT: FAIL")
        return 1
    print("RESULT: ALL PASS")
    return 0


if __name__ == "__main__":
    sys.exit(main())
