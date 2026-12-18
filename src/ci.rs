//! CI rules and report (`runtime/ci`).

use crate::analyze::AnalysisResult;
use crate::humanize::{bytes, parse_bytes};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Passed,
    Failed,
    Warning,
    Disabled,
    Configured,
    Misconfigured,
}

impl Status {
    /// aurora v4 emits ANSI codes even when stdout is not a terminal; match it byte for byte.
    pub fn text(self) -> &'static str {
        match self {
            Status::Passed => "PASS",
            Status::Failed => "\x1b[1;7;31mFAIL\x1b[0m",
            Status::Warning => "\x1b[34mWARN\x1b[0m",
            Status::Disabled => "\x1b[34mSKIP\x1b[0m",
            Status::Configured => "CONFIGURED   ",
            Status::Misconfigured => "\x1b[1;7;31mMISCONFIGURED\x1b[0m",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RuleKind {
    LowestEfficiency,
    HighestWastedBytes,
    HighestUserWastedPercent,
}

impl RuleKind {
    pub fn key(self) -> &'static str {
        match self {
            RuleKind::LowestEfficiency => "rules.lowestEfficiency",
            RuleKind::HighestWastedBytes => "rules.highestWastedBytes",
            RuleKind::HighestUserWastedPercent => "rules.highestUserWastedPercent",
        }
    }
    pub fn short(self) -> &'static str {
        match self {
            RuleKind::LowestEfficiency => "lowestEfficiency",
            RuleKind::HighestWastedBytes => "highestWastedBytes",
            RuleKind::HighestUserWastedPercent => "highestUserWastedPercent",
        }
    }
}

const RULES: [RuleKind; 3] = [
    RuleKind::LowestEfficiency,
    RuleKind::HighestWastedBytes,
    RuleKind::HighestUserWastedPercent,
];

#[derive(Clone, Debug)]
pub struct CiEvalOptions {
    /// Keyed by short rule name: lowestEfficiency, highestWastedBytes, highestUserWastedPercent.
    pub values: BTreeMap<String, String>,
}

#[derive(Default)]
pub struct Tally {
    pub pass: usize,
    pub fail: usize,
    pub warn: usize,
    pub skip: usize,
    pub total: usize,
}

pub struct RefFile {
    pub count: usize,
    pub size_bytes: u64,
    pub path: String,
}

pub struct CiEvaluator {
    pub options: CiEvalOptions,
    pub results: BTreeMap<String, (Status, String)>,
    pub tally: Tally,
    pub pass: bool,
    pub misconfigured: bool,
    pub inefficient_files: Vec<RefFile>,
}

fn parse_float(value: &str) -> Result<f64, String> {
    value
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("strconv.ParseFloat: parsing \"{value}\": invalid syntax"))
}

fn validate(kind: RuleKind, value: &str) -> Result<(), String> {
    match kind {
        RuleKind::LowestEfficiency | RuleKind::HighestUserWastedPercent => {
            let v =
                parse_float(value).map_err(|e| format!("invalid config value ('{value}'): {e}"))?;
            if !(0.0..=1.0).contains(&v) {
                return Err(format!(
                    "{} config value is outside allowed range (0-1), given '{value}'",
                    kind.short()
                ));
            }
            Ok(())
        }
        RuleKind::HighestWastedBytes => parse_bytes(value)
            .map(|_| ())
            .map_err(|e| format!("invalid config value ('{value}'): {e}")),
    }
}

fn evaluate_rule(kind: RuleKind, value: &str, a: &AnalysisResult) -> (Status, String) {
    match kind {
        RuleKind::LowestEfficiency => match parse_float(value) {
            Err(e) => (
                Status::Failed,
                format!("invalid config value ('{value}'): {e}"),
            ),
            Ok(threshold) => {
                if threshold > a.efficiency {
                    (
                        Status::Failed,
                        format!(
                            "image efficiency is too low (efficiency={} < threshold={})",
                            a.efficiency, threshold
                        ),
                    )
                } else {
                    (Status::Passed, String::new())
                }
            }
        },
        RuleKind::HighestWastedBytes => match parse_bytes(value) {
            Err(e) => (
                Status::Failed,
                format!("invalid config value ('{value}'): {e}"),
            ),
            Ok(threshold) => {
                if a.wasted_bytes > threshold {
                    (
                        Status::Failed,
                        format!(
                            "too many bytes wasted (wasted-bytes={} > threshold={})",
                            a.wasted_bytes, threshold
                        ),
                    )
                } else {
                    (Status::Passed, String::new())
                }
            }
        },
        RuleKind::HighestUserWastedPercent => match parse_float(value) {
            Err(e) => (
                Status::Failed,
                format!("invalid config value ('{value}'): {e}"),
            ),
            Ok(threshold) => {
                if threshold < a.wasted_user_percent {
                    (
                        Status::Failed,
                        format!(
                            "too many bytes wasted, relative to the user bytes added (%-user-wasted-bytes={} > threshold={})",
                            a.wasted_user_percent, threshold
                        ),
                    )
                } else {
                    (Status::Passed, String::new())
                }
            }
        },
    }
}

impl CiEvaluator {
    pub fn new(options: CiEvalOptions) -> Self {
        Self {
            options,
            results: BTreeMap::new(),
            tally: Tally::default(),
            pass: true,
            misconfigured: false,
            inefficient_files: Vec::new(),
        }
    }

    fn value(&self, kind: RuleKind) -> String {
        self.options
            .values
            .get(kind.short())
            .cloned()
            .unwrap_or_else(|| "disabled".into())
    }

    pub fn evaluate(&mut self, analysis: &AnalysisResult) -> bool {
        let mut can_evaluate = true;
        for kind in RULES {
            let value = self.value(kind);
            if value == "disabled" {
                self.results.insert(
                    kind.key().into(),
                    (Status::Configured, "rule disabled".into()),
                );
                continue;
            }
            match validate(kind, &value) {
                Err(msg) => {
                    self.results
                        .insert(kind.key().into(), (Status::Misconfigured, msg));
                    can_evaluate = false;
                }
                Ok(()) => {
                    self.results
                        .insert(kind.key().into(), (Status::Configured, "test".into()));
                }
            }
        }
        if !can_evaluate {
            self.pass = false;
            self.misconfigured = true;
            return self.pass;
        }

        let n = analysis.inefficiencies.len();
        for idx in 0..n {
            let f = &analysis.inefficiencies[n - 1 - idx];
            self.inefficient_files.push(RefFile {
                count: f.count,
                size_bytes: f.cumulative_size.max(0) as u64,
                path: f.path.clone(),
            });
        }

        for kind in RULES {
            let value = self.value(kind);
            if value == "disabled" {
                self.results.insert(
                    kind.key().into(),
                    (Status::Disabled, "rule disabled".into()),
                );
                continue;
            }
            let (status, message) = evaluate_rule(kind, &value, analysis);
            if status == Status::Failed {
                self.pass = false;
            }
            self.results.insert(kind.key().into(), (status, message));
        }

        self.tally.total = self.results.len();
        for (status, _) in self.results.values() {
            match status {
                Status::Passed => self.tally.pass += 1,
                Status::Failed => self.tally.fail += 1,
                Status::Warning => self.tally.warn += 1,
                Status::Disabled => self.tally.skip += 1,
                _ => {}
            }
        }
        self.pass
    }

    pub fn report(&self) -> String {
        let mut sb = String::new();
        sb.push_str("\x1b[1mInefficient Files:\x1b[0m\n");
        sb.push_str(&format!(
            "{:>5}  {:>12}  {:<}\n",
            "Count", "Wasted Space", "File Path"
        ));
        if self.inefficient_files.is_empty() {
            sb.push_str("None\n");
        } else {
            for f in &self.inefficient_files {
                sb.push_str(&format!(
                    "{:>5}  {:>12}  {}\n",
                    f.count,
                    bytes(f.size_bytes),
                    f.path
                ));
            }
        }
        sb.push_str("\x1b[1mResults:\x1b[0m\n");
        let status = if self.tally.fail > 0 { "FAIL" } else { "PASS" };
        for (key, (st, msg)) in &self.results {
            let name = key.strip_prefix("rules.").unwrap_or(key);
            if !msg.is_empty() {
                sb.push_str(&format!("  {}: {}: {}\n", st.text(), name, msg));
            } else {
                sb.push_str(&format!("  {}: {}\n", st.text(), name));
            }
        }
        if self.misconfigured {
            sb.push_str("\x1b[31mCI Misconfigured\x1b[0m\n");
        } else {
            let color = if self.pass { "32" } else { "31" };
            sb.push_str(&format!(
                "\x1b[{color}mResult:{} [Total:{}] [Passed:{}] [Failed:{}] [Warn:{}] [Skipped:{}]\x1b[0m\n",
                status,
                self.tally.total,
                self.tally.pass,
                self.tally.fail,
                self.tally.warn,
                self.tally.skip
            ));
        }
        sb
    }
}
