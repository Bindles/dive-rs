//! File tree model and diff marking, ported from `dive/filetree`.

use serde::{Serialize, Serializer};
use std::collections::BTreeMap;

pub const WHITEOUT_PREFIX: &str = ".wh.";
pub const DOUBLE_WHITEOUT_PREFIX: &str = ".wh..wh..";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffType {
    Unmodified = 0,
    Modified = 1,
    Added = 2,
    Removed = 3,
}

impl DiffType {
    pub fn merge(self, other: DiffType) -> DiffType {
        if self == other {
            self
        } else {
            DiffType::Modified
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            DiffType::Unmodified => "Unmodified",
            DiffType::Modified => "Modified",
            DiffType::Added => "Added",
            DiffType::Removed => "Removed",
        }
    }
}

/// Tar metadata for one file node. Field order and JSON names match Go's `FileInfo`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileInfo {
    pub path: String,
    pub type_flag: u8,
    pub linkname: String,
    pub hash: u64,
    pub size: i64,
    pub mode: u32,
    pub uid: i32,
    pub gid: i32,
    pub is_dir: bool,
}

impl Serialize for FileInfo {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("FileInfo", 8)?;
        st.serialize_field("path", &self.path)?;
        st.serialize_field("typeFlag", &self.type_flag)?;
        st.serialize_field("linkName", &self.linkname)?;
        st.serialize_field("size", &self.size)?;
        st.serialize_field("fileMode", &self.mode)?;
        st.serialize_field("uid", &self.uid)?;
        st.serialize_field("gid", &self.gid)?;
        st.serialize_field("isDir", &self.is_dir)?;
        st.end()
    }
}

impl FileInfo {
    /// `FileInfo.Compare`: same type, content hash, mode, uid and gid means unmodified.
    pub fn compare(&self, other: &FileInfo) -> DiffType {
        if self.type_flag == other.type_flag
            && self.hash == other.hash
            && self.mode == other.mode
            && self.uid == other.uid
            && self.gid == other.gid
        {
            DiffType::Unmodified
        } else {
            DiffType::Modified
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortOrder {
    ByName,
    BySizeDesc,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub parent: Option<usize>,
    pub children: BTreeMap<String, usize>,
    pub info: FileInfo,
    pub diff: DiffType,
}

/// Arena-backed tree. Index 0 is the root; node indices stay stable while the tree is mutated.
#[derive(Clone, Debug)]
pub struct FileTree {
    pub nodes: Vec<Node>,
    pub name: String,
    pub file_size: u64,
    pub sort_order: SortOrder,
}

impl Default for FileTree {
    fn default() -> Self {
        Self::new()
    }
}

impl FileTree {
    pub fn new() -> Self {
        let root = Node {
            name: String::new(),
            parent: None,
            children: BTreeMap::new(),
            info: FileInfo::default(),
            diff: DiffType::Unmodified,
        };
        Self {
            nodes: vec![root],
            name: String::new(),
            file_size: 0,
            sort_order: SortOrder::ByName,
        }
    }

    pub fn add_child(&mut self, parent: usize, name: &str, info: FileInfo) -> Option<usize> {
        if name.starts_with(DOUBLE_WHITEOUT_PREFIX) {
            return None;
        }
        let idx = self.nodes.len();
        self.nodes.push(Node {
            name: name.to_string(),
            parent: Some(parent),
            children: BTreeMap::new(),
            info,
            diff: DiffType::Unmodified,
        });
        self.nodes[parent].children.insert(name.to_string(), idx);
        Some(idx)
    }

    /// Adds a slash path. Returns the final node (if any) and the nodes created.
    pub fn add_path(&mut self, path: &str, data: FileInfo) -> (Option<usize>, Vec<usize>) {
        let cleaned = clean_path(path);
        if cleaned == "." {
            return (None, Vec::new());
        }
        let trimmed = cleaned.trim_matches('/');
        let names: Vec<&str> = if trimmed.is_empty() {
            Vec::new()
        } else {
            trimmed.split('/').collect()
        };
        let mut node = 0usize;
        let mut added = Vec::new();
        for (i, name) in names.iter().enumerate() {
            if name.is_empty() {
                continue;
            }
            if let Some(&child) = self.nodes[node].children.get(*name) {
                node = child;
            } else {
                if name.starts_with(DOUBLE_WHITEOUT_PREFIX) {
                    return (None, added);
                }
                match self.add_child(node, name, FileInfo::default()) {
                    Some(child) => {
                        node = child;
                        added.push(child);
                    }
                    None => return (None, added),
                }
            }
            if i == names.len() - 1 {
                self.nodes[node].info = data.clone();
            }
        }
        (Some(node), added)
    }

    pub fn get_node(&self, path: &str) -> Option<usize> {
        let trimmed = path.trim_matches('/');
        if trimmed.is_empty() {
            return Some(0);
        }
        let mut node = 0usize;
        for name in trimmed.split('/') {
            if name.is_empty() {
                continue;
            }
            node = *self.nodes[node].children.get(name)?;
        }
        Some(node)
    }

    /// Slash path from the root. A whiteout prefix is removed from the node's own name.
    pub fn node_path(&self, idx: usize) -> String {
        let mut parts: Vec<&str> = Vec::new();
        let mut cur = Some(idx);
        let mut first = true;
        while let Some(i) = cur {
            let n = &self.nodes[i];
            if n.parent.is_none() {
                break;
            }
            let name = if first {
                n.name.strip_prefix(WHITEOUT_PREFIX).unwrap_or(&n.name)
            } else {
                &n.name
            };
            parts.push(name);
            first = false;
            cur = n.parent;
        }
        parts.reverse();
        format!("/{}", parts.join("/"))
    }

    pub fn is_whiteout(&self, idx: usize) -> bool {
        self.nodes[idx].name.starts_with(WHITEOUT_PREFIX)
    }

    pub fn is_leaf(&self, idx: usize) -> bool {
        self.nodes[idx].children.is_empty()
    }

    fn remove_node(&mut self, idx: usize) {
        let children: Vec<usize> = self.nodes[idx].children.values().copied().collect();
        for c in children {
            self.remove_node(c);
        }
        let parent = self.nodes[idx].parent;
        let name = self.nodes[idx].name.clone();
        if let Some(p) = parent {
            self.nodes[p].children.remove(&name);
        }
        self.nodes[idx].children.clear();
    }

    pub fn remove_path(&mut self, path: &str) -> Result<(), String> {
        let idx = self
            .get_node(path)
            .ok_or_else(|| format!("path does not exist: {path}"))?;
        if idx == 0 {
            return Err("cannot remove the tree root".into());
        }
        self.remove_node(idx);
        Ok(())
    }

    /// Child node ids in the tree's current sort order.
    pub fn child_ids(&self, idx: usize) -> Vec<usize> {
        self.sorted_children(idx)
    }

    fn sorted_children(&self, idx: usize) -> Vec<usize> {
        let kids: Vec<usize> = self.nodes[idx].children.values().copied().collect();
        if self.sort_order != SortOrder::BySizeDesc {
            return kids;
        }
        let mut with_size: Vec<(usize, i64)> =
            kids.into_iter().map(|c| (c, self.get_size(c))).collect();
        with_size.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| self.nodes[a.0].name.cmp(&self.nodes[b.0].name))
        });
        with_size.into_iter().map(|(c, _)| c).collect()
    }

    fn walk(&self, idx: usize, out: &mut Vec<usize>, child_first: bool) {
        if child_first {
            for k in self.sorted_children(idx) {
                self.walk(k, out, true);
            }
            if idx != 0 {
                out.push(idx);
            }
        } else {
            if idx != 0 {
                out.push(idx);
            }
            for k in self.sorted_children(idx) {
                self.walk(k, out, false);
            }
        }
    }

    /// Depth-first, children before parent, root excluded (Go `VisitDepthChildFirst`).
    pub fn order_child_first(&self) -> Vec<usize> {
        let mut out = Vec::with_capacity(self.nodes.len());
        self.walk(0, &mut out, true);
        out
    }

    /// Depth-first, parent before children, root excluded (Go `VisitDepthParentFirst`).
    pub fn order_parent_first(&self) -> Vec<usize> {
        let mut out = Vec::with_capacity(self.nodes.len());
        self.walk(0, &mut out, false);
        out
    }

    /// Memoized-style size used by the TUI (`FileNode.GetSize`).
    pub fn get_size(&self, idx: usize) -> i64 {
        if self.nodes[idx].children.is_empty() {
            return self.nodes[idx].info.size;
        }
        let self_removed = self.nodes[idx].diff == DiffType::Removed;
        let mut total = 0i64;
        fn rec(t: &FileTree, i: usize, self_removed: bool, total: &mut i64) {
            for k in t.sorted_children(i) {
                rec(t, k, self_removed, total);
            }
            let d = t.nodes[i].diff;
            if i != 0 && (d != DiffType::Removed || self_removed) {
                *total += t.nodes[i].info.size;
            }
        }
        rec(self, idx, self_removed, &mut total);
        total
    }

    pub fn assign_diff(&mut self, idx: usize, diff: DiffType) {
        self.nodes[idx].diff = diff;
        if diff == DiffType::Removed {
            let children: Vec<usize> = self.nodes[idx].children.values().copied().collect();
            for c in children {
                self.assign_diff(c, diff);
            }
        }
    }

    fn derive_diff(&mut self, idx: usize, tentative: DiffType) {
        if self.nodes[idx].children.is_empty() {
            self.assign_diff(idx, tentative);
            return;
        }
        let mut merged = tentative;
        let children: Vec<usize> = self.nodes[idx].children.values().copied().collect();
        for c in children {
            merged = merged.merge(self.nodes[c].diff);
        }
        self.assign_diff(idx, merged);
    }

    /// `Stack`: overlay `upper` on `self`. Whiteouts delete, other nodes replace payloads.
    pub fn stack(&mut self, upper: &FileTree) -> Vec<String> {
        let mut failed = Vec::new();
        for u in upper.order_child_first() {
            let p = upper.node_path(u);
            if upper.is_whiteout(u) {
                if let Err(e) = self.remove_path(&p) {
                    failed.push(format!("unable to remove path {p}: {e}"));
                }
            } else {
                let _ = self.add_path(&p, upper.nodes[u].info.clone());
            }
        }
        failed
    }

    /// `CompareAndMark`: annotate `self` (the lower tree) against `upper`.
    pub fn compare_and_mark(&mut self, upper: &FileTree) -> Vec<String> {
        struct Mark {
            lower: usize,
            tentative: DiffType,
            final_diff: Option<DiffType>,
            upper_info: FileInfo,
        }
        let mut failed = Vec::new();
        let mut marks: Vec<Mark> = Vec::new();
        for u in upper.order_child_first() {
            let upath = upper.node_path(u);
            if upper.is_whiteout(u) {
                match self.get_node(&upath) {
                    Some(ln) => self.assign_diff(ln, DiffType::Removed),
                    None => failed.push(format!("unable to remove path: {upath}")),
                }
                continue;
            }
            match self.get_node(&upath) {
                None => {
                    let (_node, new_nodes) = self.add_path(&upath, upper.nodes[u].info.clone());
                    for &nn in new_nodes.iter().rev() {
                        marks.push(Mark {
                            lower: nn,
                            tentative: DiffType::Unmodified,
                            final_diff: Some(DiffType::Added),
                            upper_info: upper.nodes[u].info.clone(),
                        });
                    }
                }
                Some(lower) => {
                    let diff = self.nodes[lower].info.compare(&upper.nodes[u].info);
                    marks.push(Mark {
                        lower,
                        tentative: diff,
                        final_diff: None,
                        upper_info: upper.nodes[u].info.clone(),
                    });
                }
            }
        }
        for m in marks {
            match m.final_diff {
                Some(f) => self.assign_diff(m.lower, f),
                None => {
                    if self.nodes[m.lower].diff == DiffType::Unmodified {
                        self.derive_diff(m.lower, m.tentative);
                    }
                }
            }
            if let Some(n) = self.nodes.get_mut(m.lower) {
                n.info = m.upper_info;
            }
        }
        failed
    }
}

/// Go `path.Clean` for slash paths.
pub fn clean_path(path: &str) -> String {
    if path.is_empty() {
        return ".".into();
    }
    let rooted = path.starts_with('/');
    let mut out: Vec<&str> = Vec::new();
    for comp in path.split('/') {
        match comp {
            "" | "." => {}
            ".." => match out.last() {
                Some(last) if *last != ".." => {
                    out.pop();
                }
                Some(_) => {
                    if !rooted {
                        out.push("..");
                    }
                }
                None => {
                    if !rooted {
                        out.push("..");
                    }
                }
            },
            c => out.push(c),
        }
    }
    let joined = out.join("/");
    if rooted {
        format!("/{joined}")
    } else if joined.is_empty() {
        ".".into()
    } else {
        joined
    }
}

/// Stack trees `start..=stop` on a copy of `trees[0]` (Go `StackTreeRange`).
pub fn stack_tree_range(trees: &[FileTree], start: usize, stop: isize) -> Result<FileTree, String> {
    if trees.is_empty() {
        return Err("no trees to stack".into());
    }
    let mut tree = trees[0].clone();
    let mut idx = start as isize;
    while idx <= stop {
        if idx >= 0 && (idx as usize) < trees.len() {
            let _ = tree.stack(&trees[idx as usize]);
        }
        idx += 1;
    }
    Ok(tree)
}
