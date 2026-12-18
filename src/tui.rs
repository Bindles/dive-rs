//! Terminal UI (ratatui + crossterm): layers pane, file tree pane, details pane, filter and keybindings.

use crate::analyze::AnalysisResult;
use crate::archive::Image;
use crate::config::DiveConfig;
use crate::humanize::bytes;
use crate::tree::{DiffType, FileTree};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, ListState, Paragraph};
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Layers,
    Tree,
}

#[derive(Clone, Copy)]
struct ShowFlags {
    added: bool,
    removed: bool,
    modified: bool,
    unmodified: bool,
}

impl ShowFlags {
    fn allows(self, d: DiffType) -> bool {
        match d {
            DiffType::Added => self.added,
            DiffType::Removed => self.removed,
            DiffType::Modified => self.modified,
            DiffType::Unmodified => self.unmodified,
        }
    }
}

struct TreeRow {
    node: usize,
    depth: usize,
    path: String,
}

struct App<'a> {
    cfg: &'a DiveConfig,
    img: &'a Image,
    analysis: &'a AnalysisResult,
    per_layer: Vec<FileTree>,
    aggregate: FileTree,
    focus: Focus,
    selected_layer: usize,
    selected_row: usize,
    aggregated: bool,
    collapsed: HashSet<String>,
    show: ShowFlags,
    show_attributes: bool,
    sort_by_size: bool,
    filter: String,
    filter_active: bool,
}

fn build_view_trees(img: &Image) -> (Vec<FileTree>, FileTree) {
    let mut per_layer = Vec::new();
    for i in 0..img.trees.len() {
        let mut lower = if i == 0 {
            FileTree::new()
        } else {
            let mut l = img.trees[0].clone();
            for t in img.trees.iter().take(i).skip(1) {
                let _ = l.stack(t);
            }
            l
        };
        let _ = lower.compare_and_mark(&img.trees[i]);
        per_layer.push(lower);
    }
    let mut aggregate = if img.trees.is_empty() {
        FileTree::new()
    } else {
        img.trees[0].clone()
    };
    for t in img.trees.iter().skip(1) {
        let _ = aggregate.compare_and_mark(t);
    }
    (per_layer, aggregate)
}

impl<'a> App<'a> {
    fn current_tree(&self) -> &FileTree {
        if self.aggregated {
            &self.aggregate
        } else {
            &self.per_layer[self.selected_layer]
        }
    }

    fn rows(&self) -> Vec<TreeRow> {
        let tree = self.current_tree();
        let mut out = Vec::new();
        fn rec(
            app: &App,
            tree: &FileTree,
            idx: usize,
            depth: usize,
            prefix: &str,
            out: &mut Vec<TreeRow>,
        ) {
            let mut kids = tree.child_ids(idx);
            if app.sort_by_size {
                kids.sort_by(|a, b| {
                    tree.get_size(*b)
                        .cmp(&tree.get_size(*a))
                        .then_with(|| tree.nodes[*a].name.cmp(&tree.nodes[*b].name))
                });
            }
            for k in kids {
                let name = &tree.nodes[k].name;
                let path = if prefix.is_empty() {
                    format!("/{name}")
                } else {
                    format!("{prefix}/{name}")
                };
                let allowed = app.show.allows(tree.nodes[k].diff);
                let matches = app.filter.is_empty()
                    || path.to_lowercase().contains(&app.filter.to_lowercase());
                if allowed && matches {
                    out.push(TreeRow {
                        node: k,
                        depth,
                        path: path.clone(),
                    });
                }
                let is_dir = !tree.nodes[k].children.is_empty();
                if is_dir && !app.collapsed.contains(&path) {
                    rec(app, tree, k, depth + 1, &path, out);
                }
            }
        }
        rec(self, tree, 0, 0, "", &mut out);
        out
    }

    fn move_selection(&mut self, delta: isize) {
        match self.focus {
            Focus::Layers => {
                let n = self.per_layer.len() as isize;
                if n == 0 {
                    return;
                }
                let cur = self.selected_layer as isize;
                self.selected_layer = (cur + delta).clamp(0, n - 1) as usize;
                self.selected_row = 0;
            }
            Focus::Tree => {
                let n = self.rows().len() as isize;
                if n == 0 {
                    self.selected_row = 0;
                    return;
                }
                let cur = self.selected_row as isize;
                self.selected_row = (cur + delta).clamp(0, n - 1) as usize;
            }
        }
    }

    fn selected_path(&self) -> Option<String> {
        let rows = self.rows();
        rows.get(self.selected_row).map(|r| r.path.clone())
    }

    fn handle_key(&mut self, key: KeyEvent) -> bool {
        if key.kind != event::KeyEventKind::Press {
            return false;
        }
        // Filter text input mode.
        if self.filter_active {
            match key.code {
                KeyCode::Esc | KeyCode::Enter => {
                    self.filter_active = false;
                    self.selected_row = 0;
                    return false;
                }
                KeyCode::Backspace => {
                    self.filter.pop();
                    self.selected_row = 0;
                    return false;
                }
                KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.filter.push(c);
                    self.selected_row = 0;
                    return false;
                }
                _ => {}
            }
        }
        let Some(chord) = chord_of(&key) else {
            return false;
        };
        let Some(action) = action_for(self.cfg, &chord, self.focus == Focus::Layers) else {
            return false;
        };
        match action.as_str() {
            "quit" => return true,
            "toggle-view" => {
                self.focus = match self.focus {
                    Focus::Layers => Focus::Tree,
                    Focus::Tree => Focus::Layers,
                };
            }
            "filter-files" => {
                self.filter_active = true;
                self.focus = Focus::Tree;
            }
            "close-filter-files" => {
                self.filter.clear();
                self.filter_active = false;
                self.selected_row = 0;
            }
            "up" => self.move_selection(-1),
            "down" => self.move_selection(1),
            "page-up" => self.move_selection(-10),
            "page-down" => self.move_selection(10),
            "compare-all" => {
                self.aggregated = true;
                self.selected_row = 0;
            }
            "compare-layer" => {
                self.aggregated = false;
                self.selected_row = 0;
            }
            "toggle-collapse-dir" => {
                if let Some(p) = self.selected_path() {
                    if self.collapsed.contains(&p) {
                        self.collapsed.remove(&p);
                    } else {
                        self.collapsed.insert(p);
                    }
                }
            }
            "toggle-collapse-all-dir" => {
                if self.collapsed.is_empty() {
                    let rows = self.rows();
                    let dirs: Vec<String> = {
                        let tree = self.current_tree();
                        rows.iter()
                            .filter(|r| !tree.nodes[r.node].children.is_empty())
                            .map(|r| r.path.clone())
                            .collect()
                    };
                    for p in dirs {
                        self.collapsed.insert(p);
                    }
                } else {
                    self.collapsed.clear();
                }
            }
            "left" => {
                if let Some(p) = self.selected_path() {
                    self.collapsed.insert(p);
                }
            }
            "right" => {
                if let Some(p) = self.selected_path() {
                    self.collapsed.remove(&p);
                }
            }
            "toggle-sort-order" => self.sort_by_size = !self.sort_by_size,
            "toggle-filetree-attributes" => self.show_attributes = !self.show_attributes,
            "toggle-added-files" => self.show.added = !self.show.added,
            "toggle-removed-files" => self.show.removed = !self.show.removed,
            "toggle-modified-files" => self.show.modified = !self.show.modified,
            "toggle-unmodified-files" => self.show.unmodified = !self.show.unmodified,
            _ => {}
        }
        false
    }
}

fn key_name(code: &KeyCode) -> Option<String> {
    Some(match code {
        KeyCode::Char(' ') => "space".into(),
        KeyCode::Char('/') => "slash".into(),
        KeyCode::Char(c) => c.to_ascii_lowercase().to_string(),
        KeyCode::Esc => "esc".into(),
        KeyCode::Tab => "tab".into(),
        KeyCode::Enter => "enter".into(),
        KeyCode::Up => "up".into(),
        KeyCode::Down => "down".into(),
        KeyCode::Left => "left".into(),
        KeyCode::Right => "right".into(),
        KeyCode::PageUp => "pgup".into(),
        KeyCode::PageDown => "pgdn".into(),
        KeyCode::Home => "home".into(),
        KeyCode::End => "end".into(),
        KeyCode::Backspace => "backspace".into(),
        _ => return None,
    })
}

pub fn chord_of(key: &KeyEvent) -> Option<String> {
    let name = key_name(&key.code)?;
    let mut mods: Vec<&str> = Vec::new();
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        mods.push("ctrl");
    }
    if key.modifiers.contains(KeyModifiers::ALT) {
        mods.push("alt");
    }
    if key.modifiers.contains(KeyModifiers::SHIFT) && !matches!(key.code, KeyCode::Char(_)) {
        mods.push("shift");
    }
    if mods.is_empty() {
        Some(name)
    } else {
        Some(format!("{}+{}", mods.join("+"), name))
    }
}

pub fn normalize_spec(spec: &str) -> String {
    let parts: Vec<String> = spec.split('+').map(|p| p.trim().to_lowercase()).collect();
    let last_idx = parts.len().saturating_sub(1);
    let mut out: Vec<String> = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() {
            continue;
        }
        let mut p = p.clone();
        if i == last_idx {
            p = match p.as_str() {
                "pageup" => "pgup".into(),
                "pagedown" => "pgdn".into(),
                "return" => "enter".into(),
                "escape" => "esc".into(),
                " " => "space".into(),
                _ => p,
            };
        }
        if p == "control" {
            p = "ctrl".into();
        }
        out.push(p);
    }
    out.join("+")
}

pub fn action_for(cfg: &DiveConfig, chord: &str, focus_layers: bool) -> Option<String> {
    for (action, keys) in &cfg.keybinding {
        for k in keys.split(',') {
            if normalize_spec(k) == chord {
                let layer_only = action == "compare-all" || action == "compare-layer";
                let tree_only = matches!(
                    action.as_str(),
                    "toggle-added-files"
                        | "toggle-removed-files"
                        | "toggle-modified-files"
                        | "toggle-unmodified-files"
                        | "toggle-collapse-dir"
                        | "toggle-collapse-all-dir"
                        | "toggle-sort-order"
                        | "toggle-filetree-attributes"
                        | "toggle-wrap-tree"
                        | "extract-file"
                );
                if layer_only && !focus_layers {
                    continue;
                }
                if tree_only && focus_layers {
                    continue;
                }
                return Some(action.clone());
            }
        }
    }
    None
}

fn mode_string(mode: u32, is_dir: bool) -> String {
    let mut s = String::with_capacity(10);
    s.push(if is_dir { 'd' } else { '-' });
    for shift in [6, 3, 0] {
        let bits = (mode >> shift) & 0o7;
        s.push(if bits & 4 != 0 { 'r' } else { '-' });
        s.push(if bits & 2 != 0 { 'w' } else { '-' });
        s.push(if bits & 1 != 0 { 'x' } else { '-' });
    }
    s
}

fn diff_color(d: DiffType) -> Color {
    match d {
        DiffType::Added => Color::Green,
        DiffType::Removed => Color::Red,
        DiffType::Modified => Color::Yellow,
        DiffType::Unmodified => Color::Reset,
    }
}

fn draw(frame: &mut ratatui::Frame, app: &App) {
    let area = frame.area();
    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(1)])
        .split(area);
    let panes = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(38), Constraint::Percentage(62)])
        .split(outer[0]);
    let right = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(7)])
        .split(panes[1]);

    // Layers pane.
    let mut layer_items: Vec<ListItem> = Vec::new();
    for l in &app.img.layers {
        let size = bytes(l.size);
        let text = if l.index == 0 {
            let short: String = l.id.chars().take(15).collect();
            format!("{:>3} {:>9}  FROM {}", l.index, size, short)
        } else {
            let cmd = l.command.replace('\n', "↵");
            format!("{:>3} {:>9}  {}", l.index, size, cmd)
        };
        layer_items.push(ListItem::new(text));
    }
    let mut layer_state = ListState::default().with_selected(Some(app.selected_layer));
    let layers_title = if app.focus == Focus::Layers {
        " Layers (focused) "
    } else {
        " Layers "
    };
    let layers = List::new(layer_items)
        .block(Block::bordered().title(layers_title))
        .highlight_style(Style::default().add_modifier(Modifier::REVERSED))
        .highlight_symbol("> ");
    frame.render_stateful_widget(layers, panes[0], &mut layer_state);

    // File tree pane.
    let tree = app.current_tree();
    let rows = app.rows();
    let show_selected = !rows.is_empty();
    let mut tree_items: Vec<ListItem> = Vec::new();
    for r in &rows {
        let n = &tree.nodes[r.node];
        let mut name = n.name.clone();
        if n.info.type_flag == b'2' || n.info.type_flag == b'1' {
            name.push_str(" → ");
            name.push_str(&n.info.linkname);
        }
        let mut text = String::new();
        for _ in 0..r.depth {
            text.push_str("  ");
        }
        if !n.children.is_empty() {
            text.push_str(if app.collapsed.contains(&r.path) {
                "▸ "
            } else {
                "▾ "
            });
        }
        if app.show_attributes {
            text.push_str(&format!(
                "{} {:<9} {:>5}:{:<5} {:>10} ",
                mode_string(n.info.mode, n.info.is_dir),
                bytes(n.info.size.max(0) as u64),
                n.info.uid,
                n.info.gid,
                "",
            ));
        }
        text.push_str(&name);
        let style = Style::default().fg(diff_color(n.diff));
        tree_items.push(ListItem::new(Line::from(Span::styled(text, style))));
    }
    let mut tree_state = ListState::default().with_selected(if show_selected {
        Some(app.selected_row)
    } else {
        None
    });
    let mut title = if app.aggregated {
        " File tree (aggregated) ".to_string()
    } else {
        format!(" File tree (layer {}) ", app.selected_layer)
    };
    if app.focus == Focus::Tree {
        title.push_str("[focused] ");
    }
    if !app.filter.is_empty() {
        title.push_str(&format!("filter: {} ", app.filter));
    }
    let tree_list = List::new(tree_items)
        .block(Block::bordered().title(title))
        .highlight_style(Style::default().add_modifier(Modifier::REVERSED))
        .highlight_symbol("> ");
    frame.render_stateful_widget(tree_list, right[0], &mut tree_state);

    // Details pane.
    let mut detail_lines: Vec<Line> = Vec::new();
    if let Some(l) = app.img.layers.get(app.selected_layer) {
        detail_lines.push(Line::from(format!(
            "Layer {}: {} ({})",
            l.index, l.command, l.id
        )));
    }
    detail_lines.push(Line::from(format!(
        "Image: {}  Efficiency: {:.4}%  Wasted: {} ({})  User wasted: {:.4}%",
        bytes(app.analysis.size_bytes),
        app.analysis.efficiency * 100.0,
        bytes(app.analysis.wasted_bytes),
        bytes(app.analysis.wasted_bytes),
        app.analysis.wasted_user_percent * 100.0,
    )));
    if let Some(r) = rows.get(app.selected_row) {
        let n = &tree.nodes[r.node];
        detail_lines.push(Line::from(format!("Path: {}", r.path)));
        detail_lines.push(Line::from(format!(
            "Size: {}  Mode: {}  Uid:Gid: {}:{}{}",
            bytes(n.info.size.max(0) as u64),
            mode_string(n.info.mode, n.info.is_dir),
            n.info.uid,
            n.info.gid,
            if n.info.linkname.is_empty() {
                String::new()
            } else {
                format!("  Link: {}", n.info.linkname)
            }
        )));
        detail_lines.push(Line::from(format!(
            "Type: {}  Status: {}",
            if n.info.is_dir { "dir" } else { "file" },
            n.diff.label()
        )));
    }
    let details = Paragraph::new(detail_lines).block(Block::bordered().title(" Details "));
    frame.render_widget(details, right[1]);

    // Status bar.
    let status = if app.filter_active {
        format!(
            " /{}  (Enter/Esc to close, Backspace to delete)",
            app.filter
        )
    } else {
        " tab focus · ↑↓ move · space collapse · ctrl+f filter · ctrl+a compare-all · ctrl+l compare-layer · ctrl+b attrs · ctrl+o sort · q quit".to_string()
    };
    let bar = Paragraph::new(status);
    frame.render_widget(bar, outer[1]);
}

/// Run the interactive UI. Returns an error when stdin/stdout are not a terminal.
pub fn run(img: &Image, analysis: &AnalysisResult, cfg: &DiveConfig) -> Result<(), String> {
    if !std::io::IsTerminal::is_terminal(&std::io::stdin())
        || !std::io::IsTerminal::is_terminal(&std::io::stdout())
    {
        return Err("stdin is not a terminal (use --json or --ci)".into());
    }
    let (per_layer, aggregate) = build_view_trees(img);
    let mut app = App {
        cfg,
        img,
        analysis,
        per_layer,
        aggregate,
        focus: Focus::Layers,
        selected_layer: 0,
        selected_row: 0,
        aggregated: cfg.show_aggregated_changes,
        collapsed: HashSet::new(),
        show: ShowFlags {
            added: true,
            removed: true,
            modified: true,
            unmodified: true,
        },
        show_attributes: cfg.show_attributes,
        sort_by_size: false,
        filter: String::new(),
        filter_active: false,
    };
    let mut terminal = ratatui::init();
    let result = (|| -> Result<(), String> {
        loop {
            terminal
                .draw(|frame| draw(frame, &app))
                .map_err(|e| e.to_string())?;
            let ev = event::read().map_err(|e| e.to_string())?;
            if let Event::Key(key) = ev {
                if app.handle_key(key) {
                    break;
                }
            }
        }
        Ok(())
    })();
    ratatui::restore();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_normalization() {
        assert_eq!(normalize_spec("Ctrl+C"), "ctrl+c");
        assert_eq!(normalize_spec("PAGEUP"), "pgup");
        assert_eq!(normalize_spec("ctrl+slash"), "ctrl+slash");
    }

    #[test]
    fn mode_string_renders_unix_bits() {
        assert_eq!(mode_string(0o755, true), "drwxr-xr-x");
        assert_eq!(mode_string(0o644, false), "-rw-r--r--");
    }

    #[test]
    fn action_lookup_respects_focus() {
        let cfg = DiveConfig::default();
        assert_eq!(
            action_for(&cfg, "ctrl+a", true).as_deref(),
            Some("compare-all")
        );
        assert_eq!(
            action_for(&cfg, "ctrl+a", false).as_deref(),
            Some("toggle-added-files")
        );
        assert_eq!(
            action_for(&cfg, "tab", true).as_deref(),
            Some("toggle-view")
        );
        assert!(action_for(&cfg, "zzz", false).is_none());
    }
}
