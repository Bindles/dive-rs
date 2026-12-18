//! Unit tests for the pure parts of dive-rs.

use dive_rs::analyze::{analyze, efficiency};
use dive_rs::archive::{go_file_mode, parse_layer_tar};
use dive_rs::ci::{CiEvalOptions, CiEvaluator};
use dive_rs::config::DiveConfig;
use dive_rs::humanize::{bytes, parse_bytes, xxh64};
use dive_rs::tree::{clean_path, stack_tree_range, DiffType, FileInfo, FileTree};
use std::collections::BTreeMap;

#[test]
fn xxh64_matches_reference_vectors() {
    // Values computed with github.com/cespare/xxhash/v2 (the hash upstream uses).
    assert_eq!(xxh64(b""), 0xef46db3751d8e999);
    assert_eq!(xxh64(b"a"), 0xd24ec4f1a98c6e5b);
    assert_eq!(xxh64(b"abc"), 0x44bc2cf5ad770999);
    assert_eq!(xxh64(b"hello world"), 0x45ab6734b21e6968);
    assert_eq!(
        xxh64(b"The quick brown fox jumps over the lazy dog"),
        0x0b242d361fda71bc
    );
    assert_eq!(
        xxh64(b"0123456789abcdef0123456789abcdef0123456789abcdef"),
        0xe35216444a3c253b
    );
    let big: Vec<u8> = (0..40000).map(|i| b'a' + (i % 26) as u8).collect();
    assert_eq!(xxh64(&big), 0xef67daae72835bb0);
}

#[test]
fn humanize_bytes_matches_go() {
    assert_eq!(bytes(0), "0 B");
    assert_eq!(bytes(9), "9 B");
    assert_eq!(bytes(10), "10 B");
    assert_eq!(bytes(999), "999 B");
    assert_eq!(bytes(1000), "1.0 kB");
    assert_eq!(bytes(1500), "1.5 kB");
    assert_eq!(bytes(12000), "12 kB");
    assert_eq!(bytes(24000), "24 kB");
    assert_eq!(bytes(75546), "76 kB");
    assert_eq!(bytes(82854982), "83 MB");
    assert_eq!(bytes(1_000_000_000), "1.0 GB");
}

#[test]
fn parse_bytes_matches_go_humanize() {
    assert_eq!(parse_bytes("1kB").unwrap(), 1000);
    assert_eq!(parse_bytes("42 MB").unwrap(), 42_000_000);
    assert_eq!(parse_bytes("42 mib").unwrap(), 44_040_192);
    assert_eq!(parse_bytes("1,000 b").unwrap(), 1000);
    assert_eq!(parse_bytes("0.076MB").unwrap(), 76_000);
    assert_eq!(
        parse_bytes("100 byte").unwrap_err(),
        "unhandled size name: byte"
    );
    assert_eq!(
        parse_bytes("12 parsecs").unwrap_err(),
        "unhandled size name: parsecs"
    );
    // No leading digits: Go's ParseFloat fails before the suffix lookup.
    assert!(parse_bytes("disabled")
        .unwrap_err()
        .starts_with("strconv.ParseFloat"));
    assert!(parse_bytes("")
        .unwrap_err()
        .starts_with("strconv.ParseFloat"));
}

#[test]
fn clean_path_follows_go_path_clean() {
    assert_eq!(clean_path(""), ".");
    assert_eq!(clean_path("a/b/"), "a/b");
    assert_eq!(clean_path("./a/./b"), "a/b");
    assert_eq!(clean_path("a/../b"), "b");
    assert_eq!(clean_path("../a"), "../a");
    assert_eq!(clean_path("/../../a"), "/a");
    assert_eq!(clean_path("//a///b"), "/a/b");
    assert_eq!(clean_path("a/b/.."), "a");
}

fn info(path: &str, data: &[u8], mode: u32, is_dir: bool) -> FileInfo {
    FileInfo {
        path: path.to_string(),
        type_flag: if is_dir { b'5' } else { b'0' },
        linkname: String::new(),
        hash: if is_dir { 0 } else { xxh64(data) },
        size: if is_dir { 0 } else { data.len() as i64 },
        mode,
        uid: 0,
        gid: 0,
        is_dir,
    }
}

#[test]
fn go_file_mode_sets_dir_and_special_bits() {
    assert_eq!(go_file_mode(0o644, b'0'), 0o644);
    assert_eq!(go_file_mode(0o755, b'5'), 0x8000_0000 | 0o755);
    assert_eq!(go_file_mode(0o4755, b'0'), 0o755 | (1 << 23));
    assert_eq!(go_file_mode(0o2755, b'0'), 0o755 | (1 << 22));
    assert_eq!(go_file_mode(0o1777, b'5'), 0o777 | (1 << 20) | (1 << 31));
    assert_eq!(go_file_mode(0o777, b'2'), 0o777 | (1 << 27));
}

#[test]
fn layer_tar_parsing_builds_paths_and_whiteouts() {
    // Build a small tar in memory with the tar crate writer.
    let mut buf = Vec::new();
    {
        let mut b = tar::Builder::new(&mut buf);
        let mut h = tar::Header::new_gnu();
        h.set_size(5);
        h.set_mode(0o644);
        h.set_entry_type(tar::EntryType::Regular);
        h.set_path("etc/hello.txt").unwrap();
        h.set_cksum();
        b.append(&h, &b"hello"[..]).unwrap();
        let mut w = tar::Header::new_gnu();
        w.set_size(0);
        w.set_mode(0o644);
        w.set_entry_type(tar::EntryType::Regular);
        w.set_path("etc/.wh.hello.txt").unwrap();
        w.set_cksum();
        b.append(&w, &[][..]).unwrap();
        b.finish().unwrap();
    }
    let tree = parse_layer_tar("l00/layer.tar", &buf[..]).unwrap();
    assert_eq!(tree.name, "l00/layer.tar");
    assert_eq!(tree.file_size, 5);
    let hello = tree.get_node("/etc/hello.txt").unwrap();
    assert_eq!(tree.nodes[hello].info.size, 5);
    assert_eq!(tree.nodes[hello].info.hash, xxh64(b"hello"));
    let wh = tree.get_node("/etc/.wh.hello.txt").unwrap();
    assert!(tree.is_whiteout(wh));
    assert_eq!(tree.node_path(wh), "/etc/hello.txt");
    // implicit directories have empty FileInfo
    let etc = tree.get_node("/etc").unwrap();
    assert_eq!(tree.nodes[etc].info.path, "");
    assert!(!tree.nodes[etc].info.is_dir);
}

#[test]
fn stack_and_compare_marks_added_modified_removed() {
    let mut lower = FileTree::new();
    lower.add_path("keep.txt", info("keep.txt", b"same", 0o644, false));
    lower.add_path("edit.txt", info("edit.txt", b"old", 0o644, false));
    lower.add_path("gone.txt", info("gone.txt", b"bye", 0o644, false));

    let mut upper = FileTree::new();
    upper.add_path("keep.txt", info("keep.txt", b"same", 0o644, false));
    upper.add_path("edit.txt", info("edit.txt", b"new!", 0o644, false));
    upper.add_path("new.txt", info("new.txt", b"hi", 0o644, false));
    upper.add_path(".wh.gone.txt", info(".wh.gone.txt", b"", 0o644, false));

    let fatal = lower.compare_and_mark(&upper);
    assert!(fatal.is_empty());
    let d = |p: &str| lower.nodes[lower.get_node(p).unwrap()].diff;
    assert_eq!(d("/keep.txt"), DiffType::Unmodified);
    assert_eq!(d("/edit.txt"), DiffType::Modified);
    assert_eq!(d("/new.txt"), DiffType::Added);
    assert_eq!(d("/gone.txt"), DiffType::Removed);

    // Stack: whiteout removes the path, other entries replace payloads.
    let mut stacked = FileTree::new();
    stacked.add_path("gone.txt", info("gone.txt", b"bye", 0o644, false));
    stacked.add_path("edit.txt", info("edit.txt", b"old", 0o644, false));
    let failed = stacked.stack(&upper);
    assert!(failed.is_empty());
    assert!(stacked.get_node("/gone.txt").is_none());
    let e = stacked.get_node("/edit.txt").unwrap();
    assert_eq!(stacked.nodes[e].info.size, 4);
    assert!(stacked.get_node("/new.txt").is_some());
}

#[test]
fn efficiency_matches_dive_formula() {
    // Layer 0: a.txt (100) + b.txt (50). Layer 1: a.txt (100, duplicate) + c.txt (150).
    let mut l0 = FileTree::new();
    l0.add_path("a.txt", info("a.txt", &[b'a'; 100], 0o644, false));
    l0.add_path("b.txt", info("b.txt", &[b'b'; 50], 0o644, false));
    let mut l1 = FileTree::new();
    l1.add_path("a.txt", info("a.txt", &[b'a'; 100], 0o644, false));
    l1.add_path("c.txt", info("c.txt", &[b'c'; 150], 0o644, false));
    let (score, ineff) = efficiency(&[l0.clone(), l1.clone()]);
    assert_eq!(ineff.len(), 1);
    assert_eq!(ineff[0].path, "/a.txt");
    assert_eq!(ineff[0].count, 2);
    assert_eq!(ineff[0].cumulative_size, 200);
    // minimum sizes: a=100, b=50, c=150 -> 300; cumulative: a=200, b=50, c=150 -> 400
    assert!((score - 0.75).abs() < 1e-12);
    let a = analyze(&[l0, l1], &[150, 250]);
    assert_eq!(a.size_bytes, 400);
    assert_eq!(a.user_size_bytes, 250);
    assert_eq!(a.wasted_bytes, 200);
    assert!((a.wasted_user_percent - 0.8).abs() < 1e-12);
}

#[test]
fn stack_tree_range_copies_base_tree() {
    let mut l0 = FileTree::new();
    l0.add_path("a.txt", info("a.txt", b"a", 0o644, false));
    let mut l1 = FileTree::new();
    l1.add_path("a.txt", info("a.txt", b"aa", 0o644, false));
    l1.add_path("b.txt", info("b.txt", b"b", 0o644, false));
    // stop = 0 stacks trees[0] onto a copy of trees[0]: payload stays size 1 and b.txt is absent.
    let s = stack_tree_range(&[l0.clone(), l1.clone()], 0, 0).unwrap();
    let a = s.get_node("/a.txt").unwrap();
    assert_eq!(s.nodes[a].info.size, 1);
    assert!(s.get_node("/b.txt").is_none());
    // stop = 1 adds trees[1] on top.
    let s = stack_tree_range(&[l0, l1], 0, 1).unwrap();
    let a = s.get_node("/a.txt").unwrap();
    assert_eq!(s.nodes[a].info.size, 2);
    assert!(s.get_node("/b.txt").is_some());
}

fn opts(low: &str, bytes_max: &str, user_pct: &str) -> CiEvalOptions {
    let mut v = BTreeMap::new();
    v.insert("lowestEfficiency".into(), low.into());
    v.insert("highestWastedBytes".into(), bytes_max.into());
    v.insert("highestUserWastedPercent".into(), user_pct.into());
    CiEvalOptions { values: v }
}

#[test]
fn ci_pass_fail_and_report_shape() {
    let a = dive_rs::analyze::AnalysisResult {
        efficiency: 0.95,
        size_bytes: 1000,
        user_size_bytes: 500,
        wasted_bytes: 50,
        wasted_user_percent: 0.1,
        inefficiencies: vec![dive_rs::analyze::IneffFile {
            path: "/x".into(),
            count: 2,
            cumulative_size: 50,
        }],
    };
    let mut ev = CiEvaluator::new(opts("0.9", "disabled", "0.1"));
    assert!(ev.evaluate(&a));
    let report = ev.report();
    assert!(report.contains("    2          50 B  /x\n"));
    assert!(report.contains("  PASS: highestUserWastedPercent\n"));
    assert!(report.contains("  \x1b[34mSKIP\x1b[0m: highestWastedBytes: rule disabled\n"));
    assert!(report.contains("Result:PASS [Total:3] [Passed:2] [Failed:0] [Warn:0] [Skipped:1]"));

    let mut ev = CiEvaluator::new(opts("0.99", "10b", "0.05"));
    assert!(!ev.evaluate(&a));
    let report = ev.report();
    assert!(report.contains("image efficiency is too low (efficiency=0.95 < threshold=0.99)"));
    assert!(report.contains("too many bytes wasted (wasted-bytes=50 > threshold=10)"));
    assert!(report.contains("Result:FAIL [Total:3] [Passed:0] [Failed:3] [Warn:0] [Skipped:0]"));

    let mut ev = CiEvaluator::new(opts("2", "disabled", "0.1"));
    assert!(!ev.evaluate(&a));
    let report = ev.report();
    assert!(
        report.contains("lowestEfficiency config value is outside allowed range (0-1), given '2'")
    );
    assert!(report.contains("CI Misconfigured"));
}

#[test]
fn config_yaml_overrides_defaults() {
    let mut cfg = DiveConfig::default();
    cfg.apply_yaml(
        "keybinding:\n  quit: q,ctrl+c\n  toggle-view: tab\nfiletree:\n  pane-width: 0.7\n  show-attributes: false\nlog:\n  level: debug\nsource: docker-archive\n",
    )
    .unwrap();
    assert_eq!(
        cfg.keybinding.get("quit").map(String::as_str),
        Some("q,ctrl+c")
    );
    assert!((cfg.pane_width - 0.7).abs() < 1e-12);
    assert!(!cfg.show_attributes);
    assert_eq!(cfg.log_level, "debug");
    assert_eq!(cfg.source.as_deref(), Some("docker-archive"));
    // flat dotted keys also work
    let mut cfg = DiveConfig::default();
    cfg.apply_yaml("keybinding.quit: x\n").unwrap();
    assert_eq!(cfg.keybinding.get("quit").map(String::as_str), Some("x"));
    assert!(cfg.apply_yaml("keybinding: [").is_err());
}
