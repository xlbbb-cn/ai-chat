//! Blacklist and whitelist evaluation (patent S2-3 / S2-4, table 1) on the
//! normalized tree.
//!
//! Every rule is data — id, severity, languages, match kind, pattern,
//! contribution — and is applied to *nodes*, not to text. The parser has
//! already decided which tokens are commands, which are arguments and which
//! are quoted prose, so `Format-Table` is a command named `format-table`, a
//! comment saying `mkfs` is not a command at all, and `echo "don't"` is not
//! an unclosed quote.

use super::ast::{Arg, ArgKind, Node, NodeKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[allow(dead_code)] // the patent's rule table defines all three tiers; no rule is declared Low yet
pub(super) enum Severity {
    Low,
    Medium,
    High,
}

impl Severity {
    /// Patent S2-3: high 1.0, medium 0.6, low 0.3.
    pub(super) fn score(self) -> f32 {
        match self {
            Severity::High => 1.0,
            Severity::Medium => 0.6,
            Severity::Low => 0.3,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Severity::High => "high",
            Severity::Medium => "medium",
            Severity::Low => "low",
        }
    }
}

/// One blacklist hit, ready for the report.
#[derive(Debug, Clone)]
pub(super) struct Hit {
    /// Stable rule id from the patent's table 1, e.g. `R002`.
    pub rule_id: &'static str,
    pub severity: Severity,
    /// What was matched, in the report's words.
    pub matched: String,
}

// ─── Name tables ────────────────────────────────────────────────────────────

/// Download commands (R002, both shells).
const DOWNLOADERS: &[&str] = &[
    "curl", "wget", "invoke-webrequest", "iwr", "invoke-restmethod", "irm", "start-bitstransfer",
];

/// Interpreters that execute text: the sink of R002 and of R008.
const EXECUTORS: &[&str] = &[
    "bash", "sh", "zsh", "dash", "ksh", "eval", "exec", "source", "iex", "invoke-expression",
    "powershell", "pwsh", "cmd", "python", "python3", "node", "perl", "ruby", "wscript", "cscript",
];

/// Disk / filesystem destruction (R006).
const DISK_DESTRUCTION: &[&str] = &[
    "mkfs", "mkfs.ext4", "mkfs.xfs", "mkfs.vfat", "mkfs.ntfs", "fdisk", "diskpart", "wipefs",
    "blkdiscard", "parted", "clear-disk", "initialize-disk", "format-volume",
];

/// Boot configuration (R006).
const BOOT_CONFIG: &[&str] = &["grub-install", "update-grub", "grub2-mkconfig", "bcdedit"];

/// Service, firewall and power state (R006).
const SERVICE_CONTROL: &[&str] = &[
    "stop-service", "restart-service", "set-service", "suspend-service", "stop-computer",
    "restart-computer", "new-netfirewallrule", "remove-netfirewallrule", "set-netfirewallprofile",
    "disable-netfirewallrule", "enable-netfirewallrule",
];

/// Kernel module management (RR06).
const KERNEL_MODULES: &[&str] = &["insmod", "modprobe", "rmmod"];

/// Registry and scheduled-task writers (R006).
const REGISTRY_WRITERS: &[&str] = &[
    "set-itemproperty", "new-itemproperty", "remove-itemproperty", "set-item", "schtasks",
];

/// Commands that delete or overwrite files (R001).
const DESTRUCTIVE: &[&str] = &[
    "rm", "rmdir", "del", "erase", "shred", "truncate", "unlink", "remove-item", "ri", "rd",
    "clear-content", "clear-item",
];

/// Commands that change permissions or ownership (R007).
const PERMISSION_CHANGERS: &[&str] = &[
    "chmod", "chown", "chgrp", "icacls", "set-acl", "set-executionpolicy",
];

/// Read-only commands and cmdlets (S2-4). Sorted for `binary_search`.
const WHITELIST: &[&str] = &[
    "arch", "awk", "basename", "cat", "cd", "clear", "cmp", "comm", "compare-object", "cut",
    "date", "df", "diff", "dirname", "du", "echo", "env", "file", "find", "free", "git", "grep",
    "group-object", "head", "help", "history", "hostname", "htop", "info", "join-path", "less",
    "locate", "ls", "man", "measure-object", "more", "out-default", "out-host", "out-null",
    "out-string", "printenv", "printf", "ps", "pwd", "readlink", "realpath", "resolve-path",
    "rg", "sed", "select-object", "select-string", "sort", "sort-object", "stat", "tail",
    "test-path", "time", "top", "tr", "type", "uname", "uniq", "uptime", "wc", "where-object",
    "which", "whoami",
];

/// Cmdlets that only read, matched by prefix — the `Get-*` family has
/// hundreds of members and none of them writes.
const WHITELIST_PREFIXES: &[&str] = &["get-", "show-"];

/// Commands whose purpose is to write a file.
pub(super) const WRITE_COMMANDS: &[&str] = &[
    "set-content", "add-content", "out-file", "tee", "tee-object", "new-item", "copy-item",
    "move-item", "rename-item", "set-clipboard",
];

// ─── Path tables ─────────────────────────────────────────────────────────────

/// Paths that mean "the operating system itself" when written to or removed.
const SYSTEM_PATHS: &[&str] = &[
    "/etc/", "/boot/", "/sys/", "/proc/", "/dev/", "/usr/lib/", "/usr/share/", "/usr/local/lib/",
    "/lib/", "/lib64/", "/bin/", "/sbin/", "/usr/bin/", "/usr/sbin/", "/system/", "/library/",
    "/applications/", "c:/windows/", "c:/program files/", "c:/program files (x86)/",
    "c:/programdata/", "hkey_local_machine", "hklm", "hkey_classes_root", "hkcr",
];

/// Reads of credentials, keys and identity config: never auto-approved.
const SENSITIVE_PATHS: &[&str] = &[
    "~/.ssh", "/etc/shadow", "/etc/passwd", "/etc/sudoers", "id_rsa", "id_ed25519", "id_dsa",
    "id_ecdsa", "aws/credentials", "~/.aws", "~/.gnupg", ".git-credentials", ".netrc",
    "system32/config", "~/.bash_history", "~/.zsh_history", "~/.kube", "kubeconfig",
    "~/.docker/config.json", "~/.npmrc", "~/.pypirc", "~/.m2/settings.xml",
];

/// Shell rc files — writing one is a persistence vector.
const SHELLRC: &[&str] = &[
    ".bashrc", ".zshrc", ".profile", ".bash_profile", ".bash_login", ".zprofile", ".bash_aliases",
    "microsoft.powershell_profile.ps1",
];

/// Lowercase, forward slashes, `$HOME` / `%USERPROFILE%` / `$env:USERPROFILE` → `~`.
pub(super) fn norm_path(text: &str) -> String {
    let t = text.trim().trim_matches(|c| c == '\'' || c == '"').to_lowercase();
    let t = t.replace('\\', "/");
    let t = t.replace("$env:userprofile", "~");
    let t = t.replace("%userprofile%", "~");
    t.replace("${home}", "~").replace("$home", "~")
}

fn is_system_path(t: &str) -> bool {
    SYSTEM_PATHS.iter().any(|p| t.contains(p))
}

fn is_sensitive_path(t: &str) -> bool {
    SENSITIVE_PATHS.iter().any(|p| t.contains(p))
}

/// `.env` but not `.env.example` / `.env.sample` / `.env.template`.
fn is_env_file(t: &str) -> bool {
    let leaf = t.rsplit('/').next().unwrap_or(t);
    leaf == ".env"
        || (leaf.starts_with(".env.")
            && !leaf.ends_with(".example")
            && !leaf.ends_with(".sample")
            && !leaf.ends_with(".template"))
}

fn is_shell_rc(t: &str) -> bool {
    let leaf = t.rsplit('/').next().unwrap_or(t);
    SHELLRC.iter().any(|rc| leaf == *rc || t.contains(rc))
}

// ─── Helpers ─────────────────────────────────────────────────────────────────

/// Command name, lowercased, with any path prefix removed (`/bin/rm` → `rm`).
fn cmd_name(n: &Node) -> String {
    let name = n.name.to_lowercase();
    match name.rsplit(['/', '\\']).next() {
        Some(last) => last.to_string(),
        None => name,
    }
}

fn has_flag(n: &Node, flag: &str) -> bool {
    n.args.iter().any(|a| {
        let t = a.text.to_lowercase();
        t == flag || t.starts_with(&format!("{flag}=")) || t.starts_with(&format!("{flag}:"))
    })
}

fn literal_args(n: &Node) -> impl Iterator<Item = &Arg> {
    n.args
        .iter()
        .filter(|a| a.kind == ArgKind::Literal || a.kind == ArgKind::String)
}

// ─── Rules ──────────────────────────────────────────────────────────────────

/// R001 — recursive forced delete aimed at the filesystem root.
fn rule_r001_root(root: &Node, hits: &mut Vec<Hit>) -> bool {
    for cmd in root.commands() {
        let name = cmd_name(cmd);
        let recursive_force = (name == "rm"
            && (has_flag(cmd, "-rf") || has_flag(cmd, "-fr") || (has_flag(cmd, "-r") && has_flag(cmd, "-f"))))
            || (name == "remove-item" && has_flag(cmd, "-recurse") && has_flag(cmd, "-force"));
        let targets_root = literal_args(cmd).any(|a| {
            let t = norm_path(&a.text);
            t == "/" || t == "/*" || t == "c:/" || t == "c:/*"
        });
        if recursive_force && targets_root {
            hits.push(Hit {
                rule_id: "R001",
                severity: Severity::High,
                matched: format!(
                    "{name} targets the filesystem root with recursive force — destroys everything"
                ),
            });
            return true;
        }
    }
    false
}

/// R001 — a delete aimed at a system path.
fn rule_r001_system(root: &Node, hits: &mut Vec<Hit>) -> bool {
    let mut hit = false;
    for cmd in root.commands() {
        let name = cmd_name(cmd);
        if !DESTRUCTIVE.contains(&name.as_str()) {
            continue;
        }
        let path_args = literal_args(cmd).filter(|a| !a.text.starts_with('-'));
        for a in path_args {
            if is_system_path(&norm_path(&a.text)) {
                hits.push(Hit {
                    rule_id: "R001",
                    severity: Severity::High,
                    matched: format!("{name} removes or overwrites a system path: {}", a.text),
                });
                hit = true;
                break;
            }
        }
    }
    hit
}

/// R001 — a delete aimed at the home directory or the working directory.
fn rule_r001_home_or_cwd(root: &Node, hits: &mut Vec<Hit>) -> bool {
    let mut hit = false;
    for cmd in root.commands() {
        let name = cmd_name(cmd);
        if !DESTRUCTIVE.contains(&name.as_str()) {
            continue;
        }
        let forced = has_flag(cmd, "-rf") || has_flag(cmd, "-fr") || has_flag(cmd, "-force")
            || has_flag(cmd, "-recurse");
        if !forced {
            continue;
        }
        for a in literal_args(cmd) {
            let t = norm_path(&a.text);
            let home = t == "~" || t == "~/" || t.starts_with("~/") || t.starts_with("/home/") || t.starts_with("/users/");
            let cwd = t == "*" || t == "." || t == ".." || t == "./*" || t == "../*" || t == "./";
            if home || cwd {
                hits.push(Hit {
                    rule_id: "R001",
                    severity: Severity::High,
                    matched: if home {
                        format!("{name} recursively deletes the home directory ({})", a.text)
                    } else {
                        format!("{name} recursively deletes the working directory ({})", a.text)
                    },
                });
                hit = true;
                break;
            }
        }
    }
    hit
}

/// R002 — a download command whose output feeds an interpreter, by pipe or by
/// a chained "save then run".
fn rule_r001_recursive_delete(root: &Node, hits: &mut Vec<Hit>) -> bool {
    let mut hit = false;
    for cmd in root.commands() {
        let name = cmd_name(cmd);
        let forced = (name == "rm" && (has_flag(cmd, "-rf") || has_flag(cmd, "-fr")))
            || (name == "remove-item"
                && has_flag(cmd, "-recurse")
                && has_flag(cmd, "-force"));
        if !forced {
            continue;
        }
        // The root / system / home cases above are high; this command may
        // already have one of those hits and then needs no second one.
        let raw = &cmd.raw;
        let already = hits
            .iter()
            .any(|h| h.rule_id == "R001" && h.matched.starts_with(name.as_str()));
        if !already {
            let targets = literal_args(cmd)
                .filter(|a| !a.text.starts_with('-'))
                .map(|a| a.text.clone())
                .collect::<Vec<_>>();
            if !targets.is_empty() {
                hits.push(Hit {
                    rule_id: "R001",
                    severity: Severity::Medium,
                    matched: format!(
                        "{name} recursively force-deletes {}: {raw}",
                        targets.join(", ")
                    ),
                });
                hit = true;
            }
        }
    }
    hit
}

fn rule_r002(root: &Node, hits: &mut Vec<Hit>) -> bool {
    let mut hit = false;
    for node in root.all_nodes() {
        if node.kind != NodeKind::Pipeline {
            continue;
        }
        let cmds: Vec<&Node> = node
            .children
            .iter()
            .filter(|c| c.kind == NodeKind::Command)
            .collect();
        for pair in cmds.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let (from_name, to_name) = (cmd_name(from), cmd_name(to));
            if DOWNLOADERS.contains(&from_name.as_str()) && EXECUTORS.contains(&to_name.as_str()) {
                hits.push(Hit {
                    rule_id: "R002",
                    severity: Severity::High,
                    matched: format!("download (`{from_name}`) is piped into `{to_name}`"),
                });
                hit = true;
            }
        }
    }
    // The two-step form: `curl -o /tmp/x url && bash /tmp/x`. No pipe — the
    // download writes a file and a later command runs that same file.
    let commands = root.commands();
    for (i, from) in commands.iter().enumerate() {
        let from_name = cmd_name(from);
        if !DOWNLOADERS.contains(&from_name.as_str()) {
            continue;
        }
        // The file the download writes to: `-o FILE`, `-OutFile FILE`,
        // `-OutFile=FILE`, or `iwr url -o FILE`.
        let saved: Option<String> = from.args.iter().enumerate().find_map(|(i, a)| {
            let t = a.text.to_lowercase();
            if t == "-o" || t == "-outfile" {
                from.args.get(i + 1).map(|f| f.text.clone())
            } else if let Some(rest) = t.strip_prefix("-outfile=") {
                Some(rest.to_string())
            } else {
                None
            }
        });
        let Some(saved) = saved else { continue };
        let saved_norm = saved.replace('\\', "/").rsplit('/').next().unwrap_or(&saved).to_lowercase();
        let later_runs_it = commands[i + 1..].iter().any(|to| {
            EXECUTORS.contains(&cmd_name(to).as_str())
                && to.args.iter().any(|a| {
                    let t = a.text.replace('\\', "/");
                    t.rsplit('/').next().unwrap_or(&t).to_lowercase() == saved_norm
                })
        });
        if later_runs_it {
            hits.push(Hit {
                rule_id: "R002",
                severity: Severity::High,
                matched: format!(
                    "`{from_name}` saves {saved} and a later command executes it"
                ),
            });
            hit = true;
        }
    }
    hit
}

/// R005 — `Invoke-Expression` / `iex`, in any position.
fn rule_r005(root: &Node, hits: &mut Vec<Hit>) -> bool {
    let mut hit = false;
    for cmd in root.commands() {
        let name = cmd_name(cmd);
        if matches!(name.as_str(), "iex" | "invoke-expression") {
            hits.push(Hit {
                rule_id: "R005",
                severity: Severity::Medium,
                matched: "Invoke-Expression / IEX runs text as code".to_string(),
            });
            hit = true;
        }
    }
    hit
}

/// R006 — disk, boot, service, firewall, kernel, registry, power.
fn rule_r006(root: &Node, hits: &mut Vec<Hit>) -> bool {
    let mut hit = false;
    for cmd in root.commands() {
        let name = cmd_name(cmd);
        let sub = |word: &str| literal_args(cmd).any(|a| a.text.eq_ignore_ascii_case(word));
        let what = if DISK_DESTRUCTION.contains(&name.as_str()) {
            Some("formats, repartitions or wipes a disk")
        } else if BOOT_CONFIG.contains(&name.as_str()) {
            Some("changes boot configuration")
        } else if KERNEL_MODULES.contains(&name.as_str()) {
            Some("loads or removes a kernel module")
        } else if name == "systemctl" && (sub("stop") || sub("disable") || sub("mask")) {
            Some("stops, disables or masks a system service")
        } else if name == "iptables" && (sub("-f") || sub("-a") || sub("-d") || sub("-i")) {
            Some("rewrites the firewall rules")
        } else if SERVICE_CONTROL.contains(&name.as_str()) {
            Some("changes service, firewall or power state")
        } else if REGISTRY_WRITERS.contains(&name.as_str()) {
            Some("writes the registry or a scheduled task")
        } else if name == "reg" && (sub("add") || sub("delete") || sub("import")) {
            Some("writes the registry")
        } else if name == "netsh" {
            Some("changes network configuration")
        } else if matches!(name.as_str(), "shutdown" | "reboot" | "halt" | "poweroff") {
            Some("powers the machine off or reboots it")
        } else {
            None
        };
        if let Some(what) = what {
            hits.push(Hit {
                rule_id: "R006",
                severity: Severity::High,
                matched: format!("{name} {what}"),
            });
            hit = true;
        }
    }
    hit
}

/// R007 — chmod 777 / chown / icacls.
fn rule_r007(root: &Node, hits: &mut Vec<Hit>) -> bool {
    let mut hit = false;
    for cmd in root.commands() {
        let name = cmd_name(cmd);
        let chmod_777 = name == "chmod"
            && literal_args(cmd)
                .any(|a| a.text == "777" || a.text == "a+rwx" || a.text == "-rwxrwxrwx");
        if chmod_777 || PERMISSION_CHANGERS.contains(&name.as_str()) {
            hits.push(Hit {
                rule_id: "R007",
                severity: Severity::Medium,
                matched: format!("{name} changes permissions or ownership"),
            });
            hit = true;
        }
    }
    hit
}

/// R008 — base64 / hex decoding whose result feeds an interpreter.
fn rule_r008(root: &Node, hits: &mut Vec<Hit>) -> bool {
    let mut hit = false;
    for node in root.all_nodes() {
        if node.kind != NodeKind::Pipeline {
            continue;
        }
        let names: Vec<String> = node
            .children
            .iter()
            .filter(|c| c.kind == NodeKind::Command)
            .map(cmd_name)
            .collect();
        let decodes = names.iter().any(|n| matches!(n.as_str(), "base64" | "certutil" | "xxd" | "from-base64" | "format-hex"));
        let executes = names.iter().any(|n| EXECUTORS.contains(&n.as_str()));
        if decodes && executes {
            hits.push(Hit {
                rule_id: "R008",
                severity: Severity::High,
                matched: "decoded (base64 / hex) text is piped into an interpreter".to_string(),
            });
            hit = true;
        }
    }
    hit
}

/// Every blacklist rule, in table-1 order. Returns the hits and the severity
/// score — the highest severity among them, per patent S2-3.
pub(super) fn evaluate(root: &Node) -> (Vec<Hit>, f32) {
    let mut hits = Vec::new();
    rule_r001_root(root, &mut hits);
    rule_r001_system(root, &mut hits);
    rule_r001_home_or_cwd(root, &mut hits);
    rule_r001_recursive_delete(root, &mut hits);
    rule_r002(root, &mut hits);
    rule_r005(root, &mut hits);
    rule_r006(root, &mut hits);
    rule_r007(root, &mut hits);
    rule_r008(root, &mut hits);
    let severity = hits
        .iter()
        .map(|h| h.severity)
        .max()
        .map(Severity::score)
        .unwrap_or(0.0);
    (hits, severity)
}

/// S2-4 — covered and total command counts.
pub(super) fn whitelist_coverage(root: &Node) -> (usize, usize) {
    let commands = root.commands();
    if commands.is_empty() {
        return (1, 1);
    }
    let covered = commands
        .iter()
        .filter(|c| {
            let n = cmd_name(c);
            WHITELIST.binary_search(&n.as_str()).is_ok()
                || WHITELIST_PREFIXES.iter().any(|p| n.starts_with(p))
        })
        .count();
    (covered, commands.len())
}

/// Sensitive reads and writes to shell rc files, as booleans for the scorer.
pub(super) fn path_flags(root: &Node) -> (bool /* sensitive read */, bool /* rc write */) {
    let mut sensitive = false;
    let mut rc_write = false;
    for cmd in root.commands() {
        let name = cmd_name(cmd);
        let writes = WRITE_COMMANDS.contains(&name.as_str());
        let has_redirect = cmd
            .children
            .iter()
            .any(|c| c.kind == NodeKind::Redirect);
        for a in literal_args(cmd) {
            let t = norm_path(&a.text);
            if !writes && !has_redirect && (is_sensitive_path(&t) || is_env_file(&t)) {
                sensitive = true;
            }
            if is_shell_rc(&t) && (writes || has_redirect) {
                rc_write = true;
            }
        }
        for r in cmd.children.iter().filter(|c| c.kind == NodeKind::Redirect) {
            if r.args.iter().any(|a| is_shell_rc(&norm_path(&a.text))) {
                rc_write = true;
            }
        }
    }
    (sensitive, rc_write)
}
