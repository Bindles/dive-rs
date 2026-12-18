//! CLI parsing (cobra compatible) and command execution.

use crate::analyze::{self, AnalysisResult};
use crate::archive::{self, Image};
use crate::ci::{CiEvalOptions, CiEvaluator};
use crate::config::{self, DiveConfig};
use crate::export;
use crate::humanize;
use crate::tui;
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

pub const VERSION: &str = "v0.13.1";

const HELP: &str = include_str!("../assets/help.txt");
const HELP_VERSION: &str = include_str!("../assets/version-help.txt");
const HELP_COMPLETION: &str = include_str!("../assets/completion-help.txt");
const HELP_BUILD: &str = include_str!("../assets/build-help-cmd.txt");
const HELP_HELP: &str = include_str!("../assets/help-help-cmd.txt");
const HELP_COMPLETION_SHELL: &str = include_str!("../assets/completion-shell-help.txt");
const COMPLETION_BASH: &str = include_str!("../assets/completion-bash.sh");
const COMPLETION_ZSH: &str = include_str!("../assets/completion-zsh.sh");
const COMPLETION_FISH: &str = include_str!("../assets/completion-fish.fish");
const COMPLETION_POWERSHELL: &str = include_str!("../assets/completion-powershell.ps1");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    DockerEngine,
    PodmanEngine,
    DockerArchive,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::DockerEngine => "docker",
            Source::PodmanEngine => "podman",
            Source::DockerArchive => "docker-archive",
        }
    }
    pub fn parse(s: &str) -> Option<Source> {
        match s {
            "docker" => Some(Source::DockerEngine),
            "podman" => Some(Source::PodmanEngine),
            "docker-archive" | "docker-tar" => Some(Source::DockerArchive),
            _ => None,
        }
    }
}

/// Go `DeriveImageSource`: `scheme://image` selects the source; unknown schemes give None.
pub fn derive_source(image: &str) -> (Option<Source>, String) {
    match image.split_once("://") {
        Some((scheme, rest)) => match Source::parse(scheme) {
            Some(s) => (Some(s), rest.to_string()),
            None => (None, String::new()),
        },
        None => (None, String::new()),
    }
}

#[derive(Default)]
pub struct Flags {
    pub config: Option<String>,
    pub source: Option<String>,
    pub version: bool,
    pub ignore_errors: bool,
    pub ci: bool,
    pub json: Option<String>,
    pub ci_config: Option<String>,
    pub lowest_efficiency: Option<String>,
    pub highest_wasted_bytes: Option<String>,
    pub highest_user_wasted_percent: Option<String>,
    pub help: bool,
}

pub enum Cmd {
    Analyze { image: Option<String> },
    Build { args: Vec<String> },
    Version,
    Completion { shell: Option<String> },
    Help { topic: Option<String> },
    RootHelp,
}

pub struct Parsed {
    pub cmd: Cmd,
    pub flags: Flags,
}

pub struct CliError {
    pub message: String,
}

fn err<T>(message: impl Into<String>) -> Result<T, CliError> {
    Err(CliError {
        message: message.into(),
    })
}

/// strconv.ParseBool, also used by viper's cast.ToBool.
pub fn parse_bool(s: &str) -> Result<bool, String> {
    match s {
        "1" | "t" | "T" | "TRUE" | "true" | "True" => Ok(true),
        "0" | "f" | "F" | "FALSE" | "false" | "False" => Ok(false),
        _ => Err(format!(
            "strconv.ParseBool: parsing \"{s}\": invalid syntax"
        )),
    }
}

fn parse_root(args: &[String], flags: &mut Flags) -> Result<Vec<String>, CliError> {
    let mut positional = Vec::new();
    let mut after_dd = false;
    let mut i = 0usize;
    while i < args.len() {
        let a = args[i].clone();
        if after_dd {
            positional.push(a);
            i += 1;
            continue;
        }
        if a == "--" {
            after_dd = true;
            i += 1;
            continue;
        }
        if let Some(long) = a.strip_prefix("--") {
            let (name, inline) = match long.split_once('=') {
                Some((n, v)) => (n.to_string(), Some(v.to_string())),
                None => (long.to_string(), None),
            };
            let take_val = |i: &mut usize, inline: Option<String>| -> Result<String, CliError> {
                if let Some(v) = inline {
                    Ok(v)
                } else {
                    *i += 1;
                    match args.get(*i) {
                        Some(v) => Ok(v.clone()),
                        None => err(format!("flag needs an argument: --{name}")),
                    }
                }
            };
            match name.as_str() {
                "config" => flags.config = Some(take_val(&mut i, inline)?),
                "source" => flags.source = Some(take_val(&mut i, inline)?),
                "json" => flags.json = Some(take_val(&mut i, inline)?),
                "ci-config" => flags.ci_config = Some(take_val(&mut i, inline)?),
                "lowestEfficiency" => flags.lowest_efficiency = Some(take_val(&mut i, inline)?),
                "highestWastedBytes" => {
                    flags.highest_wasted_bytes = Some(take_val(&mut i, inline)?)
                }
                "highestUserWastedPercent" => {
                    flags.highest_user_wasted_percent = Some(take_val(&mut i, inline)?)
                }
                "ci" | "ignore-errors" | "version" | "help" => {
                    let val = match inline {
                        Some(v) => match parse_bool(&v) {
                            Ok(b) => b,
                            Err(e) => {
                                return err(format!(
                                    "invalid argument \"{v}\" for \"--{name}\" flag: {e}"
                                ))
                            }
                        },
                        None => true,
                    };
                    match name.as_str() {
                        "ci" => flags.ci = val,
                        "ignore-errors" => flags.ignore_errors = val,
                        "version" => flags.version = val,
                        _ => flags.help = val,
                    }
                }
                _ => return err(format!("unknown flag: --{name}")),
            }
            i += 1;
            continue;
        }
        if a.len() > 1 && a.starts_with('-') {
            let chars: Vec<char> = a[1..].chars().collect();
            let mut ci = 0usize;
            while ci < chars.len() {
                let c = chars[ci];
                match c {
                    'i' => flags.ignore_errors = true,
                    'v' => flags.version = true,
                    'h' => flags.help = true,
                    'j' => {
                        let rest: String = chars[ci + 1..].iter().collect();
                        let val = if !rest.is_empty() {
                            rest.strip_prefix('=').unwrap_or(&rest).to_string()
                        } else {
                            i += 1;
                            match args.get(i) {
                                Some(v) => v.clone(),
                                None => return err("flag needs an argument: 'j' in -j"),
                            }
                        };
                        flags.json = Some(val);
                        break;
                    }
                    _ => return err(format!("unknown shorthand flag: '{c}' in -{}", chars[0])),
                }
                ci += 1;
            }
            i += 1;
            continue;
        }
        positional.push(a);
        i += 1;
    }
    Ok(positional)
}

pub fn parse(args: &[String]) -> Result<Parsed, CliError> {
    let mut flags = Flags::default();
    if let Some(first) = args.first() {
        match first.as_str() {
            "build" => {
                return Ok(Parsed {
                    cmd: Cmd::Build {
                        args: args[1..].to_vec(),
                    },
                    flags,
                })
            }
            "version" => {
                if args[1..].iter().any(|a| a == "-h" || a == "--help") {
                    return Ok(Parsed {
                        cmd: Cmd::Help {
                            topic: Some("version".into()),
                        },
                        flags,
                    });
                }
                return Ok(Parsed {
                    cmd: Cmd::Version,
                    flags,
                });
            }
            "completion" => {
                let rest = &args[1..];
                if rest.is_empty() || rest.iter().any(|a| a == "-h" || a == "--help") {
                    return Ok(Parsed {
                        cmd: Cmd::Help {
                            topic: Some("completion".into()),
                        },
                        flags,
                    });
                }
                let shell = rest[0].clone();
                if rest.len() > 1 {
                    return err(format!("accepts at most 1 arg(s), received {}", rest.len()));
                }
                return Ok(Parsed {
                    cmd: Cmd::Completion { shell: Some(shell) },
                    flags,
                });
            }
            "help" => {
                return Ok(Parsed {
                    cmd: Cmd::Help {
                        topic: args.get(1).cloned(),
                    },
                    flags,
                })
            }
            _ => {}
        }
    }
    let positional = parse_root(args, &mut flags)?;
    if flags.help {
        return Ok(Parsed {
            cmd: Cmd::RootHelp,
            flags,
        });
    }
    if positional.len() > 1 {
        return err(format!(
            "accepts at most 1 arg(s), received {}",
            positional.len()
        ));
    }
    Ok(Parsed {
        cmd: Cmd::Analyze {
            image: positional.into_iter().next(),
        },
        flags,
    })
}

fn print_help_topic(topic: Option<&str>) -> i32 {
    match topic {
        None => print!("{HELP}"),
        Some("build") => print!("{HELP_BUILD}"),
        Some("version") => print!("{HELP_VERSION}"),
        Some("completion") => print!("{HELP_COMPLETION}"),
        Some("help") => print!("{HELP_HELP}"),
        Some("bash") | Some("zsh") | Some("fish") | Some("powershell") => {
            print!("{HELP_COMPLETION_SHELL}")
        }
        Some(other) => {
            eprintln!("Unknown help topic [{other}]");
            print!("{HELP}");
            return 0;
        }
    }
    0
}

struct LoadedConfig {
    cfg: DiveConfig,
}

/// Load the config file like upstream `initConfig`: explicit `--config` errors exit 0.
fn load_config(flags: &Flags) -> Result<LoadedConfig, i32> {
    let mut cfg = DiveConfig::default();
    if let Some(explicit) = &flags.config {
        match fs::read_to_string(explicit) {
            Ok(text) => match cfg.apply_yaml(&text) {
                Ok(()) => {
                    println!("Using config file: {explicit}");
                    return Ok(LoadedConfig { cfg });
                }
                Err(e) => {
                    println!("While parsing config: {e}");
                    return Err(0);
                }
            },
            Err(e) => {
                println!("open {explicit}: {e}");
                return Err(0);
            }
        }
    }
    let home = dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
    let xdg_home = env::var("XDG_CONFIG_HOME").ok();
    let xdg_dirs = env::var("XDG_CONFIG_DIRS").ok();
    let path = config::default_config_path(&home, xdg_home.as_deref(), xdg_dirs.as_deref());
    if let Ok(text) = fs::read_to_string(&path) {
        if cfg.apply_yaml(&text).is_ok() {
            println!("Using config file: {}", path.display());
            return Ok(LoadedConfig { cfg });
        }
    }
    Ok(LoadedConfig { cfg })
}

fn env_bool(name: &str) -> bool {
    env::var(name)
        .ok()
        .and_then(|v| parse_bool(&v).ok())
        .unwrap_or(false)
}

fn resolver_name(source: Source) -> &'static str {
    match source {
        Source::DockerEngine => "docker-engine",
        Source::PodmanEngine => "podman",
        Source::DockerArchive => "docker-archive",
    }
}

fn fetch_image(source: Source, image: &str) -> Result<Image, String> {
    match source {
        Source::DockerArchive => {
            let f = fs::File::open(image).map_err(|e| e.to_string())?;
            let ar = archive::parse_archive(std::io::BufReader::new(f))?;
            ar.to_image()
        }
        Source::DockerEngine => engine_save("docker", image),
        Source::PodmanEngine => engine_save("podman", image),
    }
}

fn engine_save(bin: &str, image: &str) -> Result<Image, String> {
    let output = Command::new(bin)
        .arg("save")
        .arg(image)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                format!("cannot find {bin} client executable")
            } else {
                e.to_string()
            }
        })?;
    if !output.status.success() {
        let se = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if se.is_empty() {
            return Err(format!("{bin} save failed"));
        }
        return Err(se);
    }
    let ar = archive::parse_archive(std::io::Cursor::new(output.stdout))?;
    ar.to_image()
}

fn run_build(flags: &Flags, cfg: &DiveConfig, build_args: &[String]) -> i32 {
    let engine = flags
        .source
        .clone()
        .or_else(|| env::var("DIVE_CONTAINER_ENGINE").ok())
        .unwrap_or_else(|| cfg.container_engine.clone());
    let Some(source) = Source::parse(&engine) else {
        eprintln!("cannot determine image provider: unable to determine image resolver");
        return 1;
    };
    if source == Source::DockerArchive {
        println!("\x1b[1mBuilding image...\x1b[0m");
        eprintln!("cannot build image");
        eprintln!("build option not supported for docker archive resolver");
        return 1;
    }
    let bin = if source == Source::PodmanEngine {
        "podman"
    } else {
        "docker"
    };
    println!("\x1b[1mBuilding image...\x1b[0m");
    let output = match Command::new(bin)
        .arg("build")
        .arg("-q")
        .args(build_args)
        .stdin(Stdio::null())
        .output()
    {
        Ok(o) => o,
        Err(e) => {
            eprintln!("cannot build image");
            if e.kind() == std::io::ErrorKind::NotFound {
                eprintln!("cannot find {bin} client executable");
            } else {
                eprintln!("{e}");
            }
            return 1;
        }
    };
    if !output.status.success() {
        eprintln!("cannot build image");
        let se = String::from_utf8_lossy(&output.stderr).trim().to_string();
        eprintln!("{se}");
        return 1;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let image_id = stdout
        .lines()
        .rev()
        .map(|l| l.trim())
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .to_string();
    if image_id.is_empty() {
        eprintln!("cannot build image");
        eprintln!("could not determine built image id");
        return 1;
    }
    let img = match engine_save(bin, &image_id) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("cannot fetch image");
            eprintln!("{e}");
            return 1;
        }
    };
    run_on_image(&img, flags, cfg, None)
}

/// Shared tail: analyze, export JSON, CI evaluation, or TUI.
fn run_on_image(
    img: &Image,
    flags: &Flags,
    cfg: &DiveConfig,
    ci_state: Option<(&CiEvalOptions, bool)>,
) -> i32 {
    println!("\x1b[1mAnalyzing image...\x1b[0m");
    let layer_sizes: Vec<u64> = img.layers.iter().map(|l| l.size).collect();
    let analysis: AnalysisResult = analyze::analyze(&img.trees, &layer_sizes);

    if let Some(path) = &flags.json {
        println!("\x1b[1mExporting image to '{path}'...\x1b[0m");
        let exp = export::build(img, &analysis);
        let bytes = match serde_json::to_vec_pretty(&exp) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("cannot marshal export payload");
                eprintln!("{e}");
                return 1;
            }
        };
        let mut file = match fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
        {
            Ok(f) => f,
            Err(e) => {
                eprintln!("cannot open export file");
                eprintln!("{e}");
                return 1;
            }
        };
        if let Err(e) = file.write_all(&bytes) {
            eprintln!("cannot write to export file");
            eprintln!("{e}");
            return 1;
        }
        return 0;
    }

    if let Some((opts, is_ci)) = ci_state {
        if is_ci {
            println!("  efficiency: {:2.4} %", analysis.efficiency * 100.0);
            println!(
                "  wastedBytes: {} bytes ({})",
                analysis.wasted_bytes,
                humanize::bytes(analysis.wasted_bytes)
            );
            println!(
                "  userWastedPercent: {:2.4} %",
                analysis.wasted_user_percent * 100.0
            );
            let mut ev = CiEvaluator::new(opts.clone());
            let pass = ev.evaluate(&analysis);
            print!("{}", ev.report());
            println!();
            return if pass { 0 } else { 1 };
        }
    }

    match tui::run(img, &analysis, cfg) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("cannot start TUI: {e}");
            1
        }
    }
}

fn yaml_scalar_to_string(v: &serde_yaml::Value) -> Option<String> {
    match v {
        serde_yaml::Value::String(s) => Some(s.clone()),
        serde_yaml::Value::Number(n) => Some(n.to_string()),
        serde_yaml::Value::Bool(b) => Some(b.to_string()),
        serde_yaml::Value::Null => Some(String::new()),
        _ => None,
    }
}

fn read_ci_rules(path: &str) -> Result<BTreeMap<String, String>, String> {
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let value: serde_yaml::Value = serde_yaml::from_str(&text).map_err(|e| e.to_string())?;
    let mut out = BTreeMap::new();
    if let Some(rules) = value.get("rules").and_then(|r| r.as_mapping()) {
        for (k, v) in rules {
            if let (Some(key), Some(val)) = (k.as_str(), yaml_scalar_to_string(v)) {
                let lower = key.to_lowercase();
                let canon = match lower.as_str() {
                    "lowestefficiency" => "lowestEfficiency",
                    "highestwastedbytes" => "highestWastedBytes",
                    "highestuserwastedpercent" => "highestUserWastedPercent",
                    _ => continue,
                };
                out.insert(canon.to_string(), val);
            }
        }
    }
    Ok(out)
}

fn run_analyze(flags: &Flags, cfg: &DiveConfig, image_arg: &str) -> i32 {
    let (derived, rest) = derive_source(image_arg);
    let (source, image) = match derived {
        Some(s) => (s, rest),
        None => {
            let src_str = flags
                .source
                .clone()
                .or_else(|| env::var("DIVE_SOURCE").ok().filter(|s| !s.is_empty()))
                .or_else(|| cfg.source.clone())
                .unwrap_or_else(|| "docker".into());
            match Source::parse(&src_str) {
                Some(s) => (s, image_arg.to_string()),
                None => {
                    println!("unable to determine image source: {src_str}");
                    return 1;
                }
            }
        }
    };

    let is_ci = flags.ci || env_bool("CI");
    let mut ci_opts = CiEvalOptions {
        values: BTreeMap::new(),
    };
    if is_ci {
        let ci_path = flags.ci_config.clone().unwrap_or_else(|| ".dive-ci".into());
        let mut file_rules: BTreeMap<String, String> = BTreeMap::new();
        if Path::new(&ci_path).exists() {
            println!("  Using CI config: {ci_path}");
            match read_ci_rules(&ci_path) {
                Ok(r) => file_rules = r,
                Err(e) => {
                    println!("ci configuration error: {e}");
                    return 1;
                }
            }
        } else {
            println!("  Using default CI config");
        }
        let defaults = [
            (
                "lowestEfficiency",
                flags.lowest_efficiency.clone(),
                "0.9".to_string(),
            ),
            (
                "highestWastedBytes",
                flags.highest_wasted_bytes.clone(),
                "disabled".to_string(),
            ),
            (
                "highestUserWastedPercent",
                flags.highest_user_wasted_percent.clone(),
                "0.1".to_string(),
            ),
        ];
        for (key, flag_val, default) in defaults {
            let v = flag_val
                .or_else(|| file_rules.get(key).cloned())
                .unwrap_or(default);
            ci_opts.values.insert(key.to_string(), v);
        }
    }

    println!(
        "\x1b[1mImage Source: \x1b[0m{}://{}",
        source.as_str(),
        image
    );
    println!(
        "\x1b[1mExtracting image from {}...\x1b[0m (this can take a while for large images)",
        resolver_name(source)
    );
    let img = match fetch_image(source, &image) {
        Ok(i) => i,
        Err(e) => {
            if let Some(msg) = e.strip_prefix(archive::FATAL_PREFIX) {
                // Upstream prints tar read errors to stdout and exits 1 inside the archive reader.
                println!("{msg}");
                return 1;
            }
            eprintln!("cannot fetch image");
            eprintln!("{e}");
            return 1;
        }
    };
    let ci_state = if is_ci { Some((&ci_opts, true)) } else { None };
    run_on_image(&img, flags, cfg, ci_state)
}

pub fn run(args: Vec<String>) -> i32 {
    let parsed = match parse(&args) {
        Ok(p) => p,
        Err(e) => {
            // Cobra writes "Error: <msg>" plus the usage block to stderr; main() then prints the
            // error text to stdout with fmt.Println and exits 1.
            println!("{}", e.message);
            let usage = HELP.find("Usage:").map(|i| &HELP[i..]).unwrap_or("");
            eprint!("Error: {}\n{usage}\n", e.message);
            return 1;
        }
    };
    match parsed.cmd {
        Cmd::RootHelp => print_help_topic(None),
        Cmd::Help { topic } => print_help_topic(topic.as_deref()),
        Cmd::Version => match load_config(&parsed.flags) {
            Ok(_) => {
                println!("dive {VERSION}");
                0
            }
            Err(code) => code,
        },
        Cmd::Completion { shell } => {
            if let Err(code) = load_config(&parsed.flags) {
                return code;
            }
            match shell.as_deref() {
                Some("bash") => print!("{COMPLETION_BASH}"),
                Some("zsh") => print!("{COMPLETION_ZSH}"),
                Some("fish") => print!("{COMPLETION_FISH}"),
                Some("powershell") => print!("{COMPLETION_POWERSHELL}"),
                _ => print!("{HELP_COMPLETION}"),
            }
            0
        }
        Cmd::Build { args: build_args } => {
            let loaded = match load_config(&parsed.flags) {
                Ok(l) => l,
                Err(code) => return code,
            };
            run_build(&parsed.flags, &loaded.cfg, &build_args)
        }
        Cmd::Analyze { image } => {
            let Some(image_arg) = image else {
                if parsed.flags.version {
                    let _ = load_config(&parsed.flags);
                    println!("dive {VERSION}");
                    return 0;
                }
                println!("No image argument given");
                return 1;
            };
            let loaded = match load_config(&parsed.flags) {
                Ok(l) => l,
                Err(code) => return code,
            };
            run_analyze(&parsed.flags, &loaded.cfg, &image_arg)
        }
    }
}
