//! Docker archive / OCI archive reader (`dive/image/docker/image_archive.go`).

use crate::humanize::xxh64;
use crate::tree::{clean_path, FileInfo, FileTree};
use flate2::read::GzDecoder;
use std::collections::BTreeMap;
use std::io::Read;

#[derive(Clone, Debug, Default)]
pub struct HistoryEntry {
    pub created_by: String,
    pub empty_layer: bool,
    pub id: String,
}

#[derive(Clone, Debug, Default)]
pub struct ImageConfig {
    pub history: Vec<HistoryEntry>,
    pub diff_ids: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Manifest {
    pub config: String,
    pub repo_tags: Vec<String>,
    pub layers: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Layer {
    pub index: usize,
    pub id: String,
    pub digest: String,
    pub size: u64,
    pub command: String,
    pub tree: FileTree,
}

#[derive(Clone, Debug)]
pub struct Image {
    pub trees: Vec<FileTree>,
    pub layers: Vec<Layer>,
}

#[derive(Debug)]
pub struct ImageArchive {
    pub manifest: Manifest,
    pub config: ImageConfig,
    pub layer_trees: BTreeMap<String, FileTree>,
}

fn read_gzip(mut reader: impl Read) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    GzDecoder::new(&mut reader)
        .read_to_end(&mut out)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

fn read_zstd(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut dec = ruzstd::decoding::StreamingDecoder::new(data).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    dec.read_to_end(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Go `tar.Header.FileInfo().Mode()`: permission bits plus Go's high type bits.
pub fn go_file_mode(raw_mode: u32, typeflag: u8) -> u32 {
    let mut mode = raw_mode & 0o777;
    if raw_mode & 0o4000 != 0 {
        mode |= 1 << 23; // fs.ModeSetuid
    }
    if raw_mode & 0o2000 != 0 {
        mode |= 1 << 22; // fs.ModeSetgid
    }
    if raw_mode & 0o1000 != 0 {
        mode |= 1 << 20; // fs.ModeSticky
    }
    match typeflag {
        b'2' => mode |= 1 << 27,               // ModeSymlink
        b'3' => mode |= (1 << 25) | (1 << 21), // ModeDevice | ModeCharDevice
        b'4' => mode |= 1 << 25,               // ModeDevice
        b'5' => mode |= 1 << 31,               // ModeDir
        b'6' => mode |= 1 << 24,               // ModeNamedPipe
        _ => {}
    }
    mode
}

/// Parse one layer tar stream into a tree (`processLayerTar` + `getFileList`).
pub fn parse_layer_tar<R: Read>(name: &str, reader: R) -> Result<FileTree, String> {
    let mut tree = FileTree::new();
    tree.name = name.to_string();
    let mut archive = tar::Archive::new(reader);
    let entries = archive.entries().map_err(|e| e.to_string())?;
    for entry in entries {
        let mut entry = entry.map_err(|e| e.to_string())?;
        let header = entry.header().clone();
        let raw_bytes = header.as_bytes();
        let raw_tf = raw_bytes[156];
        let raw_name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let cleaned = clean_path(&raw_name);
        if cleaned == "." {
            continue;
        }
        if raw_tf == b'g' {
            return Err(format!(
                "unexptected tar file: (XGlobalHeader): type={raw_tf} name={cleaned}"
            ));
        }
        if raw_tf == b'x' {
            return Err(format!(
                "unexptected tar file (XHeader): type={raw_tf} name={cleaned}"
            ));
        }
        let tf: u8 = if raw_tf == 0 { b'0' } else { raw_tf };
        let size = header.size().unwrap_or(0) as i64;
        let raw_mode = header.mode().unwrap_or(0);
        let uid = header.uid().unwrap_or(0) as i32;
        let gid = header.gid().unwrap_or(0) as i32;
        let linkname = header
            .link_name_bytes()
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        let is_dir = tf == b'5';
        let hash = if is_dir {
            0
        } else {
            let mut data = Vec::new();
            entry.read_to_end(&mut data).map_err(|e| e.to_string())?;
            xxh64(&data)
        };
        let info = FileInfo {
            path: cleaned.clone(),
            type_flag: tf,
            linkname,
            hash,
            size,
            mode: go_file_mode(raw_mode, tf),
            uid,
            gid,
            is_dir,
        };
        tree.file_size = tree.file_size.wrapping_add(size.max(0) as u64);
        tree.add_path(&cleaned, info);
    }
    Ok(tree)
}

fn try_parse_layer(name: &str, bytes: &[u8]) -> Option<FileTree> {
    // gzip
    if bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b {
        if let Ok(raw) = read_gzip(bytes) {
            if let Ok(tree) = parse_layer_tar(name, &raw[..]) {
                if !tree.nodes.is_empty() {
                    return Some(tree);
                }
            }
        }
    }
    // zstd (magic 0x28 B5 2F FD, little endian)
    if bytes.len() >= 4
        && bytes[0] == 0x28
        && bytes[1] == 0xb5
        && bytes[2] == 0x2f
        && bytes[3] == 0xfd
    {
        if let Ok(raw) = read_zstd(bytes) {
            if let Ok(tree) = parse_layer_tar(name, &raw[..]) {
                return Some(tree);
            }
        }
    }
    // plain tar
    if let Ok(tree) = parse_layer_tar(name, bytes) {
        if !tree.nodes.is_empty() {
            return Some(tree);
        }
    }
    None
}

fn looks_like_json(bytes: &[u8]) -> bool {
    for &b in bytes {
        if b.is_ascii_whitespace() {
            continue;
        }
        return b == b'{' || b == b'[';
    }
    false
}

fn parse_manifest_entry(bytes: &[u8]) -> Result<Manifest, String> {
    let v: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let first = v
        .as_array()
        .and_then(|a| a.first())
        .ok_or_else(|| "unexpected end of JSON input".to_string())?;
    Ok(Manifest {
        config: first
            .get("Config")
            .and_then(|c| c.as_str())
            .unwrap_or("")
            .to_string(),
        repo_tags: first
            .get("RepoTags")
            .and_then(|t| t.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default(),
        layers: first
            .get("Layers")
            .and_then(|t| t.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default(),
    })
}

fn is_config(content: &[u8]) -> bool {
    match serde_json::from_slice::<serde_json::Value>(content) {
        Ok(v) => {
            v.get("rootfs")
                .and_then(|r| r.get("type"))
                .and_then(|t| t.as_str())
                == Some("layers")
        }
        Err(_) => false,
    }
}

fn parse_config(content: &[u8]) -> Result<ImageConfig, String> {
    let v: serde_json::Value = serde_json::from_slice(content).map_err(|e| e.to_string())?;
    let diff_ids: Vec<String> = v
        .get("rootfs")
        .and_then(|r| r.get("diff_ids"))
        .and_then(|d| d.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let mut history: Vec<HistoryEntry> = v
        .get("history")
        .and_then(|h| h.as_array())
        .map(|a| {
            a.iter()
                .map(|h| HistoryEntry {
                    created_by: h
                        .get("created_by")
                        .and_then(|c| c.as_str())
                        .unwrap_or("")
                        .to_string(),
                    empty_layer: h
                        .get("empty_layer")
                        .and_then(|e| e.as_bool())
                        .unwrap_or(false),
                    id: String::new(),
                })
                .collect()
        })
        .unwrap_or_default();
    let mut layer_idx = 0usize;
    for h in history.iter_mut() {
        if h.empty_layer {
            h.id = "<missing>".into();
        } else {
            h.id = diff_ids.get(layer_idx).cloned().unwrap_or_default();
            layer_idx += 1;
        }
    }
    Ok(ImageConfig { history, diff_ids })
}

/// Prefix for archive read errors that upstream prints to stdout with exit 1.
pub const FATAL_PREFIX: &str = "\u{0}dive-fatal:";

fn fatal_tar_error(e: &std::io::Error) -> String {
    let msg = e.to_string();
    let lower = msg.to_lowercase();
    let go_msg =
        if lower.contains("unexpected eof") || lower.contains("failed to fill whole buffer") {
            "unexpected EOF".to_string()
        } else if lower.contains("checksum")
            || lower.contains("header")
            || lower.contains("block")
            || lower.contains("truncated")
            || lower.contains("numeric field")
            || lower.contains("cksum")
        {
            "archive/tar: invalid tar header".to_string()
        } else {
            format!("archive/tar: {}", msg.replace('\n', " "))
        };
    format!("{FATAL_PREFIX}{go_msg}")
}

/// Read a `docker save` archive or an OCI image archive (tarball).
pub fn parse_archive<R: Read>(reader: R) -> Result<ImageArchive, String> {
    let mut archive = tar::Archive::new(reader);
    let entries = archive.entries().map_err(|e| fatal_tar_error(&e))?;
    let mut json_files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut layer_trees: BTreeMap<String, FileTree> = BTreeMap::new();

    for entry in entries {
        let mut entry = entry.map_err(|e| fatal_tar_error(&e))?;
        let etype = entry.header().entry_type();
        let is_file_or_symlink = etype.is_file() || etype == tar::EntryType::Symlink;
        if !is_file_or_symlink {
            continue;
        }
        let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        if name.ends_with(".tar") {
            if etype.is_file() {
                let tree = parse_layer_tar(&name, &mut entry)?;
                layer_trees.insert(tree.name.clone(), tree);
            }
        } else if name.ends_with(".tar.gz") || name.ends_with("tgz") {
            let mut raw = Vec::new();
            entry.read_to_end(&mut raw).map_err(|e| e.to_string())?;
            let tar_bytes = read_gzip(&raw[..])?;
            let tree = parse_layer_tar(&name, &tar_bytes[..])?;
            layer_trees.insert(tree.name.clone(), tree);
        } else if name.ends_with(".json") || name.starts_with("sha256:") {
            let mut data = Vec::new();
            entry.read_to_end(&mut data).map_err(|e| e.to_string())?;
            json_files.insert(name, data);
        } else if name.starts_with("blobs/") {
            let mut data = Vec::new();
            entry.read_to_end(&mut data).map_err(|e| e.to_string())?;
            if let Some(tree) = try_parse_layer(&name, &data) {
                layer_trees.insert(tree.name.clone(), tree);
            } else if looks_like_json(&data) {
                json_files.insert(name, data);
            }
        }
    }

    let manifest = if let Some(content) = json_files.get("manifest.json") {
        parse_manifest_entry(content)?
    } else {
        // OCI archives have no manifest.json; find the config that has rootfs.type == "layers".
        let config_path = json_files
            .iter()
            .find(|(_, content)| is_config(content))
            .map(|(k, _)| k.clone())
            .ok_or_else(|| "could not find image manifest".to_string())?;
        // Upstream iterates a Go map here (random order); we sort the blob names for determinism.
        let layer_paths: Vec<String> = layer_trees.keys().cloned().collect();
        Manifest {
            config: config_path,
            repo_tags: Vec::new(),
            layers: layer_paths,
        }
    };

    let config_content = json_files
        .get(&manifest.config)
        .ok_or_else(|| "could not find image config".to_string())?;
    let config = parse_config(config_content)?;

    Ok(ImageArchive {
        manifest,
        config,
        layer_trees,
    })
}

impl ImageArchive {
    /// Build layers and trees in manifest order (`ImageArchive.ToImage`).
    pub fn to_image(&self) -> Result<Image, String> {
        let mut trees: Vec<FileTree> = Vec::new();
        for tree_name in &self.manifest.layers {
            match self.layer_trees.get(tree_name) {
                Some(t) => trees.push(t.clone()),
                None => return Err(format!("could not find '{tree_name}' in parsed layers")),
            }
        }
        let mut layers: Vec<Layer> = Vec::new();
        let mut hist_idx = 0usize;
        for (idx, tree) in trees.iter().enumerate() {
            let mut history = HistoryEntry {
                created_by: "(missing)".into(),
                ..Default::default()
            };
            let mut next = hist_idx;
            while next < self.config.history.len() {
                if !self.config.history[next].empty_layer {
                    hist_idx = next;
                    break;
                }
                next += 1;
            }
            if hist_idx < self.config.history.len() && !self.config.history[hist_idx].empty_layer {
                history = self.config.history[hist_idx].clone();
                hist_idx += 1;
            }
            let command = history
                .created_by
                .strip_prefix("/bin/sh -c ")
                .unwrap_or(&history.created_by)
                .to_string();
            let id = tree.name.split('/').next().unwrap_or("").to_string();
            layers.push(Layer {
                index: idx,
                id,
                digest: history.id,
                size: tree.file_size,
                command,
                tree: tree.clone(),
            });
        }
        Ok(Image { trees, layers })
    }
}
