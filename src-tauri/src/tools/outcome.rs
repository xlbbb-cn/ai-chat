// What one tool call produced, in the shape the transcript row shows.
//
// The complete result never leaves the turn: it is the model's context (up to
// 8000 characters, see `truncate_tool_output`) and a transcript row must not
// carry it. What a reader gets instead is a handful of numbers plus a clipped
// head — how many lines came back, which range was read, the exit code, and the
// line that says why a call failed.
//
// `measure` is the one place a result becomes those numbers. Every tool goes
// through it, so a tool added tomorrow shows its line count, its duration and
// its error without any UI work; the per-tool `match` below only adds what the
// generic rules cannot guess (a read range, a search hit count, a patch's
// `+n −m`).

use serde::Serialize;
use serde_json::Value;

use super::result::ToolResult;

/// Head of the result kept for the expandable output block.
const PREVIEW_LINES: usize = 12;
const PREVIEW_CHARS: usize = 800;

/// What the inspector panel keeps for one call: the call's arguments as JSON
/// (clipped) and a longer head of the result than the row's expander shows.
/// Recorded whatever the interaction-recording switch says — the inspector is
/// the one place a call's input and output are read from, and without them it
/// has nothing to show; both are capped so a row cannot grow without bound.
const INPUT_CHARS: usize = 2000;
const OUTPUT_CHARS: usize = 4000;

/// Ceiling for the file text the inspector shows as the call's content — what
/// a `read` returned, what a `write` wrote, the patch a `patch` applied, the
/// diff a `diff` produced. The same 8000-character budget `truncate_tool_output`
/// gives the model, so the panel shows as much of the file as the turn could.
const CONTENT_CHARS: usize = 8000;

/// The failure line is one row of the transcript, cut with an ellipsis; the
/// full text is in the preview behind the expander.
const ERROR_CHARS: usize = 200;

/// Longest label the transcript keeps on one line.
const LABEL_CHARS: usize = 120;

/// Longest tail kept as the row's one line of result text.
const LAST_LINE_CHARS: usize = 200;

/// Structured outcome of one tool call, serialized into the `tool-call` event
/// under `outcome` and stored on the entry as `outcome`.
///
/// Every field is optional except the tool name and the duration, so a reader
/// can tell "no value" from "zero" — a `0` is never rendered for something the
/// tool did not report.
#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct ToolOutcome {
    /// Raw tool name (`run_shell`, `file_actions`), for the UI to label the row.
    pub tool: String,
    /// First line of a failure, clipped. Present only when the call failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Last line of the result, clipped: the one line of output a row shows.
    /// Absent when the result was empty; the head stays behind the expander.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_line: Option<String>,
    /// Process exit code (`run_shell`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// First line `file_actions read` actually returned (1-based).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_from: Option<u64>,
    /// Last line `file_actions read` actually returned (1-based, inclusive).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_to: Option<u64>,
    /// Lines in the result body.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<u64>,
    /// Bytes in the result body (the written content, for a `write`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// The result was clipped by `truncate_tool_output` before the model saw it.
    #[serde(skip_serializing_if = "is_false")]
    pub truncated: bool,
    /// Search hits and the number of distinct files they came from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matches: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<u64>,
    /// Lines a patch / diff added and removed (`+n −m`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed: Option<u64>,
    /// Wall-clock time the call took; 0 when it was never timed.
    pub duration_ms: u64,
    /// Head of the result (≤ 12 lines / 800 chars), for the expander.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    /// The arguments the call was made with, as JSON, clipped to
    /// [`INPUT_CHARS`]: the inspector panel's input. Absent for a call that
    /// was made with no arguments at all.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    /// Head of the result for the inspector panel (≤ [`OUTPUT_CHARS`] chars):
    /// longer than `preview`, still never the whole result.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// The file text a `file_actions` call carried — the text a `read`
    /// returned, what a `write` wrote, the patch a `patch` applied, the diff
    /// a `diff` produced — clipped to [`CONTENT_CHARS`]. The inspector shows
    /// it directly as the call's content, not as a JSON-escaped argument;
    /// every other tool leaves it absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Measure one finished call. Pure: no IO, no clock.
///
/// Everything that used to be read back out of the text — the exit code from
/// its `Exit code: N` trailer, the clipped flag from the marker
/// `truncate_tool_output` writes, the verdict from the first word — is a field
/// on `ToolResult` now, so a tool whose output happens to start with "Error" is
/// still a successful call.
pub(crate) fn measure(
    tool: &str,
    args: &Value,
    result: &ToolResult,
    duration_ms: u64,
) -> ToolOutcome {
    let action = args["action"].as_str().unwrap_or("");
    let mut outcome = ToolOutcome {
        tool: tool.to_string(),
        lines: Some(result.text.lines().count() as u64),
        bytes: Some(result.text.len() as u64),
        truncated: result.truncated,
        duration_ms,
        preview: preview_of(&result.text),
        last_line: last_line_of(&result.text),
        input: input_of(tool, action, args),
        output: output_of(&result.text),
        ..ToolOutcome::default()
    };

    // A process that exited non-zero failed even though its text does not start
    // with "Error"; the handler reports the status, it is not read off the tail.
    outcome.exit_code = result.exit_code;
    let process_failed = outcome.exit_code.is_some_and(|code| code != 0);
    if result.is_error || process_failed {
        outcome.error = Some(error_excerpt(&result.text));
    }

    // Per-tool fields the generic rules cannot read off the text.
    match (tool, action) {
        ("file_actions", "read") => {
            // A ranged read returns exactly the lines it read, joined without a
            // trailing newline, so the count is the range's length. A whole-file
            // read starts at line 1.
            let from = args["start_line"].as_u64().unwrap_or(1);
            outcome.line_from = Some(from);
            outcome.line_to = Some(from + outcome.lines.unwrap_or(1).saturating_sub(1));
            // The result *is* the file text: the inspector shows it as the
            // call's content, and `output` would only repeat its head.
            if outcome.error.is_none() {
                outcome.content = content_of(&result.text);
                outcome.output = None;
            }
        }
        ("file_actions", "search") => {
            let (matches, files) = count_search_rows(&result.text);
            outcome.matches = Some(matches);
            outcome.files = Some(files);
        }
        ("file_actions", "write") => {
            // What was written is the interesting size, not the one-line
            // "Successfully wrote to …" that came back.
            outcome.bytes = args["content"].as_str().map(|text| text.len() as u64);
            outcome.lines = None;
            outcome.content = args["content"].as_str().and_then(content_of);
        }
        ("file_actions", "patch") => {
            // A patch defines its own size; counting the result ("Successfully
            // patched …") would say one line.
            let patch = patch_text(args);
            let (added, removed) = count_patch_lines(&patch);
            outcome.added = Some(added);
            outcome.removed = Some(removed);
            outcome.content = content_of(&patch);
        }
        ("file_actions", "diff") => {
            let (added, removed) = count_patch_lines(&result.text);
            outcome.added = Some(added);
            outcome.removed = Some(removed);
            if outcome.error.is_none() {
                outcome.content = content_of(&result.text);
                outcome.output = None;
            }
        }
        _ => {}
    }

    // A failure explains itself with its error line, not with a metric that
    // counts the error message.
    if outcome.error.is_some() {
        outcome.lines = None;
        outcome.line_from = None;
        outcome.line_to = None;
        outcome.matches = None;
        outcome.files = None;
        outcome.added = None;
        outcome.removed = None;
    }
    outcome
}

/// The outcome as it goes to the transcript row.
///
/// The preview is the head of the *result*, and a transcript row is written to
/// `history` — so with interaction recording off the row keeps its numbers, its
/// duration and the line that explains a failure, but no excerpt of what came
/// back. The inspector's `input` / `output` / `content` are **not** behind that
/// switch: they are the panel's only data, capped at [`INPUT_CHARS`] /
/// [`OUTPUT_CHARS`] / [`CONTENT_CHARS`], and the switch is off by default, so
/// gating them would ship a panel that always says "not recorded". `measure`
/// itself stays pure; only this hand-off consults the switch.
pub(crate) fn for_transcript(mut outcome: ToolOutcome) -> ToolOutcome {
    if !crate::db::log_interactions() {
        outcome.preview = None;
        outcome.last_line = None;
    }
    outcome
}

/// One-line label for a call that is about to run.
///
/// Every call gets one, emitted when the round starts, so a tool that reports
/// no progress of its own (`memory`, `todos`, `calculator`, `timer_list`) still
/// shows *what it was asked to do* instead of appearing as a bare name when it
/// finishes. A tool with a line of its own overwrites this one a moment later,
/// so a specific verb phrase always wins over the generic digest.
pub(crate) fn call_label(name: &str, args: &Value) -> String {
    let action = args["action"].as_str().unwrap_or("");
    let path = || args["path"].as_str().unwrap_or(".");

    let detail = match (name, action) {
        ("file_actions", "read") => format!(
            "read {}{}",
            path(),
            line_range_suffix(args["start_line"].as_i64(), args["end_line"].as_i64()),
        ),
        ("file_actions", "search") => {
            let query = args["query"].as_str().unwrap_or("");
            let limit = args["max_results"]
                .as_u64()
                .map(|value| format!(" · max {value}"))
                .unwrap_or_default();
            format!("search {query:?} in {}{limit}", path())
        }
        ("file_actions", "") => path().to_string(),
        ("file_actions", other) => format!("{other} {}", path()),
        ("run_shell", _) => match args["run_type"].as_str().unwrap_or("direct") {
            "serve" => format!("serve {}", args["action"].as_str().unwrap_or("start")),
            _ => format!(
                "{}: {}",
                crate::tools::RUN_SHELL_TYPE,
                first_line(args["code"].as_str().unwrap_or(""))
            ),
        },
        ("call_subagent", _) => args["prompt"]
            .as_str()
            .map(first_line)
            .unwrap_or_else(|| "delegate".to_string()),
        ("session_activity", "send") => format!(
            "send → {}: {}",
            args["to"].as_str().unwrap_or("?"),
            first_line(args["message"].as_str().unwrap_or(""))
        ),
        // Plan mode's plan file: the label says how big the document is.
        ("plan", _) => format!(
            "{} lines",
            args["content"].as_str().map(|text| text.lines().count()).unwrap_or(0)
        ),
        (_, "") => String::new(),
        _ => args_digest(args),
    };

    let detail = sanitize(&detail);
    if detail.is_empty() {
        name.to_string()
    } else {
        format!("{name} · {detail}")
    }
}

/// ` (lines 40–80)` / ` (from line 40)` / ` (to line 80)` / `""`.
pub(crate) fn line_range_suffix(from: Option<i64>, to: Option<i64>) -> String {
    match (from, to) {
        (None, None) => String::new(),
        (Some(from), Some(to)) => format!(" (lines {from}–{to})"),
        (Some(from), None) => format!(" (from line {from})"),
        (None, Some(to)) => format!(" (to line {to})"),
    }
}

// ─── Extraction helpers ──────────────────────────────────────────────────────

/// The line that says what broke.
///
/// `format_process_output` writes stdout, then a `STDERR:` marker, then the
/// error stream, then the exit code — so for a shell failure the useful line is
/// the one *after* the marker, not the marker itself.
fn error_excerpt(result: &str) -> String {
    let lines: Vec<&str> = result
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    // stdout may come first, so the marker is looked up anywhere in the result.
    let picked = match lines.iter().position(|line| *line == "STDERR:") {
        Some(at) => lines.get(at + 1).copied().unwrap_or("STDERR:"),
        None => lines.first().copied().unwrap_or("(no output)"),
    };
    clip(picked, ERROR_CHARS)
}

/// Head of the result for the expander.
fn preview_of(result: &str) -> Option<String> {
    let text = result.trim();
    if text.is_empty() {
        return None;
    }
    let total = text.lines().count();
    let mut preview = text
        .lines()
        .take(PREVIEW_LINES)
        .collect::<Vec<_>>()
        .join("\n");
    if preview.chars().count() > PREVIEW_CHARS {
        preview = preview.chars().take(PREVIEW_CHARS).collect();
    } else if total <= PREVIEW_LINES {
        return Some(preview);
    }
    preview.push('…');
    Some(preview)
}

/// The call's arguments as one clipped JSON string, for the inspector panel.
///
/// An argument-less call (`timer_list` is called with `{}`) has nothing to
/// inspect, so the field stays absent instead of printing an empty object.
///
/// The payload a file call carries (`content` on a `write`, `patch` on a
/// `patch`) is left out: it is `content` now, shown as the text it is, and a
/// JSON-escaped copy here would both repeat it and push the rest of the
/// arguments past the clip.
fn input_of(tool: &str, action: &str, args: &Value) -> Option<String> {
    let text = match (tool, action) {
        ("file_actions", "write") => without(args, "content"),
        ("file_actions", "patch") => without(args, "patch"),
        _ => args.to_string(),
    };
    if text.is_empty() || text == "{}" || text == "null" {
        return None;
    }
    Some(clip(&text, INPUT_CHARS))
}

/// `args` with one key removed, serialized — the rest of a call whose payload
/// is kept as `content` instead.
fn without(args: &Value, key: &str) -> String {
    match args.as_object() {
        Some(object) => {
            let mut rest = object.clone();
            rest.remove(key);
            Value::Object(rest).to_string()
        }
        None => args.to_string(),
    }
}

/// File text for the inspector, clipped to [`CONTENT_CHARS`]. Empty text (a
/// `patch` call with no patch, a `read` that returned nothing) stays absent.
fn content_of(text: &str) -> Option<String> {
    let text = text.trim_end();
    if text.is_empty() {
        return None;
    }
    Some(clip(text, CONTENT_CHARS))
}

/// Head of the result for the inspector panel: a longer head than the row's
/// `preview`, still bounded, and never the whole result.
fn output_of(result: &str) -> Option<String> {
    let text = result.trim();
    if text.is_empty() {
        return None;
    }
    Some(clip(text, OUTPUT_CHARS))
}

/// Tail of the result: the last line that says something.
///
/// This is the one line of output a transcript row shows — the head is what
/// sits behind the expander, and the whole result never leaves the turn. A
/// failed process ends with `Exit code: N` after the error text, and the row
/// already carries that code as a number, so this picks the line above the
/// trailer instead of repeating it.
fn last_line_of(result: &str) -> Option<String> {
    let lines: Vec<&str> = result
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let last = lines.last()?;
    let picked = if last.starts_with("Exit code: ") {
        lines.iter().rev().nth(1).copied().unwrap_or(*last)
    } else {
        *last
    };
    Some(clip(picked, LAST_LINE_CHARS))
}

/// Rows of a search result: `path:line:text`, one hit per line, plus the
/// `STDERR:` / notes trailer that must not be counted as a hit.
fn count_search_rows(result: &str) -> (u64, u64) {
    let mut matches = 0u64;
    let mut files = std::collections::HashSet::new();
    for line in result.lines() {
        let mut parts = line.splitn(3, ':');
        let (Some(path), Some(number), Some(_text)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        matches += 1;
        files.insert(path);
    }
    (matches, files.len() as u64)
}

/// `+n −m` as a unified diff spells it; `+++` / `---` headers are not changes.
fn count_patch_lines(patch: &str) -> (u64, u64) {
    let mut added = 0u64;
    let mut removed = 0u64;
    for line in patch.lines() {
        if line.starts_with('+') && !line.starts_with("+++") {
            added += 1;
        } else if line.starts_with('-') && !line.starts_with("---") {
            removed += 1;
        }
    }
    (added, removed)
}

/// `file_actions patch` accepts one string or an array of chunks.
fn patch_text(args: &Value) -> String {
    match &args["patch"] {
        Value::String(text) => text.clone(),
        Value::Array(chunks) => chunks
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// Short `key=value` digest of a call whose arguments have no known shape.
fn args_digest(args: &Value) -> String {
    let Some(object) = args.as_object() else {
        return String::new();
    };
    let mut parts: Vec<String> = Vec::new();
    for (key, value) in object {
        if key == "run_in_background" {
            continue;
        }
        let text = match value {
            Value::String(text) => text.clone(),
            Value::Null => continue,
            other => other.to_string(),
        };
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            continue;
        }
        // A payload (`content`, `patch`, `code`) is worth a hint, not a copy.
        let budget = if matches!(key.as_str(), "content" | "patch" | "code") {
            48
        } else {
            80
        };
        parts.push(format!("{key}={}", clip(&text, budget)));
        if parts.len() == 3 {
            break;
        }
    }
    parts.join(" ")
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or("").trim().to_string()
}

/// Cut to `limit` characters, marking the cut.
fn clip(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut out: String = text.chars().take(limit).collect();
    out.push('…');
    out
}

/// One line, no markup characters the transcript's italic-label parser would
/// read as syntax: the label is wrapped in `*…*` by the emitter and the
/// frontend takes everything between the first and the last asterisk.
fn sanitize(text: &str) -> String {
    let flattened: String = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(['*', '`'], "");
    clip(flattened.trim(), LABEL_CHARS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A result that did what it was asked — what most of these sentences are
    /// about. The verdict is part of the value now, so a caller says which one
    /// it means instead of leaving it to be read off the text.
    fn ok(result: &str) -> ToolResult {
        ToolResult::output(result)
    }

    /// The preview is result text and the row it lands on is stored in
    /// `history`, so it follows the interaction-recording switch. The numbers,
    /// the duration and the error line survive either way — a failure still
    /// says why it failed with recording off. The inspector's `input` / `output`
    /// are not behind that switch, and are what the panel reads either way.
    #[test]
    fn transcript_outcome_gates_the_preview_but_keeps_the_inspector_text() {
        let _guard = crate::db::budget_guard();
        let raw = "alpha\nbeta";
        crate::db::set_log_interactions(true);
        let recorded = for_transcript(measure("run_shell", &json!({ "code": "cat" }), &ok(raw), 7));
        assert_eq!(recorded.preview.as_deref(), Some(raw));
        assert_eq!(recorded.input.as_deref(), Some("{\"code\":\"cat\"}"));
        assert_eq!(recorded.output.as_deref(), Some(raw));

        crate::db::set_log_interactions(false);
        let quiet = for_transcript(measure("run_shell", &json!({ "code": "cat" }), &ok(raw), 7));
        assert_eq!(quiet.preview, None);
        assert_eq!(quiet.last_line, None);
        assert_eq!(quiet.input.as_deref(), Some("{\"code\":\"cat\"}"));
        assert_eq!(quiet.output.as_deref(), Some(raw));
        assert_eq!(quiet.lines, Some(2));
        assert_eq!(quiet.bytes, Some(raw.len() as u64));
        assert_eq!(quiet.duration_ms, 7);

        let failed = for_transcript(measure(
            "run_shell",
            &json!({}),
            &ToolResult::error("Error: boom"),
            3,
        ));
        assert_eq!(failed.preview, None);
        assert_eq!(failed.error.as_deref(), Some("Error: boom"));
        assert_eq!(failed.output.as_deref(), Some("Error: boom"));
    }

    /// The inspector panel reads `input` / `output`: the arguments as one JSON
    /// line and a longer head of the result than the row's expander shows —
    /// both clipped, so a transcript row cannot grow without bound.
    #[test]
    fn the_inspector_keeps_the_input_and_a_longer_output() {
        let long = "x".repeat(OUTPUT_CHARS * 2);
        let outcome = measure(
            "run_shell",
            &json!({ "code": "cat" }),
            &ok(&long),
            4,
        );
        let input = outcome.input.unwrap();
        assert!(input.contains("\"code\":\"cat\""), "{input}");
        assert!(input.chars().count() <= INPUT_CHARS + 1);
        let output = outcome.output.unwrap();
        assert_eq!(output.chars().count(), OUTPUT_CHARS + 1);
        assert!(output.ends_with('…'));

        // A call with no arguments has no input to inspect, and an empty
        // result has no output.
        let bare = measure("timer_list", &json!({}), &ok("  \n"), 2);
        assert!(bare.input.is_none());
        assert!(bare.output.is_none());
    }

    /// A file call's text is kept as `content` — the text itself, not a
    /// JSON-escaped argument — and what `content` replaces is not stored
    /// twice: a `read` / `diff` result *is* the content, a `write` / `patch`
    /// payload is dropped from `input`.
    #[test]
    fn file_calls_carry_their_text_as_content() {
        let read = measure(
            "file_actions",
            &json!({ "action": "read", "path": "src/a.ts", "start_line": 1, "end_line": 2 }),
            &ok("line one\nline two\n"),
            3,
        );
        assert_eq!(read.content.as_deref(), Some("line one\nline two"));
        assert_eq!(read.output, None);
        assert!(read.input.as_deref().unwrap().contains("\"action\":\"read\""));

        let written = measure(
            "file_actions",
            &json!({ "action": "write", "path": "a.ts", "content": "one\ntwo" }),
            &ok("Successfully wrote to a.ts"),
            1,
        );
        assert_eq!(written.content.as_deref(), Some("one\ntwo"));
        let input = written.input.unwrap();
        assert!(!input.contains("content"), "{input}");
        assert!(input.contains("\"path\":\"a.ts\""), "{input}");
        assert_eq!(written.output.as_deref(), Some("Successfully wrote to a.ts"));

        let patch = "--- a/x\n+++ b/x\n@@ -1 +1 @@\n-old\n+new\n";
        let patched = measure(
            "file_actions",
            &json!({ "action": "patch", "path": "x", "patch": patch }),
            &ok("Successfully patched x"),
            2,
        );
        assert_eq!(patched.content.as_deref(), Some(patch.trim_end()));
        let input = patched.input.unwrap();
        assert!(!input.contains("\"patch\":"), "{input}");
        assert!(input.contains("\"action\":\"patch\""), "{input}");
        assert_eq!(patched.output.as_deref(), Some("Successfully patched x"));

        let diffed = measure(
            "file_actions",
            &json!({ "action": "diff", "path": "a.ts", "new_path": "b.ts" }),
            &ok("--- a.ts\n+++ b.ts\n@@ -1 +1 @@\n-old\n+new\n"),
            2,
        );
        assert!(diffed.content.as_deref().unwrap().starts_with("--- a.ts"));
        assert_eq!(diffed.output, None);

        // The text is capped, and another tool has no file text at all.
        let long = "y".repeat(CONTENT_CHARS * 2);
        let big = measure(
            "file_actions",
            &json!({ "action": "write", "path": "a", "content": long }),
            &ok("ok"),
            1,
        );
        assert_eq!(big.content.unwrap().chars().count(), CONTENT_CHARS + 1);
        assert!(measure("run_shell", &json!({ "code": "ls" }), &ok("a"), 1)
            .content
            .is_none());

        // A failed read keeps the error, not the error message as "content".
        let failed = measure(
            "file_actions",
            &json!({ "action": "read", "path": "missing.ts" }),
            &ToolResult::error("Error: no such file"),
            1,
        );
        assert!(failed.content.is_none());
        assert_eq!(failed.output.as_deref(), Some("Error: no such file"));
    }

    /// The row shows one line of output: the last one. A failure's trailer is
    /// the exit code, which the row already shows as a number, so the line
    /// above it is what a reader gets.
    #[test]
    fn the_last_line_is_the_tail_of_the_result() {
        let outcome = measure("run_shell", &json!({}), &ok("first\nsecond\n\nthird\n"), 5);
        assert_eq!(outcome.last_line.as_deref(), Some("third"));

        let failed = measure(
            "run_shell",
            &json!({}),
            &ToolResult::process("partial\nSTDERR:\nboom\nExit code: 1", Some(1), false),
            5,
        );
        assert_eq!(failed.last_line.as_deref(), Some("boom"));
        assert_eq!(failed.exit_code, Some(1));

        // Nothing came back: no line at all, not an empty string.
        assert_eq!(
            measure("run_shell", &json!({}), &ok("  \n\n"), 5).last_line,
            None
        );
        // A trailer on its own has no line above it to prefer.
        assert_eq!(
            measure("run_shell", &json!({}), &ok("Exit code: 2"), 5)
                .last_line
                .as_deref(),
            Some("Exit code: 2"),
        );
    }

    #[test]
    fn read_range_is_measured_from_the_arguments() {
        let outcome = measure(
            "file_actions",
            &json!({ "action": "read", "path": "src/a.ts", "start_line": 40, "end_line": 80 }),
            &ok("line forty\nline forty-one"),
            12,
        );
        assert_eq!(outcome.line_from, Some(40));
        // Two lines came back, not the 41 the caller asked for: the range is
        // what the tool *read*, and the row must not claim more.
        assert_eq!(outcome.line_to, Some(41));
        assert_eq!(outcome.lines, Some(2));
        assert!(outcome.error.is_none());
        assert_eq!(outcome.duration_ms, 12);
    }

    #[test]
    fn whole_file_read_starts_at_line_one() {
        let outcome = measure(
            "file_actions",
            &json!({ "action": "read", "path": "a.ts" }),
            &ok("a\nb\nc"),
            0,
        );
        assert_eq!(outcome.line_from, Some(1));
        assert_eq!(outcome.line_to, Some(3));
    }

    #[test]
    fn search_counts_rows_and_files() {
        let outcome = measure(
            "file_actions",
            &json!({ "action": "search", "query": "needle" }),
            &ok("src/a.ts:4:needle here\nsrc/a.ts:9:needle again\nsrc/b.rs:1:needle\n"),
            3,
        );
        assert_eq!(outcome.matches, Some(3));
        assert_eq!(outcome.files, Some(2));
    }

    #[test]
    fn search_notes_are_not_hits() {
        let outcome = measure(
            "file_actions",
            &json!({ "action": "search", "query": "x" }),
            &ok("src/a.ts:4:x\n\nstopped early at the 20-match limit — narrow the path\n"),
            0,
        );
        assert_eq!(outcome.matches, Some(1));
    }

    #[test]
    fn failed_shell_call_reports_the_stderr_line_and_the_exit_code() {
        let outcome = measure(
            "run_shell",
            &json!({ "code": "npm run build" }),
            &ToolResult::process("STDERR:\nboom: missing dependency\n\nExit code: 1", Some(1), false),
            812,
        );
        assert_eq!(outcome.error.as_deref(), Some("boom: missing dependency"));
        assert_eq!(outcome.exit_code, Some(1));
        // A failure shows its reason, never a line count of the error message.
        assert!(outcome.lines.is_none());
        assert!(outcome.preview.is_some());
    }

    #[test]
    fn a_successful_call_has_no_error() {
        let outcome = measure("run_shell", &json!({ "code": "true" }), &ok("ok"), 5);
        assert!(outcome.error.is_none());
        assert!(outcome.exit_code.is_none());
        assert_eq!(outcome.lines, Some(1));
    }

    #[test]
    fn a_huge_result_is_clipped_and_flagged() {
        // The flag comes from the budget that clipped it, not from searching
        // the text for the marker.
        let clipped = ToolResult::output("x".repeat(20_000)).clipped_to_budget();
        let outcome = measure("run_shell", &json!({ "code": "dump" }), &clipped, 1);
        assert!(outcome.truncated);
        let preview = outcome.preview.unwrap();
        assert!(preview.chars().count() <= PREVIEW_CHARS + 1, "{preview}");
    }

    #[test]
    fn patch_reports_added_and_removed_lines() {
        let patch = "--- a/x\n+++ b/x\n@@ -1,2 +1,3 @@\n-old\n+new\n+extra\n same\n";
        let outcome = measure(
            "file_actions",
            &json!({ "action": "patch", "patch": patch }),
            &ok("Successfully patched x"),
            3,
        );
        assert_eq!(outcome.added, Some(2));
        assert_eq!(outcome.removed, Some(1));
    }

    #[test]
    fn write_reports_the_written_size_not_the_reply() {
        let outcome = measure(
            "file_actions",
            &json!({ "action": "write", "path": "a.ts", "content": "0123456789" }),
            &ok("Successfully wrote to a.ts"),
            1,
        );
        assert_eq!(outcome.bytes, Some(10));
        assert!(outcome.lines.is_none());
    }

    #[test]
    fn labels_carry_the_arguments_and_stay_on_one_line() {
        let label = call_label(
            "file_actions",
            &json!({ "action": "read", "path": "src/a.ts", "start_line": 40, "end_line": 80 }),
        );
        assert_eq!(label, "file_actions · read src/a.ts (lines 40–80)");

        let label = call_label("memory", &json!({ "action": "get", "key": "repo/fact" }));
        assert_eq!(label, "memory · action=get key=repo/fact");

        // A multi-line shell script collapses, and markup characters the label
        // parser would read as syntax are dropped.
        let label = call_label("run_shell", &json!({ "code": "echo *hi*\nrm -rf build" }));
        // The prefix is whichever shell this build runs (`RUN_SHELL_TYPE` is
        // `pwsh` on Windows, `bash` elsewhere), so the expectation comes from
        // the same constant instead of naming one platform.
        assert_eq!(
            label,
            format!("run_shell · {}: echo hi", crate::tools::RUN_SHELL_TYPE)
        );
        assert!(!label.contains('\n'));
    }

    #[test]
    fn a_call_without_arguments_is_just_its_name() {
        assert_eq!(call_label("timer_list", &json!({})), "timer_list");
    }
}
