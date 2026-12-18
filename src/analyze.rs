//! Layer diff statistics (`dive/filetree/efficiency.go` and `dive/image/image.go`).

use crate::tree::{stack_tree_range, FileTree};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct IneffFile {
    pub path: String,
    pub count: usize,
    pub cumulative_size: i64,
}

#[derive(Clone, Debug)]
pub struct AnalysisResult {
    pub efficiency: f64,
    pub size_bytes: u64,
    pub user_size_bytes: u64,
    pub wasted_bytes: u64,
    pub wasted_user_percent: f64,
    /// Sorted ascending by cumulative size, discovery order kept for ties.
    pub inefficiencies: Vec<IneffFile>,
}

struct EffData {
    cumulative: i64,
    min_size: i64,
    count: usize,
    order: usize,
}

/// Port of `filetree.Efficiency`: returns the score and the duplicated-file list.
pub fn efficiency(trees: &[FileTree]) -> (f64, Vec<IneffFile>) {
    let mut map: HashMap<String, EffData> = HashMap::new();
    let mut inefficient: Vec<String> = Vec::new();
    let mut next_order = 0usize;

    for (tree_idx, tree) in trees.iter().enumerate() {
        for node in tree.order_child_first() {
            if !tree.is_leaf(node) {
                continue;
            }
            let path = tree.node_path(node);
            if !map.contains_key(&path) {
                map.insert(
                    path.clone(),
                    EffData {
                        cumulative: 0,
                        min_size: -1,
                        count: 0,
                        order: next_order,
                    },
                );
                next_order += 1;
            }
            let size_bytes: i64;
            if tree.is_whiteout(node) {
                // Stack all trees before this one and look up the removed path.
                let stacked = match stack_tree_range(trees, 0, tree_idx as isize - 1) {
                    Ok(t) => t,
                    Err(_) => break,
                };
                match stacked.get_node(&path) {
                    None => break,
                    Some(prev) => {
                        if stacked.nodes[prev].info.is_dir {
                            let mut sum = stacked.nodes[prev].info.size;
                            for s in stacked.order_child_first() {
                                if is_descendant(&stacked, s, prev) {
                                    sum += stacked.nodes[s].info.size;
                                }
                            }
                            size_bytes = sum;
                        } else {
                            size_bytes = 0;
                        }
                    }
                }
            } else {
                size_bytes = tree.nodes[node].info.size;
            }
            if let Some(data) = map.get_mut(&path) {
                data.cumulative += size_bytes;
                if data.min_size < 0 || size_bytes < data.min_size {
                    data.min_size = size_bytes;
                }
                data.count += 1;
                if data.count == 2 {
                    inefficient.push(path.clone());
                }
            }
        }
    }

    let mut min_total = 0i64;
    let mut discovered_total = 0i64;
    for d in map.values() {
        min_total += d.min_size;
        discovered_total += d.cumulative;
    }
    let score = if discovered_total == 0 {
        1.0
    } else {
        min_total as f64 / discovered_total as f64
    };

    let mut ineff: Vec<(usize, IneffFile)> = inefficient
        .iter()
        .filter_map(|p| {
            map.get(p).map(|d| {
                (
                    d.order,
                    IneffFile {
                        path: p.clone(),
                        count: d.count,
                        cumulative_size: d.cumulative,
                    },
                )
            })
        })
        .collect();
    // Go sorts ascending by cumulative size with an unstable sort; keep discovery order for ties.
    ineff.sort_by_key(|(order, f)| (f.cumulative_size, *order));
    (score, ineff.into_iter().map(|(_, f)| f).collect())
}

fn is_descendant(tree: &FileTree, idx: usize, ancestor: usize) -> bool {
    let mut cur = tree.nodes[idx].parent;
    while let Some(c) = cur {
        if c == ancestor {
            return true;
        }
        cur = tree.nodes[c].parent;
    }
    false
}

pub fn analyze(trees: &[FileTree], layer_sizes: &[u64]) -> AnalysisResult {
    let (eff, ineff) = efficiency(trees);
    let mut size_bytes = 0u64;
    let mut user_size_bytes = 0u64;
    for (i, s) in layer_sizes.iter().enumerate() {
        size_bytes += *s;
        if i != 0 {
            user_size_bytes += *s;
        }
    }
    let wasted_bytes: u64 = ineff.iter().map(|f| f.cumulative_size.max(0) as u64).sum();
    let wasted_user_percent = wasted_bytes as f64 / user_size_bytes as f64;
    AnalysisResult {
        efficiency: eff,
        size_bytes,
        user_size_bytes,
        wasted_bytes,
        wasted_user_percent,
        inefficiencies: ineff,
    }
}
