//! Config file search and YAML loading (`cmd/root.go` defaults and `viper` keys).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct DiveConfig {
    pub keybinding: HashMap<String, String>,
    pub show_aggregated_changes: bool,
    pub collapse_dir: bool,
    pub pane_width: f64,
    pub show_attributes: bool,
    pub diff_hide: String,
    pub log_level: String,
    pub log_path: String,
    pub log_enabled: bool,
    pub container_engine: String,
    pub ignore_errors: bool,
    pub source: Option<String>,
}

pub const DEFAULT_KEYBINDINGS: &[(&str, &str)] = &[
    ("quit", "ctrl+c,q"),
    ("toggle-view", "tab"),
    ("filter-files", "ctrl+f, ctrl+slash"),
    ("close-filter-files", "esc"),
    ("compare-all", "ctrl+a"),
    ("compare-layer", "ctrl+l"),
    ("toggle-collapse-dir", "space"),
    ("toggle-collapse-all-dir", "ctrl+space"),
    ("toggle-sort-order", "ctrl+o"),
    ("toggle-filetree-attributes", "ctrl+b"),
    ("toggle-added-files", "ctrl+a"),
    ("toggle-removed-files", "ctrl+r"),
    ("toggle-modified-files", "ctrl+m"),
    ("toggle-unmodified-files", "ctrl+u"),
    ("toggle-wrap-tree", "ctrl+p"),
    ("extract-file", "ctrl+e"),
    ("page-up", "pgup,u"),
    ("page-down", "pgdn,d"),
    ("up", "up,k"),
    ("down", "down,j"),
    ("left", "left,h"),
    ("right", "right,l"),
];

impl Default for DiveConfig {
    fn default() -> Self {
        let mut keybinding = HashMap::new();
        for (k, v) in DEFAULT_KEYBINDINGS {
            keybinding.insert((*k).to_string(), (*v).to_string());
        }
        Self {
            keybinding,
            show_aggregated_changes: false,
            collapse_dir: false,
            pane_width: 0.5,
            show_attributes: true,
            diff_hide: String::new(),
            log_level: "info".into(),
            log_path: "./dive.log".into(),
            log_enabled: false,
            container_engine: "docker".into(),
            ignore_errors: false,
            source: None,
        }
    }
}

fn get_ci<'a>(v: &'a serde_yaml::Value, path: &[&str]) -> Option<&'a serde_yaml::Value> {
    let mut cur = v;
    for key in path {
        let map = cur.as_mapping()?;
        let mut found = None;
        for (k, val) in map {
            if let Some(ks) = k.as_str() {
                if ks.eq_ignore_ascii_case(key) {
                    found = Some(val);
                    break;
                }
            }
        }
        cur = found?;
    }
    Some(cur)
}

fn scalar_string(v: &serde_yaml::Value) -> Option<String> {
    match v {
        serde_yaml::Value::String(s) => Some(s.clone()),
        serde_yaml::Value::Number(n) => Some(n.to_string()),
        serde_yaml::Value::Bool(b) => Some(b.to_string()),
        serde_yaml::Value::Null => Some(String::new()),
        _ => None,
    }
}

fn get_str(v: &serde_yaml::Value, path: &[&str]) -> Option<String> {
    scalar_string(get_ci(v, path)?)
}

fn get_bool(v: &serde_yaml::Value, path: &[&str]) -> Option<bool> {
    match get_ci(v, path)? {
        serde_yaml::Value::Bool(b) => Some(*b),
        other => scalar_string(other).and_then(|s| crate::run::parse_bool(&s).ok()),
    }
}

impl DiveConfig {
    /// Apply YAML values over the defaults. Unknown keys are ignored (like viper).
    pub fn apply_yaml(&mut self, text: &str) -> Result<(), String> {
        let value: serde_yaml::Value = serde_yaml::from_str(text).map_err(|e| e.to_string())?;
        if value.is_null() {
            return Ok(());
        }
        if !value.is_mapping() {
            return Err("config must be a YAML mapping".into());
        }
        if let Some(level) = get_str(&value, &["log", "level"]) {
            self.log_level = level;
        }
        if let Some(p) = get_str(&value, &["log", "path"]) {
            self.log_path = p;
        }
        if let Some(b) = get_bool(&value, &["log", "enabled"]) {
            self.log_enabled = b;
        }
        if let Some(s) = get_str(&value, &["diff", "hide"]) {
            self.diff_hide = s;
        }
        if let Some(b) = get_bool(&value, &["layer", "show-aggregated-changes"]) {
            self.show_aggregated_changes = b;
        }
        if let Some(b) = get_bool(&value, &["filetree", "collapse-dir"]) {
            self.collapse_dir = b;
        }
        if let Some(w) =
            get_str(&value, &["filetree", "pane-width"]).and_then(|s| s.parse::<f64>().ok())
        {
            self.pane_width = w;
        }
        if let Some(b) = get_bool(&value, &["filetree", "show-attributes"]) {
            self.show_attributes = b;
        }
        if let Some(s) = get_str(&value, &["container-engine"]) {
            self.container_engine = s;
        }
        if let Some(b) = get_bool(&value, &["ignore-errors"]) {
            self.ignore_errors = b;
        }
        if let Some(s) = get_str(&value, &["source"]) {
            self.source = Some(s);
        }
        // keybinding.<name> either nested or as a flat dotted key.
        if let Some(map) = value.as_mapping() {
            for (k, val) in map {
                let Some(ks) = k.as_str() else { continue };
                if ks.eq_ignore_ascii_case("keybinding") {
                    if let Some(sub) = val.as_mapping() {
                        for (sk, sv) in sub {
                            if let (Some(name), Some(sv)) = (sk.as_str(), scalar_string(sv)) {
                                self.keybinding.insert(name.to_lowercase(), sv);
                            }
                        }
                    }
                } else if let Some(rest) = ks.strip_prefix("keybinding.") {
                    if let Some(sv) = scalar_string(val) {
                        self.keybinding.insert(rest.to_lowercase(), sv);
                    }
                }
            }
        }
        Ok(())
    }
}

fn find_in_dive_dir(base: &Path) -> Option<PathBuf> {
    let dir = base.join("dive");
    let rd = fs::read_dir(&dir).ok()?;
    let mut paths: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for p in paths {
        if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
            if ext == "yaml" || ext == "yml" {
                return Some(p);
            }
        }
    }
    None
}

/// Search order: `$XDG_CONFIG_HOME/dive/*.yaml`, `$XDG_CONFIG_DIRS/dive/*.yaml` (colon separated),
/// `$HOME/.config/dive/*.yaml`, then `$HOME/.dive.yaml`.
pub fn default_config_path(home: &Path, xdg_home: Option<&str>, xdg_dirs: Option<&str>) -> PathBuf {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(x) = xdg_home {
        if !x.is_empty() {
            dirs.push(PathBuf::from(x));
        }
    }
    if let Some(x) = xdg_dirs {
        for part in x.split(':') {
            if !part.is_empty() {
                dirs.push(PathBuf::from(part));
            }
        }
    }
    dirs.push(home.join(".config"));
    for d in dirs {
        if let Some(found) = find_in_dive_dir(&d) {
            return found;
        }
    }
    home.join(".dive.yaml")
}
