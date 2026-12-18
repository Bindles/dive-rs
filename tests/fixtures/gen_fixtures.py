#!/usr/bin/env python3
"""Generate docker-archive / OCI-archive fixture tarballs for dive-rs parity tests.

Each archive is a `docker save` style tar: manifest.json + config json + layer tars.
Archives are deterministic (fixed mtimes, uid/gid, member order).
"""
import gzip
import hashlib
import io
import json
import os
import sys
import tarfile

FIXED_MTIME = 1700000000


def add_bytes(tf, name, data, mode=0o644, uid=0, gid=0, type_=tarfile.REGTYPE, linkname=""):
    ti = tarfile.TarInfo(name)
    ti.size = len(data) if type_ in (tarfile.REGTYPE, tarfile.AREGTYPE) else 0
    ti.mode = mode
    ti.uid = uid
    ti.gid = gid
    ti.mtime = FIXED_MTIME
    ti.type = type_
    ti.linkname = linkname
    tf.addfile(ti, io.BytesIO(data) if ti.size else None)


def layer_tar(entries):
    """entries: list of dicts: name, data(optional), mode, uid, gid, type, link"""
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w", format=tarfile.PAX_FORMAT) as tf:
        for e in entries:
            add_bytes(
                tf, e["name"], e.get("data", b""),
                mode=e.get("mode", 0o644), uid=e.get("uid", 0), gid=e.get("gid", 0),
                type_=e.get("type", tarfile.REGTYPE), linkname=e.get("link", ""),
            )
    return buf.getvalue()


def archive(path, layers, history, repotag="fixture:latest", blob_layout=False, gzip_layers=False,
            include_manifest=True, gzip_outer=False):
    """layers: list of (entries, diff_id); history: list of (created_by, size, empty_layer)."""
    out = io.BytesIO()
    layer_blobs = []
    for entries, _diff in layers:
        raw = layer_tar(entries)
        if gzip_layers:
            raw = gzip.compress(raw, mtime=0)
        layer_blobs.append(raw)
    config = {
        "architecture": "amd64",
        "os": "linux",
        "created": "2024-01-01T00:00:00Z",
        "config": {},
        "rootfs": {"type": "layers", "diff_ids": [d for _, d in layers]},
        "history": [
            {"created": "2024-01-01T00:00:00Z", "created_by": cb, "empty_layer": el, "author": "fixture"}
            for cb, _size, el in history
        ],
    }
    cfg_bytes = json.dumps(config).encode()
    if blob_layout:
        cfg_name = "blobs/sha256/" + hashlib.sha256(cfg_bytes).hexdigest()
        names = []
        for raw in layer_blobs:
            nm = "blobs/sha256/" + hashlib.sha256(raw).hexdigest()
            names.append(nm)
    else:
        cfg_name = "config.json"
        names = ["%s/layer.tar%s" % ("l%02d" % i, ".gz" if gzip_layers else "") for i in range(len(layers))]

    with tarfile.open(fileobj=out, mode="w", format=tarfile.PAX_FORMAT) as tf:
        for nm, raw in zip(names, layer_blobs):
            add_bytes(tf, nm, raw, mode=0o644)
        add_bytes(tf, cfg_name, cfg_bytes, mode=0o644)
        if blob_layout:
            add_bytes(tf, "oci-layout", b'{"imageLayoutVersion":"1.0.0"}', mode=0o644)
        if include_manifest:
            manifest = [{"Config": cfg_name, "RepoTags": [repotag], "Layers": names}]
            add_bytes(tf, "manifest.json", json.dumps(manifest).encode(), mode=0o644)
            add_bytes(tf, "repositories", json.dumps({repotag.split(":")[0]: {repotag.split(":")[1]: "l00"}}).encode(), mode=0o644)
    payload = out.getvalue()
    if gzip_outer:
        payload = gzip.compress(payload, mtime=0)
    with open(path, "wb") as f:
        f.write(payload)


def simple_fixture(path, **kw):
    """Three layers: base, app layer (edit + add + delete + duplicate), top layer (opaque dir + dir delete)."""
    l1 = [
        {"name": "bin/", "type": tarfile.DIRTYPE, "mode": 0o755},
        {"name": "bin/sh", "data": b"#!/bin/sh\n" + b"a" * 40000, "mode": 0o755, "uid": 0, "gid": 0},
        {"name": "etc/", "type": tarfile.DIRTYPE, "mode": 0o755},
        {"name": "etc/os-release", "data": b"NAME=fixture\nVERSION=1\n", "mode": 0o644},
        {"name": "usr/", "type": tarfile.DIRTYPE, "mode": 0o755},
        {"name": "usr/lib/", "type": tarfile.DIRTYPE, "mode": 0o755},
        {"name": "usr/lib/data.bin", "data": b"B" * 30000, "mode": 0o644},
        {"name": "usr/lib/keep.txt", "data": b"keep\n", "mode": 0o644},
        {"name": "usr/bin/", "type": tarfile.DIRTYPE, "mode": 0o755},
        {"name": "usr/bin/tool", "data": b"T" * 12000, "mode": 0o755},
        {"name": "usr/bin/tool-link", "type": tarfile.SYMTYPE, "link": "tool", "mode": 0o777},
        {"name": "usr/bin/tool-hard", "type": tarfile.LNKTYPE, "link": "usr/bin/tool", "mode": 0o755},
        {"name": "var/", "type": tarfile.DIRTYPE, "mode": 0o755},
        {"name": "var/cache/", "type": tarfile.DIRTYPE, "mode": 0o755},
        {"name": "var/cache/old.txt", "data": b"old-cache-file\n" * 100, "mode": 0o644},
        {"name": "var/cache/old2.txt", "data": b"old-cache-file-2\n" * 50, "mode": 0o644},
    ]
    l2 = [
        {"name": "etc/os-release", "data": b"NAME=fixture\nVERSION=2\n", "mode": 0o644},
        {"name": "app/", "type": tarfile.DIRTYPE, "mode": 0o755},
        {"name": "app/main", "data": b"M" * 25000, "mode": 0o755, "uid": 1000, "gid": 1000},
        {"name": "app/config.toml", "data": b"[app]\nport = 8080\n", "mode": 0o644},
        {"name": "app/dup.bin", "data": b"B" * 30000, "mode": 0o644},
        {"name": "var/cache/.wh.old.txt", "data": b"", "mode": 0o644},
        {"name": "var/cache/new.txt", "data": b"new\n", "mode": 0o644},
        {"name": "usr/bin/tool", "data": b"T" * 12000, "mode": 0o755},
    ]
    l3 = [
        {"name": "app/.wh..wh..opq", "data": b"", "mode": 0o644},
        {"name": "app/new.txt", "data": b"fresh\n", "mode": 0o644},
        {"name": "app/main", "data": b"M" * 25000, "mode": 0o755, "uid": 1000, "gid": 1000},
        {"name": ".wh.var", "data": b"", "mode": 0o644},
        {"name": "opt/", "type": tarfile.DIRTYPE, "mode": 0o755},
        {"name": "opt/empty", "data": b"", "mode": 0o644},
    ]
    layers = [
        (l1, "sha256:" + "1" * 64),
        (l2, "sha256:" + "2" * 64),
        (l3, "sha256:" + "3" * 64),
    ]
    history = [
        ("/bin/sh -c #(nop)  CMD [\"/bin/sh\"]", 0, True),
        ("/bin/sh -c #(nop) ADD file:base in / ", 0, False),
        ("/bin/sh -c apk add --no-cache curl && echo build", 0, False),
        ("/bin/sh -c #(nop)  LABEL org.opencontainers.image.title=fixture", 0, True),
        ("/bin/sh -c add-user-data  # multi\nline command", 0, False),
    ]
    archive(path, layers, history, **kw)


def clean_fixture(path):
    l1 = [
        {"name": "dir/", "type": tarfile.DIRTYPE, "mode": 0o755},
        {"name": "dir/a.txt", "data": b"a" * 100, "mode": 0o644},
    ]
    l2 = [
        {"name": "dir/b.txt", "data": b"b" * 200, "mode": 0o644},
        {"name": "dir/c.txt", "data": b"c" * 300, "mode": 0o644},
    ]
    archive(path, [(l1, "sha256:" + "a" * 64), (l2, "sha256:" + "b" * 64)],
            [("/bin/sh -c add base", 0, False), ("/bin/sh -c add user files", 0, False)],
            repotag="clean:latest")


def single_layer_fixture(path):
    l1 = [
        {"name": "hello.txt", "data": b"hello\n", "mode": 0o644},
        {"name": "sub/", "type": tarfile.DIRTYPE, "mode": 0o755},
        {"name": "sub/x.bin", "data": bytes(range(256)) * 10, "mode": 0o600},
    ]
    archive(path, [(l1, "sha256:" + "c" * 64)], [("/bin/sh -c echo one layer", 0, False)], repotag="single:latest")


def deep_fixture(path):
    """Deep dirs, unusual modes (setuid/setgid/sticky), unicode/space names, duplicate entries in one layer."""
    l1 = [
        {"name": "./", "type": tarfile.DIRTYPE, "mode": 0o755},
        {"name": "a/b/c/d/e/f/", "type": tarfile.DIRTYPE, "mode": 0o750, "uid": 7, "gid": 8},
        {"name": "a/b/c/d/e/f/leaf.txt", "data": b"leaf\n", "mode": 0o640},
        {"name": "a/b/setuid", "data": b"S" * 500, "mode": 0o4755},
        {"name": "a/b/setgid", "data": b"G" * 300, "mode": 0o2755},
        {"name": "a/b/sticky/", "type": tarfile.DIRTYPE, "mode": 0o1777},
        {"name": "a/b/sticky/file", "data": b"st\n", "mode": 0o666, "uid": 123456, "gid": 654321},
        {"name": "a/b/with space.txt", "data": b"space\n", "mode": 0o644},
        {"name": "a/b/unicode-\u00e9\u4e2d\u6587.txt", "data": b"unicode\n", "mode": 0o644},
        {"name": "a/b/dupe.txt", "data": b"first\n", "mode": 0o644},
        {"name": "a/b/dupe.txt", "data": b"second-longer\n", "mode": 0o644},
        {"name": "a/b/.hidden", "data": b"hidden\n", "mode": 0o600},
    ]
    l2 = [
        {"name": "a/b/c/d/e/f/leaf.txt", "data": b"leaf-v2\n", "mode": 0o640},
        {"name": "a/b/c/d/e/f/", "type": tarfile.DIRTYPE, "mode": 0o750},
        {"name": "a/b/setuid", "data": b"S" * 500, "mode": 0o755},  # mode change only
        {"name": "a/b/extra", "data": b"x" * 1024, "mode": 0o644},
        {"name": "a/b/extra2", "data": b"y" * 1024, "mode": 0o644},  # equal-size tie
        {"name": "a/b/extra3", "data": b"z" * 1024, "mode": 0o644},  # equal-size tie
        {"name": "a/b/c/d/e/f/leaf.txt", "data": b"leaf-v3\n", "mode": 0o640},
    ]
    l3 = [
        {"name": "a/b/.wh.extra", "data": b"", "mode": 0o644},
        {"name": "a/b/extra2", "data": b"y" * 1024, "mode": 0o644},
        {"name": "a/.wh.b", "data": b"", "mode": 0o644},
        {"name": "top.txt", "data": b"top\n", "mode": 0o644},
    ]
    history = [
        ("/bin/sh -c #(nop) ADD dir:base in / ", 0, False),
        ("/bin/sh -c layer two", 0, False),
        ("/bin/sh -c layer three", 0, False),
    ]
    archive(path, [(l1, "sha256:" + "d" * 64), (l2, "sha256:" + "e" * 64), (l3, "sha256:" + "f" * 64)], history)


def many_layers_fixture(path):
    """Six layers that repeatedly overwrite shared files: tests tie-breaks and the V2-style aggregated math."""
    layers = []
    history = []
    blob = b"0123456789abcdef" * 64
    for i in range(6):
        entries = [
            {"name": "shared/", "type": tarfile.DIRTYPE, "mode": 0o755},
            {"name": "shared/a.bin", "data": blob[: 1024 * (i + 1)], "mode": 0o644},
            {"name": "shared/b.bin", "data": blob[: 2048], "mode": 0o644},
            {"name": f"layer{i}/", "type": tarfile.DIRTYPE, "mode": 0o755},
            {"name": f"layer{i}/file.txt", "data": (f"layer {i}\n" * (i + 1)).encode(), "mode": 0o644},
        ]
        if i > 0:
            entries.append({"name": f"layer{i - 1}/.wh.file.txt", "data": b"", "mode": 0o644})
        layers.append((entries, "sha256:" + ("%x" % (i + 10)) * 64))
        history.append((f"/bin/sh -c step {i}", 0, False))
    archive(path, layers, history, repotag="many:latest")


def whiteout_missing_fixture(path):
    """Whiteout for a path that never existed; also whiteout of a directory."""
    l1 = [
        {"name": "d/", "type": tarfile.DIRTYPE, "mode": 0o755},
        {"name": "d/x.txt", "data": b"x" * 300, "mode": 0o644},
        {"name": "d/sub/", "type": tarfile.DIRTYPE, "mode": 0o755},
        {"name": "d/sub/y.txt", "data": b"y" * 500, "mode": 0o644},
        {"name": "gone.txt", "data": b"gone\n", "mode": 0o644},
    ]
    l2 = [
        {"name": "gone.txt", "data": b"gone-never-existed\n", "mode": 0o644},
        {"name": "never/.wh.existed", "data": b"", "mode": 0o644},
        {"name": "d/.wh.sub", "data": b"", "mode": 0o644},
        {"name": "d/new.txt", "data": b"new\n", "mode": 0o644},
        {"name": "d/x.txt", "data": b"x" * 300, "mode": 0o644},
    ]
    l3 = [
        {"name": "d/x.txt", "data": b"x" * 300, "mode": 0o644},
        {"name": "never2.txt", "data": b"n" * 10, "mode": 0o644},
    ]
    history = [
        ("/bin/sh -c base", 0, False),
        ("/bin/sh -c whiteouts", 0, False),
        ("/bin/sh -c again", 0, False),
    ]
    archive(path, [(l1, "sha256:" + "1a" * 32), (l2, "sha256:" + "2b" * 32), (l3, "sha256:" + "3c" * 32)], history)


def short_history_fixture(path):
    """Fewer history entries than layers; first history entry is empty_layer."""
    l1 = [{"name": "one.txt", "data": b"1" * 40, "mode": 0o644}]
    l2 = [{"name": "two.txt", "data": b"2" * 60, "mode": 0o644}]
    l3 = [{"name": "three.txt", "data": b"3" * 80, "mode": 0o644}]
    history = [("/bin/sh -c #(nop) CMD [\"sh\"]", 0, True), ("/bin/sh -c only-one", 0, False)]
    archive(path, [(l1, "sha256:" + "aa" * 32), (l2, "sha256:" + "bb" * 32), (l3, "sha256:" + "cc" * 32)], history)


def generate_all(out):
    os.makedirs(out, exist_ok=True)
    j = lambda n: os.path.join(out, n)
    simple_fixture(j("simple.tar"))
    simple_fixture(j("simple-gz.tar"), gzip_layers=True)
    simple_fixture(j("simple-oci.tar"), blob_layout=True)
    simple_fixture(j("oci-outside-manifest.tar"), blob_layout=True, include_manifest=False)
    clean_fixture(j("clean.tar"))
    single_layer_fixture(j("single.tar"))
    deep_fixture(j("deep.tar"))
    many_layers_fixture(j("many.tar"))
    whiteout_missing_fixture(j("whiteout-missing.tar"))
    short_history_fixture(j("short-history.tar"))
    # zero-user-size: one layer only that is empty
    archive(j("zero-layer.tar"), [([], "sha256:" + "00" * 32)], [("/bin/sh -c nothing", 0, False)])
    # multi-layer with no entries at all
    archive(j("zero-two.tar"), [([], "sha256:" + "00" * 32), ([], "sha256:" + "01" * 32)],
            [("/bin/sh -c a", 0, False), ("/bin/sh -c b", 0, False)])


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else "."
    generate_all(out)
    print("wrote fixtures in", out)


if __name__ == "__main__":
    main()
