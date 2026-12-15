//! pwsh parser front end: run PowerShell's own parser in a child process and
//! lower its result to the normalized tree.
//!
//! Why a child process: PowerShell's `System.Management.Automation.Language`
//! parser is the only correct one for PowerShell, and it lives inside a
//! PowerShell runtime. Starting one costs roughly 200-300 ms per script, which
//! is small next to running the script itself.

use super::ast::{Arg, ArgKind, Node, NodeKind};
use super::bash_parser::ParseError;

/// What the child process prints as JSON.
#[derive(serde::Deserialize)]
struct PwshOut {
    errors: Vec<PwshErr>,
    nodes: Vec<PwshNode>,
}

#[derive(serde::Deserialize)]
struct PwshErr {
    line: usize,
    col: usize,
    #[serde(rename = "type")]
    error_type: String,
    message: String,
    #[serde(default)]
    expected: String,
}

#[derive(serde::Deserialize)]
struct PwshNode {
    kind: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    text: String,
    start: usize,
    end: usize,
    #[serde(default)]
    args: Vec<PwshArg>,
    #[serde(default)]
    children: Vec<PwshNode>,
}

#[derive(serde::Deserialize)]
struct PwshArg {
    kind: String,
    text: String,
    start: usize,
    end: usize,
}

/// Parse a PowerShell script. Returns the normalized tree, the parse errors,
/// and whether the parser itself could be run (false = fall back).
pub(super) fn parse(src: &str) -> Option<(Node, Vec<ParseError>)> {
    let script = include_str!("pwsh_parse.ps1");
    // The script is passed on stdin, base64-encoded, so that a script carrying
    // quotes, NULs or an odd number of braces cannot alter the call.
    use std::io::Write as _;
    let b64 = base64_encode(src.as_bytes());
    let mut cmd = std::process::Command::new("pwsh");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    // The app is a windowed process without a console, so a console
    // child would open a console window of its own for a moment.
    let mut child = no_window(&mut cmd)
        .spawn()
        .ok()?;
    child.stdin.take()?.write_all(b64.as_bytes()).ok()?;
    let out = child.wait_with_output().ok()?;
    if !out.status.success() {
        return None;
    }
    let decoded: PwshOut = serde_json::from_slice(&out.stdout).ok()?;
    let errors = decoded
        .errors
        .iter()
        .map(|e| {
            let offset = offset_of(src, e.line, e.col);
            ParseError {
                span: offset..offset + 1,
                error_type: static_error_type(&e.error_type),
                message: e.message.clone(),
                expected: static_expected(&e.expected),
            }
        })
        .collect();
    let root = lower(&decoded.nodes, src);
    Some((root, errors))
}

/// The type strings `pwsh_parse.ps1` emits, kept as the fixed strings the
/// gate reports without leaking one per parse. The script already lowers
/// PowerShell's own error ids to this vocabulary; an unknown one is a token
/// error, which is the safe default.
fn static_error_type(s: &str) -> &'static str {
    match s {
        "unexpected_eof" => "unexpected_eof",
        "unclosed_quote" => "unclosed_quote",
        _ => "unexpected_token",
    }
}

/// What the parser wanted, kept to a small closed vocabulary so nothing is
/// leaked per parse. The script already reduces it to `}`, `)`, `]` or a
/// phrase; the suggestion only needs the kind of thing that was expected.
fn static_expected(s: &str) -> &'static str {
    match s.trim() {
        "}" => "a closing brace (})",
        ")" => "a closing parenthesis",
        "]" => "a closing bracket",
        _ => "a valid statement",
    }
}

/// `CREATE_NO_WINDOW`: start the child without a console window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
fn no_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(CREATE_NO_WINDOW)
}

#[cfg(not(windows))]
fn no_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    cmd
}

fn lower(nodes: &[PwshNode], src: &str) -> Node {
    let mut root = Node::new(NodeKind::List, "", 0..src.len());
    for n in nodes {
        root.children.push(lower_node(n));
    }
    root
}

fn lower_node(n: &PwshNode) -> Node {
    let kind = match n.kind.as_str() {
        "Command" => NodeKind::Command,
        "Pipeline" => NodeKind::Pipeline,
        "Redirect" => NodeKind::Redirect,
        "DynamicExec" => NodeKind::DynamicExec,
        _ => NodeKind::Compound,
    };
    let name = n.name.to_lowercase();
    let mut node = Node::new(kind, name.clone(), n.start..n.end);
    node.raw = n.text.clone();
    // The bash parser stores the command name as `args[0]` (argv layout), and
    // every consumer of the tree - `literal_paths`, `path_flags`,
    // `interp_payload`, `strip_wrappers` - skips it on that assumption. The
    // PowerShell front end emits operands only, so lower it to the same
    // layout; otherwise each pwsh path operand is dropped as "the command
    // name" and `Get-Content ~\.aws\credentials` scores 0.
    let mut args = Vec::with_capacity(n.args.len() + 1);
    if kind == NodeKind::Command && !name.is_empty() {
        args.push(Arg { kind: ArgKind::Literal, text: name.clone(), span: n.start..n.start });
    }
    args.extend(n
        .args
        .iter()
        .map(|a| Arg {
            kind: match a.kind.as_str() {
                "String" => ArgKind::String,
                "Var" => ArgKind::Var,
                "Subst" => ArgKind::Subst,
                "SubCommand" => ArgKind::SubCommand,
                _ => ArgKind::Literal,
            },
            text: a.text.clone(),
            span: a.start..a.end,
        }));
    node.args = args;
    node.children = n.children.iter().map(lower_node).collect();
    node
}

/// A byte offset for a 1-based line/column pair.
fn offset_of(src: &str, line: usize, col: usize) -> usize {
    let mut cur_line = 1usize;
    let mut line_start = 0usize;
    for (i, ch) in src.char_indices() {
        if cur_line == line {
            break;
        }
        if ch == '\n' {
            cur_line += 1;
            line_start = i + 1;
        }
    }
    if col > 1 {
        return line_start
            + src[line_start..]
                .char_indices()
                .nth(col - 2)
                .map(|(i, c)| i + c.len_utf8())
                .unwrap_or(0);
    }
    line_start
}

/// Error types and `expected` strings are data from another process; keep them
/// alive for the report without copying on every use.
fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { TABLE[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[n as usize & 63] as char } else { '=' });
    }
    out
}
