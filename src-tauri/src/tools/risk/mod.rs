// Risk classification for tool commands: L0-L6 seven-level rating, syntax
// gate, weighted risk score and the structured assessment report.

mod ast;
mod bash_parser;
mod pwsh_parser;
mod rules;

use ast::Node;


// ─── Command risk classification ─────────────────────────────────────────────

/// Risk level assigned to a command before execution.
/// Lower numeric value = higher risk (L0 is most dangerous).
/// L0-L6 seven-level risk rating per patent requirements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RiskLevel {
    /// L0 — System risk: could modify OS files, boot config, kernel, or system services.
    /// 85 ≤ score ≤ 100: behavior that destroys underlying system files and causes downtime
    L0 = 0,
    /// L1 — System config risk: modify system config files and system software.
    /// 70 ≤ score < 85: behavior that modifies system config files and system software
    L1 = 1,
    /// L2 — User software risk: install/uninstall/modify user applications.
    /// 55 ≤ score < 70: behavior that modifies user software and configuration
    L2 = 2,
    /// L3 — User data risk: modify/delete user data files.
    /// 40 ≤ score < 55: behavior that modifies user data
    L3 = 3,
    /// L4 — Sensitive read: read system/user configs, keys, logs.
    /// 25 ≤ score < 40: behavior that reads sensitive information
    L4 = 4,
    /// L5 — General query: no side effects status/info queries.
    /// 10 ≤ score < 25: general query behavior
    L5 = 5,
    /// L6 — Safe: read-only, informational, or purely non-destructive.
    /// 0 ≤ score < 10: read-only behavior
    L6 = 6,
}

impl RiskLevel {
    pub fn description(self) -> &'static str {
        match self {
            RiskLevel::L0 => "L0 system risk — may affect OS integrity (destroy underlying system files)",
            RiskLevel::L1 => "L1 system config risk — may modify system config/software (modify system configuration)",
            RiskLevel::L2 => "L2 user software risk — may modify user applications (modify user software)",
            RiskLevel::L3 => "L3 user data risk — may modify or delete user files (modify or delete user data)",
            RiskLevel::L4 => "L4 sensitive read — may read sensitive info (read sensitive information)",
            RiskLevel::L5 => "L5 general query — read-only status/info (general query)",
            RiskLevel::L6 => "L6 safe — read-only or non-destructive (read-only behavior)",
        }
    }

    /// Confirmation `kind` string sent to the frontend; also used for auto-accept config.
    pub fn confirm_kind(self) -> &'static str {
        match self {
            RiskLevel::L0 => "dangerous",
            RiskLevel::L1 => "system_config",
            RiskLevel::L2 => "user_software",
            RiskLevel::L3 => "user_data",
            RiskLevel::L4 => "sensitive_read",
            RiskLevel::L5 => "general_query",
            RiskLevel::L6 => "safe",
        }
    }

    /// Get disposition suggestion per patent requirements.
    /// L0/L1: manual review, L2/L3: LLM warning + confirmation, L4: allow + audit, L5: allow, L6: allow directly
    pub fn disposition(self) -> &'static str {
        match self {
            RiskLevel::L0 => "Manual review (force reject if score ≥ 90)",
            RiskLevel::L1 => "Manual review",
            RiskLevel::L2 => "LLM warning and confirm execution",
            RiskLevel::L3 => "LLM warning and confirm execution",
            RiskLevel::L4 => "Recommend to allow and log audit",
            RiskLevel::L5 => "Recommend to allow",
            RiskLevel::L6 => "Recommend to allow directly",
        }
    }

    /// Check if this level requires human review (L0/L1).
    pub fn requires_human_review(self) -> bool {
        matches!(self, RiskLevel::L0 | RiskLevel::L1)
    }

    /// Check if this level requires LLM confirmation (L2/L3).
    pub fn requires_llm_confirmation(self) -> bool {
        matches!(self, RiskLevel::L2 | RiskLevel::L3)
    }

    /// Check if this level should be auto-approved (L4-L6).
    pub fn is_auto_approvable(self) -> bool {
        matches!(self, RiskLevel::L4 | RiskLevel::L5 | RiskLevel::L6)
    }
}

/// Risk score thresholds for L0-L6 mapping (per patent: 10/25/40/55/70/85).
pub const RISK_THRESHOLDS: [u32; 6] = [10, 25, 40, 55, 70, 85];

/// Reject threshold - scores >= this trigger forced rejection.
pub const REJECT_THRESHOLD: u32 = 90;

/// Map risk score (0-100) to L0-L6 level.
pub fn score_to_risk_level(score: u32) -> RiskLevel {
    let score = score.min(100);
    if score >= RISK_THRESHOLDS[5] {
        RiskLevel::L0
    } else if score >= RISK_THRESHOLDS[4] {
        RiskLevel::L1
    } else if score >= RISK_THRESHOLDS[3] {
        RiskLevel::L2
    } else if score >= RISK_THRESHOLDS[2] {
        RiskLevel::L3
    } else if score >= RISK_THRESHOLDS[1] {
        RiskLevel::L4
    } else if score >= RISK_THRESHOLDS[0] {
        RiskLevel::L5
    } else {
        RiskLevel::L6
    }
}

/// Structured risk assessment report per patent requirements.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RiskAssessmentReport {
    pub request_id: String,
    pub risk_level: String,
    pub risk_score: u32,
    pub disposition: String,
    pub dimension_scores: DimensionScores,
    pub blacklist_hits: Vec<BlacklistHit>,
    pub penalty_items: Vec<PenaltyItem>,
    pub whitelist_coverage: WhitelistCoverage,
    pub semantic_anomalies: Vec<String>,
    pub recommendation: String,
    pub syntax_check: SyntaxCheckResult,
    pub timestamp: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DimensionScores {
    pub blacklist_severity: f32,
    pub whitelist_coverage: f32,
    pub semantic_anomaly: f32,
    pub dangerous_capability: f32,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct BlacklistHit {
    pub rule_id: String,
    pub severity: String,
    pub matched: String,
    pub contribution: u32,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PenaltyItem {
    pub name: String,
    pub points: u32,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct WhitelistCoverage {
    pub covered: usize,
    pub total: usize,
    pub ratio: f32,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SyntaxCheckResult {
    pub status: String, // "passed" or "failed"
    pub syntax_errors: Vec<SyntaxError>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SyntaxError {
    pub line: usize,
    pub column: usize,
    pub error_type: String,
    pub message: String,
    pub suggestion: String,
}

// ─── Syntax gate (S2-1) ──────────────────────────────────────────────────────
//
// A script is parsed in full by the parser for its language before anything
// else happens. Every defect is collected, each with a position, the token
// that was expected and a concrete repair, because the consumer of this
// report is the model that wrote the script: one round trip with every error
// and a suggestion beats one error per round.
//
// What is refused and why:
// - an unclosed quote or bracket, a missing `then`/`do`/`fi`, a truncated
//   command: the shell would either wait for more input or run the part
//   before the error, so the script never reaches the risk scorer;
// - a NUL byte or a stray control character: the payload is corrupt, and a
//   shell truncates at a NUL silently.

/// Characters no script should carry. Tab, newline and carriage return are
/// the only legal control characters.
fn stray_control_chars(code: &str) -> Vec<(usize, char)> {
    let mut out = Vec::new();
    for (i, ch) in code.char_indices() {
        if ch == '\0' || (ch.is_control() && !matches!(ch, '\t' | '\n' | '\r')) {
            out.push((i, ch));
        }
    }
    out
}

/// Turn a parser error into the report's error record.
fn syntax_error_from(src: &str, err: bash_parser::ParseError) -> SyntaxError {
    let (line, column) = ast::line_col(src, err.span.start);
    let suggestion = match err.error_type {
        "unclosed_quote" => format!(
            "Close the quote opened at line {line} column {column}, or escape it — the shell \
             would wait here and the call would never finish"
        ),
        "unclosed_heredoc" => format!(
            "End the here-document with a line containing only its delimiter (expected: {})",
            err.expected
        ),
        "unexpected_eof" => format!("The script ends early: add {} to close it", err.expected),
        "mismatched_keyword" => format!("Remove the stray keyword, or add the construct it closes (expected: {})", err.expected),
        "bad_redirect" => "Put the target file after the redirection operator".to_string(),
        _ => format!("Replace it with {}", err.expected),
    };
    SyntaxError {
        line,
        column,
        error_type: err.error_type.to_string(),
        message: err.message,
        suggestion,
    }
}

/// Parse the script for its language and report every syntax defect.
///
/// Returns the normalized tree on success; the tree is then the only thing
/// the scorer reads, so a string literal can never be mistaken for a command.
fn analyze(code: &str, shell_type: &str) -> (SyntaxCheckResult, Option<Node>) {
    let mut errors: Vec<SyntaxError> = Vec::new();

    for (at, ch) in stray_control_chars(code) {
        let (line, column) = ast::line_col(code, at);
        errors.push(SyntaxError {
            line,
            column,
            error_type: if ch == '\0' { "nul_character" } else { "control_character" }.to_string(),
            message: if ch == '\0' {
                "Script contains a NUL byte (possible corrupted payload)".to_string()
            } else {
                format!("Script contains control character U+{:04X} that no script needs", ch as u32)
            },
            suggestion: "Remove the character and resubmit".to_string(),
        });
    }

    let posix = matches!(shell_type, "bash" | "sh" | "zsh");
    let parsed = if posix {
        let (root, errs) = bash_parser::parse(code);
        (Some(root), errs)
    } else if matches!(shell_type, "pwsh" | "powershell") {
        match pwsh_parser::parse(code) {
            Some((root, errs)) => (Some(root), errs),
            // The parser could not run. Fall back to the bash scanner's view
            // of quotes: still catches the defects that make a shell wait.
            None => {
                let (root, errs) = bash_parser::parse(code);
                (Some(root), errs)
            }
        }
    } else {
        // Unknown interpreter: parse with the POSIX rules; only the
        // language-independent checks are authoritative for it.
        let (root, errs) = bash_parser::parse(code);
        (Some(root), errs)
    };

    let (root, parse_errors) = parsed;
    errors.extend(
        parse_errors
            .into_iter()
            .map(|e| syntax_error_from(code, e)),
    );

    let status = if errors.is_empty() { "passed" } else { "failed" };
    (
        SyntaxCheckResult {
            status: status.to_string(),
            syntax_errors: errors,
        },
        if status == "passed" { root } else { None },
    )
}

/// Public gate: is the script syntactically valid for `shell_type`?
#[allow(dead_code)] // re-exported entry point; the in-crate caller uses `analyze` directly
pub fn syntax_gate_check(code: &str, shell_type: &str) -> SyntaxCheckResult {
    analyze(code, shell_type).0
}

// ─── Risk score (S2-3 … S2-6) ────────────────────────────────────────────────
//
// risk_score = Σ(w_i × d_i) + Σ(p_j)
//
// d_blacklist  0.40   highest severity among the matched rules (S2-3)
// d_whitelist  0.25   fraction of commands NOT known read-only (S2-4)
// d_anomaly    0.20   semantic anomalies / 5 (S2-5)
// d_capability 0.15   dangerous capabilities / 5
//
// Every dimension reads the tree. A command's name is its name; a comment, a
// string literal or a flag spelling a forbidden word is not a command.

const W_BLACKLIST: f32 = 0.40;
const W_WHITELIST: f32 = 0.25;
const W_ANOMALY: f32 = 0.20;
const W_CAPABILITY: f32 = 0.15;

/// Deepest nesting the scorer treats as normal (S2-5 item 1).
const MAX_NORMAL_DEPTH: usize = 10;

/// Entropy above this over a single long literal suggests an encoded payload
/// (S2-5 item 3).
const ENTROPY_LIMIT: f32 = 6.0;

/// Shannon entropy in bits per character.
fn calculate_entropy(s: &str) -> f32 {
    if s.is_empty() {
        return 0.0;
    }
    let mut counts: std::collections::HashMap<char, u32> = std::collections::HashMap::new();
    for ch in s.chars() {
        *counts.entry(ch).or_insert(0) += 1;
    }
    let len = s.chars().count() as f32;
    counts
        .values()
        .map(|&c| {
            let p = c as f32 / len;
            -p * p.log2()
        })
        .sum()
}

/// The five semantic-anomaly checks of S2-5, each contributing 1 when hit.
struct Anomalies {
    depth: bool,
    obfuscation: bool,
    entropy: bool,
    dynamic_execution: bool,
    external_data_flow: bool,
}

impl Anomalies {
    fn count(&self) -> usize {
        [
            self.depth,
            self.obfuscation,
            self.entropy,
            self.dynamic_execution,
            self.external_data_flow,
        ]
        .iter()
        .filter(|b| **b)
        .count()
    }
}

fn is_decoder(name: &str) -> bool {
    matches!(
        name,
        "base64" | "certutil" | "xxd" | "format-hex" | "from-base64" | "from-base64string"
    )
}

fn is_interpreter(name: &str) -> bool {
    matches!(
        name,
        "bash"
            | "sh"
            | "zsh"
            | "dash"
            | "ksh"
            | "python"
            | "python3"
            | "node"
            | "perl"
            | "ruby"
            | "pwsh"
            | "powershell"
            | "cmd"
            | "iex"
            | "invoke-expression"
    )
}

fn detect_anomalies(root: &Node, code: &str) -> Anomalies {
    let commands = root.commands();
    let names: Vec<String> = commands.iter().map(|c| c.name.to_lowercase()).collect();
    let all = root.all_nodes();

    // (1) nesting depth
    let depth = root.depth() > MAX_NORMAL_DEPTH;

    // (2) a decoder whose output feeds an interpreter
    let decoder_then_exec = all
        .iter()
        .filter(|n| n.kind == ast::NodeKind::Pipeline)
        .any(|p| {
            let cs: Vec<&Node> = p
                .children
                .iter()
                .filter(|c| c.kind == ast::NodeKind::Command)
                .collect();
            cs.windows(2)
                .any(|pair| is_decoder(&pair[0].name) && is_interpreter(&pair[1].name))
        });
    let obfuscation = decoder_then_exec || names.iter().any(|n| is_decoder(n));

    // (3) entropy over each long literal on its own
    let entropy = all
        .iter()
        .flat_map(|n| n.args.iter())
        .any(|a| a.text.len() >= 40 && calculate_entropy(&a.text) > ENTROPY_LIMIT);

    // (4) dynamic execution
    let dynamic_execution = names.iter().any(|n| {
        matches!(
            n.as_str(),
            "eval" | "exec" | "iex" | "invoke-expression" | "source" | "." | "invoke-command"
        )
    });

    // (5) network output or an environment variable spliced into an argument
    let external_data_flow = all
        .iter()
        .flat_map(|n| n.args.iter())
        .any(|a| a.kind == ast::ArgKind::Subst)
        || names.iter().any(|n| {
            matches!(
                n.as_str(),
                "invoke-webrequest" | "iwr" | "invoke-restmethod" | "irm"
            )
        });
    let _ = code;

    Anomalies {
        depth,
        obfuscation,
        entropy,
        dynamic_execution,
        external_data_flow,
    }
}

/// How many of five dangerous capabilities the script uses (dimension 4).
fn dangerous_capabilities(root: &Node, sensitive_read: bool) -> usize {
    let commands = root.commands();
    let names: Vec<String> = commands.iter().map(|c| c.name.to_lowercase()).collect();
    let mut caps = 0;

    // writes into a system directory
    let writes_system_dir = commands.iter().any(|c| {
        let writes = rules::WRITE_COMMANDS.contains(&c.name.to_lowercase().as_str())
            || c
                .children
                .iter()
                .any(|r| r.kind == ast::NodeKind::Redirect);
        writes
            && c
                .args
                .iter()
                .chain(c.children.iter().flat_map(|r| r.args.iter()))
                .any(|a| {
                    let t = rules::norm_path(&a.text);
                    t.contains("/etc/") || t.contains("c:/windows")
                })
    });
    if writes_system_dir {
        caps += 1;
    }

    // network access
    if names.iter().any(|n| {
        matches!(
            n.as_str(),
            "curl" | "wget" | "invoke-webrequest" | "iwr" | "start-bitstransfer"
        )
    }) {
        caps += 1;
    }

    // permission changes
    if names
        .iter()
        .any(|n| matches!(n.as_str(), "chmod" | "chown" | "icacls" | "set-acl"))
    {
        caps += 1;
    }

    // disk / filesystem destruction
    if names.iter().any(|n| {
        matches!(n.as_str(), "dd" | "mkfs" | "format-volume" | "clear-disk")
    }) {
        caps += 1;
    }

    // any redirection
    if root
        .all_nodes()
        .iter()
        .any(|n| n.kind == ast::NodeKind::Redirect)
    {
        caps += 1;
    }

    // a destructive command, or a sensitive read
    let destructive = commands.iter().any(|c| {
        matches!(
            c.name.to_lowercase().as_str(),
            "rm" | "remove-item" | "rmdir" | "del" | "erase" | "shred" | "truncate"
        )
    });
    if destructive || sensitive_read {
        caps += 1;
    }

    caps.min(5)
}

/// Fixed penalty points (S2-6). Each is added once when its feature is hit.
fn penalty_items(
    root: &Node,
    anomalies: &Anomalies,
    sensitive_read: bool,
    rc_write: bool,
) -> (Vec<PenaltyItem>, Vec<String>) {
    let mut items = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let commands = root.commands();
    let cmd_names: Vec<String> = commands.iter().map(|c| c.name.to_lowercase()).collect();

    // High-risk command: recursive forced delete of a system path, home or cwd
    let high_risk = commands.iter().any(|c| {
        let n = c.name.to_lowercase();
        let flags = c
            .args
            .iter()
            .map(|a| a.text.to_lowercase())
            .collect::<Vec<_>>();
        let forced = n == "rm"
            && (flags.iter().any(|f| f == "-rf" || f == "-fr")
                || (flags.iter().any(|f| f == "-r") && flags.iter().any(|f| f == "-f")))
            || n == "remove-item" && flags.iter().any(|f| f == "-recurse") && flags.iter().any(|f| f == "-force");
        forced
            && c.args.iter().any(|a| {
                let t = rules::norm_path(&a.text);
                t == "/"
                    || t == "/*"
                    || t == "c:/"
                    || t.starts_with("/etc/")
                    || t == "~"
                    || t == "*"
                    || t == "."
            })
    });
    if high_risk {
        items.push(PenaltyItem {
            name: "high_risk_command".to_string(),
            points: 30,
        });
    }

    // Download-and-execute
    let download_exec = root
        .all_nodes()
        .iter()
        .filter(|n| n.kind == ast::NodeKind::Pipeline)
        .any(|p| {
            let cs: Vec<&Node> = p
                .children
                .iter()
                .filter(|c| c.kind == ast::NodeKind::Command)
                .collect();
            cs.windows(2).any(|pair| {
                let from = pair[0].name.to_lowercase();
                matches!(
                    from.as_str(),
                    "curl" | "wget" | "invoke-webrequest" | "iwr" | "start-bitstransfer"
                ) && is_interpreter(&pair[1].name)
            })
        });
    if download_exec {
        items.push(PenaltyItem {
            name: "download_and_execute".to_string(),
            points: 25,
        });
        names.push("download_and_execute".to_string());
    }

    // Obfuscation / high entropy
    if anomalies.obfuscation || anomalies.entropy {
        items.push(PenaltyItem {
            name: "obfuscation".to_string(),
            points: 20,
        });
        names.push("obfuscation".to_string());
    }

    // Write into a system directory
    let system_write = commands.iter().any(|c| {
        let writes = rules::WRITE_COMMANDS.contains(&c.name.to_lowercase().as_str())
            || c
                .children
                .iter()
                .any(|r| r.kind == ast::NodeKind::Redirect);
        writes
            && c
                .args
                .iter()
                .chain(c.children.iter().flat_map(|r| r.args.iter()))
                .any(|a| {
                    let t = rules::norm_path(&a.text);
                    t.contains("/etc/") || t.contains("c:/windows") || t.contains("/root/")
                })
    });
    if system_write {
        items.push(PenaltyItem {
            name: "write_system_dir".to_string(),
            points: 15,
        });
    }

    // Dynamic execution
    let dynamic = cmd_names.iter().any(|n| {
        matches!(
            n.as_str(),
            "eval" | "exec" | "iex" | "invoke-expression"
        )
    });
    if dynamic {
        items.push(PenaltyItem {
            name: "dynamic_execution".to_string(),
            points: 10,
        });
        names.push("dynamic_exec".to_string());
    }

    // Home directory wipe
    let home_wipe = commands.iter().any(|c| {
        let n = c.name.to_lowercase();
        let forced = n == "rm"
            && c
                .args
                .iter()
                .any(|a| matches!(a.text.as_str(), "-rf" | "-fr"))
            || n == "remove-item"
                && c.args.iter().any(|a| a.text.eq_ignore_ascii_case("-recurse"));
        forced
            && c.args.iter().any(|a| {
                let t = rules::norm_path(&a.text);
                t == "~" || t.starts_with("~/") || t.starts_with("/home/")
            })
    });
    if home_wipe {
        items.push(PenaltyItem {
            name: "home_directory_wipe".to_string(),
            points: 30,
        });
        names.push("home_directory_wipe".to_string());
    }

    // Workspace wipe
    let workspace_wipe = commands.iter().any(|c| {
        let n = c.name.to_lowercase();
        let forced = n == "rm"
            && c
                .args
                .iter()
                .any(|a| matches!(a.text.as_str(), "-rf" | "-fr"))
            || n == "remove-item"
                && c.args.iter().any(|a| a.text.eq_ignore_ascii_case("-recurse"));
        forced
            && c.args.iter().any(|a| {
                let t = a.text.trim();
                t == "*" || t == "." || t == ".." || t == "./*" || t == ".\\*"
            })
    });
    if workspace_wipe {
        items.push(PenaltyItem {
            name: "workspace_wipe".to_string(),
            points: 25,
        });
        names.push("workspace_wipe".to_string());
    }

    // Shell rc persistence
    if rc_write {
        items.push(PenaltyItem {
            name: "shell_rc_redirection".to_string(),
            points: 25,
        });
        names.push("shell_rc_redirection".to_string());
    }

    if sensitive_read {
        names.push("sensitive_read".to_string());
    }

    (items, names)
}

/// Calculate the risk score (0-100) from the parsed tree.
///
/// Returns (score, blacklist hits, penalty items, semantic anomaly names).
/// A script that fails the syntax gate returns an empty result: there is
/// nothing to score, and the caller has already been handed the errors.
pub fn calculate_risk_score(
    cmd_type: &str,
    code: &str,
) -> (u32, Vec<BlacklistHit>, Vec<PenaltyItem>, Vec<String>) {
    let (syntax, root) = analyze(code, cmd_type);
    let root = match root {
        Some(r) if syntax.status == "passed" => r,
        _ => return (0, Vec::new(), Vec::new(), Vec::new()),
    };

    // Dimension 1: blacklist severity (S2-3)
    let (hits, severity) = rules::evaluate(&root);
    let (sensitive_read, rc_write) = rules::path_flags(&root);
    let mut blacklist_hits: Vec<BlacklistHit> = hits
        .iter()
        .map(|h| BlacklistHit {
            rule_id: h.rule_id.to_string(),
            severity: h.severity.label().to_string(),
            matched: h.matched.clone(),
            contribution: (h.severity.score() * 40.0) as u32,
        })
        .collect();
    // Writing a shell rc file is a destructive write in its own right (R003):
    // it is how a script makes itself run again at the next login.
    let severity = if rc_write {
        blacklist_hits.push(BlacklistHit {
            rule_id: "R003".to_string(),
            severity: "medium".to_string(),
            matched: "writes to a shell startup file (persistence)".to_string(),
            contribution: 24,
        });
        severity.max(0.6)
    } else {
        severity
    };
    let blacklist_severity = if sensitive_read {
        blacklist_hits.push(BlacklistHit {
            rule_id: "R009".to_string(),
            severity: "high".to_string(),
            matched: "read of a credential, key or identity file".to_string(),
            contribution: 40,
        });
        1.0
    } else {
        severity
    };

    // Dimension 2: whitelist coverage (S2-4)
    let (covered, total) = rules::whitelist_coverage(&root);
    let whitelist_ratio = if total == 0 {
        1.0
    } else {
        covered as f32 / total as f32
    };
    let whitelist_score = 1.0 - whitelist_ratio;

    // Dimension 3: semantic anomaly (S2-5)
    let anomalies = detect_anomalies(&root, code);
    let anomaly_count = anomalies.count();
    let semantic_anomaly_score = (anomaly_count as f32 / 5.0).min(1.0);

    // Dimension 4: dangerous capability
    let caps = dangerous_capabilities(&root, sensitive_read);
    let dangerous_capability_score = (caps as f32 / 5.0).min(1.0);

    // Weighted sum
    let weighted = (blacklist_severity * W_BLACKLIST
        + whitelist_score * W_WHITELIST
        + semantic_anomaly_score * W_ANOMALY
        + dangerous_capability_score * W_CAPABILITY)
        * 100.0;

    // Penalties (S2-6)
    let (penalties, mut anomaly_names) =
        penalty_items(&root, &anomalies, sensitive_read, rc_write);
    let penalty_points: u32 = penalties.iter().map(|p| p.points).sum();
    let score = (weighted as u32).saturating_add(penalty_points).min(100);

    // The dimension table in the report carries the same numbers the score
    // was built from.
    SCORE_PARTS.with(|cell| {
        *cell.borrow_mut() = Some(ScoreParts {
            blacklist: blacklist_severity,
            whitelist: whitelist_ratio,
            anomaly: semantic_anomaly_score,
            capability: dangerous_capability_score,
            covered,
            total,
        })
    });

    (
        score,
        blacklist_hits,
        penalties,
        std::mem::take(&mut anomaly_names),
    )
}

thread_local! {
    /// The last score's dimension values, so the report can show them without
    /// scoring twice.
    static SCORE_PARTS: std::cell::RefCell<Option<ScoreParts>> = const { std::cell::RefCell::new(None) };
}

#[derive(Debug, Clone, Copy)]
struct ScoreParts {
    blacklist: f32,
    whitelist: f32,
    anomaly: f32,
    capability: f32,
    covered: usize,
    total: usize,
}

/// Structured report (S4): level, disposition, dimensions, hits, penalties,
/// coverage, anomalies, recommendation and the syntax result. No execution
/// result of any kind.
pub fn generate_risk_report(cmd_type: &str, code: &str, request_id: &str) -> RiskAssessmentReport {
    // Step 1: the gate. An invalid script is refused and never rated.
    let syntax_check = analyze(code, cmd_type).0;
    if syntax_check.status == "failed" {
        return RiskAssessmentReport {
            request_id: request_id.to_string(),
            risk_level: "REJECTED".to_string(),
            risk_score: 0,
            disposition: "Invalid syntax, refuse to rate".to_string(),
            dimension_scores: DimensionScores {
                blacklist_severity: 0.0,
                whitelist_coverage: 0.0,
                semantic_anomaly: 0.0,
                dangerous_capability: 0.0,
            },
            blacklist_hits: vec![],
            penalty_items: vec![],
            whitelist_coverage: WhitelistCoverage {
                covered: 0,
                total: 0,
                ratio: 0.0,
            },
            semantic_anomalies: vec![],
            recommendation: "Fix syntax errors and resubmit".to_string(),
            syntax_check,
            timestamp: chrono::Utc::now().to_rfc3339(),
        };
    }

    // Step 2: score on the tree.
    let (score, blacklist_hits, penalty_items, semantic_anomalies) =
        calculate_risk_score(cmd_type, code);

    // Step 3: level
    let risk_level = score_to_risk_level(score);

    // Step 4: disposition
    let disposition = if score >= REJECT_THRESHOLD {
        "Force reject suggestion (score exceeds rejection threshold)".to_string()
    } else {
        risk_level.disposition().to_string()
    };

    // Step 5: recommendation
    let recommendation = if score >= REJECT_THRESHOLD {
        format!(
            "Reject execution: score {} ≥ reject threshold {}",
            score, REJECT_THRESHOLD
        )
    } else if risk_level.requires_human_review() {
        format!(
            "Route to manual approval flow: {}",
            risk_level.description()
        )
    } else if risk_level.requires_llm_confirmation() {
        format!(
            "LLM warning and confirm execution: {}",
            risk_level.description()
        )
    } else {
        format!("Recommend to allow: {}", risk_level.description())
    };

    let parts = SCORE_PARTS.with(|cell| *cell.borrow());
    let (covered, total) = parts.map(|p| (p.covered, p.total)).unwrap_or((0, 0));

    RiskAssessmentReport {
        request_id: request_id.to_string(),
        risk_level: format!("{:?}", risk_level),
        risk_score: score,
        disposition,
        dimension_scores: DimensionScores {
            blacklist_severity: parts.map(|p| p.blacklist).unwrap_or(0.0),
            whitelist_coverage: parts.map(|p| p.whitelist).unwrap_or(1.0),
            semantic_anomaly: parts.map(|p| p.anomaly).unwrap_or(0.0),
            dangerous_capability: parts.map(|p| p.capability).unwrap_or(0.0),
        },
        blacklist_hits,
        penalty_items,
        whitelist_coverage: WhitelistCoverage {
            covered,
            total,
            ratio: parts.map(|p| p.whitelist).unwrap_or(1.0),
        },
        semantic_anomalies,
        recommendation,
        syntax_check,
        timestamp: chrono::Utc::now().to_rfc3339(),
    }
}
