//! Context-window accounting: token estimates, mechanical trimming and the
//! LLM-backed compressor.

use super::*;

pub(crate) fn summarize_message_for_context(msg: &Value) -> Option<String> {
    let role = msg
        .get("role")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    if role == "tool" {
        return None;
    }

    if msg
        .get("tool_calls")
        .and_then(|v| v.as_array())
        .map(|calls| !calls.is_empty())
        .unwrap_or(false)
    {
        return None;
    }

    let content = flatten_text(&msg.get("content").map(content_to_text).unwrap_or_default());

    if content.is_empty() {
        return None;
    }

    Some(format!("- {role}: {}", truncate_text(&content, 260)))
}

pub(crate) fn is_pinned_context_message(msg: &Value) -> bool {
    if msg.get("role").and_then(|v| v.as_str()) == Some("system") {
        return true;
    }
    msg.get("content")
        .map(content_to_text)
        .map(|content| {
            content.starts_with("INTERNAL CONTEXT - ACTIVE SKILLS")
                || content.starts_with("INTERNAL CONTEXT - DYNAMICALLY LOADED SKILL")
        })
        .unwrap_or(false)
}

/// Body of a session-summary message: the marker stays on the first line
/// (stable parse target), followed by the continuation framing, then the
/// summary itself, then the normative verify note (`CONTEXT_SUMMARY_VERIFY_NOTE`)
/// — the last line of the message, nearest the kept window, where the two
/// conditional pointers it replaced used to sit above the body.
pub(crate) fn render_summary_message_body(body: &str) -> String {
    format!(
        "{CONTEXT_SUMMARY_MARKER}\n{CONTEXT_SUMMARY_CONTINUATION_PREFIX}\n\n{body}\n\n\
         {CONTEXT_SUMMARY_VERIFY_NOTE}"
    )
}

/// Body of a sub-agent thread summary message (PATCH v2.23): the same marker
/// and continuation framing the chat session summary uses, without the
/// normative verify note. That note points at `history_recall` and the session
/// memory archive — a sub-agent has neither (its thread is isolated: no
/// memory tool, no skills content), so its earlier messages are reachable only
/// as the summary itself and the note would promise a capability that is not
/// there. `extract_summary_body` peels the marker and framing and tolerates
/// the missing suffix.
pub(crate) fn render_thread_summary_message_body(body: &str) -> String {
    format!(
        "{CONTEXT_SUMMARY_MARKER}\n{CONTEXT_SUMMARY_CONTINUATION_PREFIX}\n\n{}",
        body.trim()
    )
}

pub(crate) fn extract_summary_body(content: &str) -> Option<String> {
    let rest = content.strip_prefix(CONTEXT_SUMMARY_MARKER)?;
    // Skip the framing when present. Five generations exist: legacy rows go
    // straight from the marker to the body, rows written before the recall
    // pointer carry only the continuation line, later ones add the archive
    // note, the fourth adds the transcript-recall note, and current rows drop
    // both conditional notes and end the message with the normative verify
    // note instead. Peeling one at a time keeps any leftover framing text out
    // of the body — otherwise it would be re-summarized as if it were content.
    let rest = rest.trim_start_matches('\n');
    let rest = rest
        .strip_prefix(CONTEXT_SUMMARY_CONTINUATION_PREFIX)
        .map(|tail| tail.trim_start_matches('\n'))
        .unwrap_or(rest);
    let rest = rest
        .strip_prefix(CONTEXT_SUMMARY_ARCHIVE_NOTE)
        .map(|tail| tail.trim_start_matches('\n'))
        .unwrap_or(rest);
    let rest = rest
        .strip_prefix(CONTEXT_SUMMARY_RECALL_NOTE)
        .map(|tail| tail.trim_start_matches('\n'))
        .unwrap_or(rest);
    let rest = rest
        .strip_suffix(CONTEXT_SUMMARY_VERIFY_NOTE)
        .unwrap_or(rest);
    let body = rest.trim();
    if body.is_empty() {
        None
    } else {
        Some(body.to_string())
    }
}

/// Body of the request-only compression checkpoint note, rendered under
/// `CONTEXT_COMPRESSION_CHECKPOINT_MARKER` at the tail of the requests that
/// follow a compression pass.
///
/// This is the imperative issued at the moment of the cut: the pointer the
/// summary framing now carries (`CONTEXT_SUMMARY_VERIFY_NOTE`) says to verify
/// at all; this note lands at the tail of the very next requests, names a
/// first move that needs no invented query (`history_recall` action
/// `recent`), and carries the archive key the pass wrote, so a review of the
/// session's earlier memory is one call away on every compression path
/// (predictive, reactive, post-response, model switch).
pub(crate) fn render_compression_checkpoint(outcome: &CompressionOutcome) -> String {
    format!(
        "The context was just compressed: the older messages were replaced by the session \
summary, and a summary is a lossy record. Before you continue the task, review the session's \
earlier memory instead of trusting the summary alone — start with `history_recall` action \
`recent` (this session's stored messages, each `#id [role] timestamp` plus a preview), then \
`read` an id or a `start`/`end` range verbatim, or `grep` for a detail (text or regular \
expression). This pass wrote `{key}` in `memory` scope `session` ({covered} message(s) covered \
in total); earlier passes keep their own `session-archive-*` keys. Verify the user's \
earlier instructions and every path, command or number you rely on against those sources \
rather than the summary.",
        covered = outcome.covered_messages,
        key = session_archive_key(outcome.covered_messages),
    )
}

/// Does this text carry a backend-generated notice prefix? Those user-role
/// messages only ever exist inside the live request — the UI history never
/// sees them — so nothing that counts UI messages may treat them as turns.
/// One list for both callers (`is_frontend_user_message` classifies a
/// message, `count_frontend_messages` looks at the message that FOLLOWS an
/// assistant reply) so the two can never drift apart.
pub(crate) fn is_backend_control_user_text(text: &str) -> bool {
    text.starts_with(MID_TURN_INJECTION_PREFIX)
        || text.starts_with(BACKGROUND_RESULT_PREFIX)
        || text.starts_with(CONTEXT_BUDGET_MARKER)
        || text.starts_with(CONTEXT_CONTINUE_MARKER)
        || text.starts_with(CONTEXT_LENGTH_MARKER)
        || text.starts_with(CONTEXT_GOAL_MARKER)
        || text.starts_with(CONTEXT_DELIVERABLE_MARKER)
        || text.starts_with(CONTEXT_FAILURE_MARKER)
}

/// A user-role message the user never wrote: mid-turn injection, background
/// result, turn-budget marker, post-compression continuation nudge,
/// output-truncation continuation, goal-loop nudge, deliverable reminder,
/// failed-round nudge.
pub(crate) fn is_backend_control_user(msg: &Value) -> bool {
    msg.get("role").and_then(|v| v.as_str()) == Some("user")
        && is_backend_control_user_text(&content_to_text(
            msg.get("content").unwrap_or(&Value::Null),
        ))
}

/// Is this user-role message one the USER actually wrote, as opposed to a
/// backend-generated notice? Pinned blocks (skills context, summaries, todo
/// lists, mission reports) are classified before this check.
pub(crate) fn is_frontend_user_message(msg: &Value) -> bool {
    msg.get("role").and_then(|v| v.as_str()) == Some("user") && !is_backend_control_user(msg)
}

/// Count the frontend (UI) messages inside a message slice — the coverage a
/// persisted summary stands in for — and record the flattened prefix of the
/// newest few. Those anchored prefixes are what a later turn re-verifies
/// before dropping the covered prefix of its history — one anchor alone could
/// be satisfied by a repeated short message at the wrong index.
pub(crate) fn count_frontend_messages(messages: &[Value]) -> (usize, Vec<String>) {
    let mut covered = 0usize;
    let mut anchors: Vec<String> = Vec::new();
    for (index, msg) in messages.iter().enumerate() {
        let is_frontend = match msg.get("role").and_then(|v| v.as_str()) {
            Some("user") => is_frontend_user_message(msg),
            // Assistant messages without tool calls: the UI history carries
            // ONE final assistant message per turn. A backend-only interim
            // reply is NOT a turn end — the post-compression continuation
            // nudge is preceded by exactly one — and the UI history has a
            // single assistant row for the whole turn, so counting it would
            // push `covered` one past the real boundary and make the next
            // turn discard the fresh summary. Recognized by the control
            // message that follows: a real turn end is followed by nothing,
            // or by the next turn's real user message.
            Some("assistant") => {
                let no_calls = msg
                    .get("tool_calls")
                    .and_then(|v| v.as_array())
                    .map(|calls| calls.is_empty())
                    .unwrap_or(true);
                no_calls
                    && !messages
                        .get(index + 1)
                        .map(is_backend_control_user)
                        .unwrap_or(false)
            }
            _ => false,
        };
        if is_frontend {
            covered += 1;
            anchors.push(truncate_text(
                &flatten_text(&content_to_text(msg.get("content").unwrap_or(&Value::Null))),
                CONTEXT_LEDGER_MSG_CHARS,
            ));
            // Only the newest few are kept: they are the anchors the next turn
            // re-verifies, so a coverage count that drifted by one lands on the
            // wrong message and fails — which is what a single anchor could not
            // promise once a conversation repeats a short message.
            if anchors.len() > CONTEXT_BOUNDARY_ANCHORS {
                anchors.remove(0);
            }
        }
    }
    (covered, anchors)
}

/// May a persisted summary replace the first `covered` messages of the
/// incoming history? Pure decision over the recorded coverage: `covered` and
/// `boundary` come from the saved row, `boundary_message_text` is the raw
/// text of `history[covered - 1]` (None when covered runs past the history —
/// the summary is stale). Returns the trim count on a verified match.
pub(crate) fn join_boundary_anchors(anchors: &[String]) -> String {
    let separator = CONTEXT_BOUNDARY_SEPARATOR.to_string();
    anchors.join(&separator)
}

/// Split a persisted boundary back into its anchors. A row written before the
/// anchors existed holds a single anchor with no separator and verifies
/// through the same code path.
pub(crate) fn boundary_anchors(boundary: &str) -> Vec<&str> {
    boundary
        .split(CONTEXT_BOUNDARY_SEPARATOR)
        .filter(|anchor| !anchor.trim().is_empty())
        .collect()
}

pub(crate) fn summary_trim_count(
    covered: usize,
    boundary: &str,
    tail_texts: &[String],
) -> Option<usize> {
    if covered == 0 {
        return None;
    }
    let anchors = boundary_anchors(boundary);
    if anchors.is_empty() {
        return None;
    }
    // Align on the RIGHT: the anchors are the LAST covered messages, so a
    // shorter tail (covered smaller than the anchor count) compares its most
    // recent entries. No comparable message at all means the summary is stale.
    let take = anchors.len().min(tail_texts.len());
    if take == 0 {
        return None;
    }
    let anchors = &anchors[anchors.len() - take..];
    let tail = &tail_texts[tail_texts.len() - take..];
    for (anchor, text) in anchors.iter().zip(tail) {
        if !flatten_text(text).starts_with(anchor.trim()) {
            return None;
        }
    }
    Some(covered)
}

/// A recent window may only start on a message that is not itself part of a
/// tool round — otherwise the kept tail would begin with an orphaned `tool`
/// message or an assistant whose tool results were summarized away, and
/// `sanitize_tool_pairs` would silently drop them on the next request.
pub(crate) fn is_clean_split_boundary(msg: &Value) -> bool {
    let role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("");
    if role == "tool" {
        return false;
    }
    let has_calls = msg
        .get("tool_calls")
        .and_then(|v| v.as_array())
        .map(|calls| !calls.is_empty())
        .unwrap_or(false);
    !has_calls
}

/// Is this message per-turn scaffolding rather than a stable context block?
/// The clock/agent note and the mission report are rebuilt every turn, so a
/// compression has to keep them AFTER the summary (see `ContextSplit`).
pub(crate) fn is_tail_context_block(msg: &Value) -> bool {
    if msg.get("role").and_then(|v| v.as_str()) != Some("system") {
        return false;
    }
    let content = content_to_text(msg.get("content").unwrap_or(&Value::Null));
    content.starts_with(CONTEXT_TURN_MARKER) || content.starts_with(CONTEXT_MISSION_MARKER)
}

/// Is one compression pass worth its cost? A pass needs a non-empty recent
/// window (an empty tail means the live request would be summarized away) and
/// enough material in `older` to gain anything: rewriting the whole prompt —
/// one summary call plus a cold re-prefill — to age out one or two messages
/// costs more than it saves. A model switch additionally has to find NEW
/// material, because its transcript is mostly the existing summary already.
pub(crate) fn compression_is_worthwhile(
    older: &[Value],
    recent: &[Value],
    trigger: CompressionTrigger,
    newly_covered_frontend: usize,
) -> bool {
    if older.is_empty() || recent.is_empty() || older.len() < CONTEXT_MIN_COMPRESS_MESSAGES {
        return false;
    }
    match trigger {
        CompressionTrigger::Window => true,
        CompressionTrigger::ModelSwitch => {
            newly_covered_frontend >= CONTEXT_SWITCH_MIN_NEW_MESSAGES
        }
    }
}

pub(crate) fn merge_summary_lines(existing_summary: Option<&str>, new_lines: &[String]) -> String {
    let mut merged: Vec<String> = Vec::new();

    if let Some(existing) = existing_summary {
        merged.extend(
            existing
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(|line| line.to_string()),
        );
    }

    merged.extend(new_lines.iter().cloned());

    if merged.len() > CONTEXT_SUMMARY_MAX_LINES {
        // Keep BOTH ends: the head carries the oldest ledger lines — the
        // original intent, the first completed work, the early decisions —
        // which no later line repeats, and `split_off` used to drop exactly
        // those (the loss `cap_transcript` and `clip_summary` both refuse).
        // The tail carries the newest material.
        let head_budget = CONTEXT_SUMMARY_MAX_LINES / 2;
        // The omission marker is a line of its own, so neither end may claim it.
        let tail_budget = CONTEXT_SUMMARY_MAX_LINES - head_budget - 1;
        let omitted = merged.len() - head_budget - tail_budget;
        let tail = merged.split_off(merged.len() - tail_budget);
        merged.truncate(head_budget);
        merged.push(format!("[… {omitted} lines omitted …]"));
        merged.extend(tail);
    }

    merged.join("\n")
}


/// Classification of one compression pass over the message list.
pub(crate) struct ContextSplit {
    /// Per-turn scaffolding blocks (`system` role, `INTERNAL CONTEXT - …`):
    /// the clock/agent note and the mission report. Re-rendered every turn, so
    /// they belong AFTER the summary — placing a block that changes constantly
    /// in the static head invalidates the cached prefix from there on.
    pub(crate) tail_blocks: Vec<Value>,
    /// System prompt + pinned INTERNAL CONTEXT blocks — always kept verbatim.
    pub(crate) pinned: Vec<Value>,
    /// Summarized region: user/assistant history INCLUDING tool rounds, so
    /// the summary can preserve what was actually done.
    pub(crate) older: Vec<Value>,
    /// Recent tail kept verbatim (starts on a clean round boundary).
    pub(crate) recent: Vec<Value>,
    pub(crate) existing_summary_body: Option<String>,
    pub(crate) todo_block: Option<Value>,
    /// Frontend (UI) messages inside `older` — the coverage a persisted
    /// summary stands in for on later turns.
    pub(crate) covered_frontend: usize,
    /// Flattened prefix of the last covered frontend message.
    pub(crate) boundary_text: String,
}

/// Tokens occupied by the static head of the prompt — everything before the
/// first compressible message: pinned INTERNAL CONTEXT blocks, an existing
/// summary, the todo block and the per-turn tail scaffolding. Those bytes can
/// never be summarized away, so they must not inflate the keep-window either.
fn static_context_tokens(all: &[Value]) -> usize {
    let mut tokens = 0usize;
    for message in all {
        let content = message
            .get("content")
            .map(content_to_text)
            .unwrap_or_default();
        let static_head = extract_summary_body(&content).is_some()
            || content.starts_with(CONTEXT_TODO_MARKER)
            || is_tail_context_block(message)
            || is_pinned_context_message(message);
        if !static_head {
            break;
        }
        tokens += estimate_text_tokens(&content);
    }
    tokens
}

/// How many trailing messages a pass keeps verbatim.
///
/// A fixed count is blind to size: twelve tool-heavy rounds can be most of a
/// 200K-class window, so a pass landed just under the trigger and the next
/// round compressed again — a second summary call on top of a second full
/// re-prefill, each one lossy. This keeps roughly
/// `1/CONTEXT_KEEP_SHRINK_DIVISOR` of the *compressible* text, never less than
/// `CONTEXT_KEEP_MIN_TOKENS` (the live round stays verbatim) and never more
/// than `preferred` messages, so ONE pass reaches a depth the following rounds
/// do not immediately re-pay for.
pub(crate) fn deeper_keep_recent(all: &[Value], preferred: usize) -> usize {
    let total: usize = all
        .iter()
        .map(|message| {
            estimate_text_tokens(&content_to_text(
                message.get("content").unwrap_or(&Value::Null),
            ))
        })
        .sum();
    let budget = total
        .saturating_sub(static_context_tokens(all))
        / CONTEXT_KEEP_SHRINK_DIVISOR;
    let budget = budget.max(CONTEXT_KEEP_MIN_TOKENS);
    let mut keep = 0usize;
    let mut used = 0usize;
    for message in all.iter().rev() {
        if keep >= preferred {
            break;
        }
        let tokens = estimate_text_tokens(&content_to_text(
            message.get("content").unwrap_or(&Value::Null),
        ));
        // `keep > 0` keeps the newest message even when it alone exceeds the
        // budget: the live instruction is never dropped to hit a number.
        if keep > 0 && used + tokens > budget {
            break;
        }
        used += tokens;
        keep += 1;
    }
    keep.max(2).min(all.len().max(1))
}

/// Split the context for a compression pass and decide whether the pass is
/// worth running at all. `None` means the prompt is to be left exactly as it
/// arrived.
///
/// Deliberately read-only: when the pass is refused nothing is rebuilt, so the
/// refusal costs no cold prefill. Rebuilding anyway (what the caller used to
/// do) moved the todo block and the per-turn scaffolding ahead of the kept
/// window — the layout `rebuild_context_messages` produces — and changed the
/// prompt's bytes for no compression at all.
pub(crate) fn compress_prepare(
    all_messages: &[Value],
    keep_recent: usize,
    trigger: CompressionTrigger,
) -> Option<ContextSplit> {
    // Deeper than the fixed ceiling: `deeper_keep_recent` sizes the verbatim
    // window against the compressible text, so one pass lands at a depth the
    // following rounds do not immediately trip the trigger for.
    let keep_recent = deeper_keep_recent(all_messages, keep_recent);
    if all_messages.len() <= keep_recent + 2 {
        return None;
    }
    let split = split_context_for_compression(all_messages.to_vec(), keep_recent);
    if !compression_is_worthwhile(&split.older, &split.recent, trigger, split.covered_frontend) {
        return None;
    }
    Some(split)
}

/// Classify the message list for compression. Unlike the pre-LLM summarizer,
/// tool rounds stay in `older` instead of being dropped without a trace.
pub(crate) fn split_context_for_compression(all_messages: Vec<Value>, keep_recent: usize) -> ContextSplit {
    let mut pinned: Vec<Value> = Vec::new();
    let mut compressible: Vec<Value> = Vec::new();
    let mut existing_summary_body: Option<String> = None;
    let mut tail_blocks: Vec<Value> = Vec::new();
    let mut todo_block: Option<Value> = None;

    for msg in all_messages {
        if let Some(summary_body) = msg
            .get("content")
            .map(content_to_text)
            .and_then(|s| extract_summary_body(&s))
        {
            existing_summary_body = Some(summary_body);
            continue;
        }

        // The active todo list is re-rendered from disk every turn. Keep it
        // verbatim at the tail (cache-friendly) instead of pinning it to the
        // head or folding it into the summary.
        let is_todo_block = msg
            .get("content")
            .map(content_to_text)
            .map(|content| content.starts_with(CONTEXT_TODO_MARKER))
            .unwrap_or(false);
        if is_todo_block {
            todo_block = Some(msg);
            continue;
        }

        // Per-turn scaffolding goes to the TAIL bucket, never the static
        // head: it is re-rendered every turn, so pinning it in front of the
        // summary would undo the whole point of the tail placement.
        if is_tail_context_block(&msg) {
            tail_blocks.push(msg);
        } else if is_pinned_context_message(&msg) {
            pinned.push(msg);
        } else {
            compressible.push(msg);
        }
    }

    if compressible.len() <= keep_recent + 2 {
        return ContextSplit {
            pinned,
            tail_blocks,
            older: Vec::new(),
            recent: compressible,
            existing_summary_body,
            todo_block,
            covered_frontend: 0,
            boundary_text: String::new(),
        };
    }

    // The kept window must never be empty. The last message of a live request
    // is the user's current instruction; a split that walks past it would
    // summarize the live request away and retry with a summary and no
    // question. Scan forward as before, but when the tail holds no clean
    // boundary at all, walk BACK: a window larger than `keep_recent` costs a
    // few tokens, losing the request costs the turn. When even index 0 is not
    // clean, `recent` becomes everything, `compression_is_worthwhile` refuses
    // the pass and the prompt is left alone.
    let floor = compressible.len() - keep_recent;
    let mut split_idx = floor;
    while split_idx < compressible.len() && !is_clean_split_boundary(&compressible[split_idx]) {
        split_idx += 1;
    }
    if split_idx >= compressible.len() {
        split_idx = (0..floor)
            .rev()
            .find(|&index| is_clean_split_boundary(&compressible[index]))
            .unwrap_or(compressible.len());
    }
    let recent = compressible.split_off(split_idx);
    let older = compressible;
    let (covered_frontend, anchors) = count_frontend_messages(&older);
    let boundary_text = join_boundary_anchors(&anchors);

    ContextSplit {
        pinned,
        tail_blocks,
        older,
        recent,
        existing_summary_body,
        todo_block,
        covered_frontend,
        boundary_text,
    }
}

/// Reassemble the message list after a (non-)compression pass. The summary is
/// a `user` message with continuation framing — mid-conversation `system`
/// messages are rejected by strict OpenAI-compatible gateways (the same
/// reason `MID_TURN_INJECTION_PREFIX` is a user message).
pub(crate) fn rebuild_context_messages(
    pinned: Vec<Value>,
    existing_summary_body: Option<String>,
    todo_block: Option<Value>,
    tail_blocks: Vec<Value>,
    rest: Vec<Value>,
) -> Vec<Value> {
    let mut rebuilt = Vec::with_capacity(pinned.len() + tail_blocks.len() + rest.len() + 2);
    rebuilt.extend(pinned);
    if let Some(body) = existing_summary_body {
        rebuilt.push(json!({
            "role": "user",
            "content": render_summary_message_body(&body)
        }));
    }
    if let Some(todo) = todo_block {
        rebuilt.push(todo);
    }
    rebuilt.extend(tail_blocks);
    rebuilt.extend(rest);
    rebuilt
}

/// Render the summarized region as a compact transcript for the LLM
/// summarizer: user/assistant text kept at length, tool rounds folded into a
/// one-line ledger (`name(args) → result preview`) so what was DONE survives
/// as summarizer input. Chronological; `cap_transcript` bounds the size.
pub(crate) fn build_summary_transcript(messages: &[Value]) -> String {
    let mut out = String::new();
    // tool_call_id -> (name, arguments) from the assistant round that
    // declared them, so each `tool` message renders with its tool's identity.
    let mut pending_calls: std::collections::HashMap<&str, (&str, &str)> =
        std::collections::HashMap::new();
    for msg in messages {
        let role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("");
        match role {
            "assistant" => {
                if let Some(calls) = msg.get("tool_calls").and_then(|v| v.as_array()) {
                    for tc in calls {
                        let id = tc.get("id").and_then(|v| v.as_str()).unwrap_or("");
                        let name = tc
                            .pointer("/function/name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        let args = tc
                            .pointer("/function/arguments")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        if !id.is_empty() {
                            pending_calls.insert(id, (name, args));
                        }
                    }
                }
                let content =
                    flatten_text(&content_to_text(msg.get("content").unwrap_or(&Value::Null)));
                if !content.is_empty() {
                    out.push_str(&format!(
                        "[assistant] {}\n\n",
                        truncate_text(&content, CONTEXT_LEDGER_MSG_CHARS)
                    ));
                }
            }
            "user" => {
                let content =
                    flatten_text(&content_to_text(msg.get("content").unwrap_or(&Value::Null)));
                if !content.is_empty() {
                    out.push_str(&format!(
                        "[user] {}\n\n",
                        truncate_text(&content, CONTEXT_LEDGER_MSG_CHARS)
                    ));
                }
            }
            "tool" => {
                let id = msg.get("tool_call_id").and_then(|v| v.as_str()).unwrap_or("");
                let (name, args) = match pending_calls.remove(id) {
                    Some(pair) => pair,
                    None => ("", ""),
                };
                let result =
                    flatten_text(&content_to_text(msg.get("content").unwrap_or(&Value::Null)));
                let total_chars = result.chars().count();
                let suffix = if total_chars > CONTEXT_LEDGER_RESULT_CHARS {
                    format!(" …({total_chars} chars total)")
                } else {
                    String::new()
                };
                out.push_str(&format!(
                    "[tool] {}({}) → {}{}\n\n",
                    name,
                    truncate_text(args, CONTEXT_LEDGER_ARG_CHARS),
                    truncate_text(&result, CONTEXT_LEDGER_RESULT_CHARS),
                    suffix
                ));
            }
            _ => {}
        }
    }
    out
}

/// Keep the transcript within the summarizer's input budget by sampling BOTH
/// ends, cut at line boundaries. They answer different questions: the opening
/// holds the ORIGINAL request and the first files, the tail holds what was
/// happening when compression fired. Dropping the head (the old behaviour)
/// lost the intent permanently, because the summary replaces the region it
/// summarized.
pub(crate) fn cap_transcript(transcript: &str, budget_chars: usize) -> String {
    let total = transcript.chars().count();
    if total <= budget_chars {
        return transcript.to_string();
    }
    // A fifth for the opening, the rest for the tail minus the omission note.
    let head_budget = (budget_chars / 5).max(1);
    let tail_budget = budget_chars.saturating_sub(head_budget + 64);
    let head: String = transcript.chars().take(head_budget).collect();
    let head = head.rsplit_once('\n').map(|(line, _)| line).unwrap_or(&head);
    let tail: String = transcript
        .chars()
        .skip(total.saturating_sub(tail_budget))
        .collect();
    let tail = tail.split_once('\n').map(|(_, rest)| rest).unwrap_or(&tail);
    let omitted = total.saturating_sub(head.chars().count() + tail.chars().count());
    format!("{head}\n\n(… {omitted} characters of the middle were omitted …)\n\n{tail}")
}

/// Mechanical fallback summarizer: one line per message. Tool rounds render
/// as a compact ledger (`- tool name(args) → result preview`) so even without
/// the LLM path the summary preserves which tools ran and what came back.
pub(crate) fn summarize_older_mechanically(older: &[Value]) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut pending_calls: std::collections::HashMap<String, (String, String)> =
        std::collections::HashMap::new();
    for msg in older {
        let role = msg
            .get("role")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        match role.as_str() {
            "assistant" => {
                if let Some(calls) = msg.get("tool_calls").and_then(|v| v.as_array()) {
                    for tc in calls {
                        let id = tc.get("id").and_then(|v| v.as_str()).unwrap_or("");
                        let name = tc
                            .pointer("/function/name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let args = tc
                            .pointer("/function/arguments")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        if !id.is_empty() {
                            pending_calls.insert(id.to_string(), (name, args));
                        }
                    }
                }
                if let Some(line) = summarize_message_for_context(msg) {
                    lines.push(line);
                }
            }
            "tool" => {
                let id = msg.get("tool_call_id").and_then(|v| v.as_str()).unwrap_or("");
                let (name, args) = pending_calls
                    .remove(id)
                    .unwrap_or_else(|| (String::new(), String::new()));
                let result =
                    flatten_text(&content_to_text(msg.get("content").unwrap_or(&Value::Null)));
                let total_chars = result.chars().count();
                let suffix = if total_chars > CONTEXT_LEDGER_RESULT_CHARS {
                    format!(" …({total_chars} chars total)")
                } else {
                    String::new()
                };
                lines.push(format!(
                    "- tool {}({}) → {}{}",
                    name,
                    truncate_text(&args, CONTEXT_LEDGER_ARG_CHARS),
                    truncate_text(&result, CONTEXT_LEDGER_RESULT_CHARS),
                    suffix
                ));
            }
            _ => {
                if let Some(line) = summarize_message_for_context(msg) {
                    lines.push(line);
                }
            }
        }
    }
    lines
}

/// Structured-summary system prompt, adapted from Claude Code's compact
/// prompt (`services/compact/prompt.ts`) and rebuilt around what a later turn
/// CANNOT re-derive. The order is deliberate: the work ledger comes first
/// because it is exactly what the transcript was carrying (exact paths,
/// commands, verified results), then the decisions that would otherwise be
/// re-litigated, then the identifiers; the narrative sections come last and
/// are allowed to be thin. Section 5 (user messages) stays non-negotiable —
/// user feedback must never dissolve into a paraphrase.
pub(crate) const CONTEXT_SUMMARY_SYSTEM_PROMPT: &str = "You compress a conversation transcript into a durable working record for an AI coding assistant. Respond with TEXT ONLY. Do NOT call any tools. Produce plain text with exactly these numbered sections:\n\n\
1. Completed Work: everything actually DONE and verified — each file created or changed with its exact path, the command that proved it, and the result. One line per item. A later turn relies on this instead of the transcript, so keep exact paths, identifiers, versions and counts.\n\
2. Decisions and Reasons: what was decided, why, and which alternative was rejected — so it is not re-litigated.\n\
3. Files and Identifiers: every path, symbol, table, key, model name, port and command that was used, with what it is for.\n\
4. Errors and Fixes: each error hit and how it was resolved, so it is not repeated.\n\
5. User Messages: every user instruction the transcript still contains (older entries may have been truncated to fit the window), condensed but not dropped — user feedback must never dissolve into a paraphrase.\n\
6. Pending and Next Step: what is unfinished, and the immediate next action quoting the instruction that drives it.\n\
7. Live State: precisely what was in flight when this summary was requested — the open question, the half-applied change, the tool output that has not been acted on yet.\n\n\
The compressed portion is archived in this session's memory (scope `session`, keys starting `session-archive-`) and its messages can be read back verbatim with the `history_recall` tool, so anything expensive to rediscover belongs in sections 1 and 3 verbatim rather than being left to a later lookup.\n\n\
Two hard rules, both checked mechanically: never introduce a file path, symbol, command, count or conclusion the transcript does not contain — if you cannot point at the line it came from, leave it out; and anything unfinished in the transcript stays unfinished in section 6 — an open question, a failed command or a partly applied change must not come back as a completed result.\n\n\
Transcript markers: a `[user]` line beginning with a bracketed marker was injected by the \
runtime, not typed by the user. `[User update received while you were working` wraps a REAL \
user addition written mid-turn — include the text inside it in section 5. \
`[BACKGROUND TASK RESULT`, `[INTERNAL CONTEXT -` and `[Timer fired` are automatic notices — \
reflect their content in sections 6-7 where relevant, but do not count them as user messages.\n\n\
Keep file paths, commands, identifiers and code references EXACT. Be dense and factual; no preamble, no closing remarks.";

/// The seven numbered sections the summary prompt asks for, verbatim. A
/// generated summary must carry most of them before it may replace the
/// transcript (`accept_summary`), and a unit test asserts every title still
/// appears in `CONTEXT_SUMMARY_SYSTEM_PROMPT` so the two cannot drift.
pub(crate) const SUMMARY_SECTION_TITLES: [&str; 7] = [
    "Completed Work",
    "Decisions and Reasons",
    "Files and Identifiers",
    "Errors and Fixes",
    "User Messages",
    "Pending and Next Step",
    "Live State",
];

/// How many sections a generated summary actually carries. The prompt asks for
/// numbered headings; the English titles are checked as a fallback so a
/// heading the model reworded (or translated) still counts through its number.
/// The larger of the two wins.
pub(crate) fn summary_section_count(text: &str) -> usize {
    let numbered = text
        .lines()
        .filter(|line| {
            let trimmed = line.trim_start_matches(|c: char| matches!(c, '#' | '*' | '-' | '>' | ' '));
            let mut chars = trimmed.chars();
            matches!(chars.next(), Some('1'..='9'))
                && matches!(chars.next(), Some('.' | ')' | '、' | ':' | '．'))
        })
        .count();
    let titled = SUMMARY_SECTION_TITLES
        .iter()
        .filter(|title| text.contains(**title))
        .count();
    numbered.max(titled)
}

/// What the summary gate needs besides the answer itself.
#[derive(Default)]
pub(crate) struct SummarySource<'a> {
    /// The transcript the model was shown — every identifier the summary
    /// states is checked against exactly this text.
    pub(crate) transcript: &'a str,
    /// The summary this pass was asked to update (`None` on the first pass).
    pub(crate) previous: Option<&'a str>,
}

/// The four sections that carry the work ledger. An incremental pass may
/// extend or correct them, never drop one the previous summary carried.
const STABLE_SECTION_TITLES: [&str; 4] = [
    "Completed Work",
    "Decisions and Reasons",
    "Files and Identifiers",
    "Errors and Fixes",
];

/// Words that mark unfinished work, matched against the lowercased text.
const UNRESOLVED_MARKERS: [&str; 11] = [
    "pending",
    "next step",
    "unfinished",
    "to-do",
    "todo",
    "待办",
    "未完成",
    "下一步",
    "尚未",
    "还没",
    "接下来",
];

/// How many identifiers a summary may state that its transcript never
/// contained before the whole answer is refused.
const CONTEXT_SUMMARY_MAX_UNGROUNDED_IDENTIFIERS: usize = 2;

fn mentions_unresolved(text: &str) -> bool {
    let lower = text.to_lowercase();
    UNRESOLVED_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
}

/// The literals a summary states: everything inside backticks, every
/// snake_case word, file name and multi-segment path. Plain prose is
/// deliberately not collected — it is paraphrase, not a claim about the record.
fn summary_identifiers(summary: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (index, part) in summary.split('`').enumerate() {
        let inside = index % 2 == 1;
        for token in part.split(|c: char| {
            !(c.is_alphanumeric() || matches!(c, '_' | '.' | '-' | '/'))
        }) {
            let chars = token.chars().count();
            if chars < 3 || token.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if inside || looks_like_a_literal(token) {
                out.push(token.to_string());
            }
        }
    }
    out
}

fn looks_like_a_literal(token: &str) -> bool {
    if token.chars().count() < 4 {
        return false;
    }
    if token.contains('_') && token.chars().any(|c| c.is_ascii_alphabetic()) {
        return true;
    }
    if let Some((stem, ext)) = token.rsplit_once('.') {
        if !stem.is_empty()
            && (2..=4).contains(&ext.chars().count())
            && ext.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && ext.chars().all(|c| c.is_ascii_alphanumeric())
        {
            return true;
        }
    }
    if token.contains('/') {
        // Every solid segment must look like a name, so `and/or` never
        // qualifies while `src/api/billing` does.
        let segments = token
            .split('/')
            .filter(|segment| segment.chars().count() >= 3)
            .count();
        return segments >= 2;
    }
    false
}

/// Does the transcript contain this literal? A qualified or compound literal
/// counts as grounded when each of its solid parts appears — the transcript may
/// carry `llm_complete` and `context` separately while the summary joins them
/// as `llm_complete::context`.
fn identifier_grounded(candidate: &str, haystack_lower: &str) -> bool {
    let lower = candidate.to_lowercase();
    if haystack_lower.contains(&lower) {
        return true;
    }
    // A trailing `:281`, `()`, `#anchor` is not the claim — the stem is.
    if let Some(stem) = lower
        .split(|c: char| matches!(c, '(' | ')' | ',' | ':' | '#' | '?' | '!' | '。'))
        .find(|part| part.chars().count() >= 3)
    {
        if haystack_lower.contains(stem) {
            return true;
        }
    }
    let parts: Vec<&str> = lower
        .split(|c: char| matches!(c, ':' | '/' | '\\' | '.'))
        .filter(|part| part.chars().count() >= 3)
        .collect();
    parts.len() > 1 && parts.iter().all(|part| haystack_lower.contains(part))
}

/// The literals a summary asserted that the transcript never contained.
///
/// A model-written summary that invents a path, symbol or file name is worse
/// than none: the next turn acts on it as fact.
pub(crate) fn ungrounded_identifiers(summary: &str, transcript: &str) -> Vec<String> {
    let haystack = transcript.to_lowercase();
    let mut checked: Vec<String> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    for candidate in summary_identifiers(summary) {
        let key = candidate.to_lowercase();
        if checked.contains(&key) {
            continue;
        }
        if !identifier_grounded(&candidate, &haystack) {
            missing.push(candidate);
        }
        checked.push(key);
    }
    missing
}

/// Does a generated answer qualify as the session summary? Everything it
/// rejects falls through to the mechanical ledger, which never loses the
/// region's facts. `length` is refused on principle: an answer cut by the
/// output cap always lost its tail — pending tasks, current work, next step.
///
/// Three deterministic checks were added on top of the shape check, each one
/// for a failure the shape check cannot see: unresolved work turned into a
/// result, a stable ledger section silently dropped on an incremental pass, and
/// identifiers that occur nowhere in the transcript the summary was written
/// from.
pub(crate) fn accept_summary(
    finish_reason: &str,
    text: &str,
    source: &SummarySource<'_>,
) -> Result<String, String> {
    if finish_reason == "cancelled" {
        return Err("cancelled".to_string());
    }
    if finish_reason == "length" {
        return Err("truncated by the output cap".to_string());
    }
    let text = text.trim();
    if text.chars().count() < CONTEXT_SUMMARY_MIN_CHARS {
        return Err("degenerate answer".to_string());
    }
    if summary_section_count(text) < CONTEXT_SUMMARY_MIN_SECTIONS {
        return Err("missing sections".to_string());
    }
    if mentions_unresolved(source.transcript) && !mentions_unresolved(text) {
        return Err("unresolved work lost".to_string());
    }
    if let Some(previous) = source.previous {
        for title in STABLE_SECTION_TITLES {
            if previous.contains(title) && !text.contains(title) {
                return Err(format!("stable section dropped: {title}"));
            }
        }
    }
    let ungrounded = ungrounded_identifiers(text, source.transcript);
    if ungrounded.len() > CONTEXT_SUMMARY_MAX_UNGROUNDED_IDENTIFIERS {
        return Err(format!(
            "identifiers not in the transcript: {}",
            ungrounded.join(", ")
        ));
    }
    Ok(clip_summary(text, CONTEXT_SUMMARY_MAX_CHARS))
}

/// Clip an over-long summary while keeping BOTH ends: the head carries the
/// original intent and the file list, the tail carries sections 7-9 (pending
/// tasks, current work, next step). A plain head truncation cut exactly the
/// actionable end, silently.
pub(crate) fn clip_summary(text: &str, max_chars: usize) -> String {
    let total = text.chars().count();
    if total <= max_chars {
        return text.to_string();
    }
    let head_budget = max_chars * 3 / 5;
    let tail_budget = max_chars.saturating_sub(head_budget + 64);
    let head: String = text.chars().take(head_budget).collect();
    let head = head.rsplit_once('\n').map(|(line, _)| line).unwrap_or(&head);
    let tail: String = text
        .chars()
        .skip(total.saturating_sub(tail_budget))
        .collect();
    let tail = tail.split_once('\n').map(|(_, rest)| rest).unwrap_or(&tail);
    let omitted = total.saturating_sub(head.chars().count() + tail.chars().count());
    format!("{head}\n[… {omitted} characters omitted …]\n{tail}")
}

/// Everything the context compressor needs to run its (optional) LLM
/// summarizer. The summary call reuses the main streaming helper with every
/// UI event off: it is an internal step, never a chat turn of its own.
pub(crate) struct ContextCompressor<'a> {
    pub(crate) app: &'a AppHandle,
    pub(crate) client: &'a Client,
    pub(crate) url: &'a str,
    pub(crate) api_key: &'a str,
    pub(crate) model: &'a str,
    pub(crate) headers: &'a [(String, String)],
    pub(crate) cancelled: &'a AtomicBool,
    /// Chat session the pass belongs to — only used to attribute the summary
    /// request's own `api_requests` row to the right conversation.
    pub(crate) session_id: Option<&'a str>,
}

/// Bookkeeping threaded through a turn: how many frontend messages the
/// currently-injected summary already covers (`offset`) and the boundary
/// text recorded with it.
#[derive(Default, Clone)]
pub(crate) struct CoverageState {
    pub(crate) offset: usize,
    pub(crate) boundary: String,
}

/// Tokens the summary request itself spent. The summarizer streams with every
/// UI event off, so without this the most expensive part of a compression —
/// a full-price prompt of the whole older region — stays invisible in the
/// usage gauge; `log_summary_request` writes its own `api_requests` row for the
/// request log.
#[derive(Default, Clone, Copy)]
pub(crate) struct SummaryUsage {
    pub(crate) prompt_tokens: u64,
    pub(crate) completion_tokens: u64,
    pub(crate) cached_tokens: Option<u64>,
}

/// Result of one successful compression pass.
/// Why a compression pass runs. A window pass is size-driven and only needs
/// material to work with; a model-switch pass must also find fresh material.
#[derive(Clone, Copy)]
pub(crate) enum CompressionTrigger {
    Window,
    ModelSwitch,
}

pub(crate) struct CompressionOutcome {
    pub(crate) summary: String,
    /// Total frontend messages covered (previous offset + this pass).
    pub(crate) covered_messages: usize,
    /// Boundary text to persist alongside the summary.
    pub(crate) boundary_text: String,
    /// Real usage of the summary request (zero on the mechanical fallback).
    pub(crate) summary_usage: SummaryUsage,
}

/// Key one compression pass is archived under in the session memory scope.
/// The covered-message count keeps repeated passes over the same messages
/// replacing instead of duplicating, and keeps every earlier pass under its
/// own key.
pub(crate) fn session_archive_key(covered_messages: usize) -> String {
    format!("session-archive-{covered_messages}")
}

/// One compression pass as a session-memory entry.
///
/// `session_summaries` keeps ONE row per session, so a second pass overwrites
/// the first one's detail; the session memory map keeps every pass, and both
/// `memory` `list` and `search` (scope `session`) read it. That is what makes
/// a deep pass safe to do: the ledger the transcript was carrying — exact
/// paths, earlier instructions, the reason for a decision — stays reachable
/// after the summary that quotes it is compressed again. Keyed by the coverage
/// the pass reached, so repeated passes over the same messages replace instead
/// of duplicate.
pub(crate) fn session_archive_entry(outcome: &CompressionOutcome) -> Value {
    json!({
        "key": session_archive_key(outcome.covered_messages),
        "content": outcome.summary,
        "tags": ["compression", "session-archive"],
        "scope": "session",
    })
}

/// `api_requests.prefix_break` written for a summary request, so the
/// aggregates that mean "the newest round" (context in use, the injection
/// report) skip it and the cache breakdown can attribute it instead of
/// counting it as an ordinary prefix break.
pub(crate) const SUMMARY_REQUEST_PREFIX_BREAK: &str = "summary";

/// Record the summarizer's own request in `api_requests`.
///
/// The summary call is a full-price prompt over the whole older region, and it
/// used to be invisible in the request log: its tokens only reached the turn's
/// usage gauge. One row per summary call makes the cost of a compression, and
/// the cold prefill it pays, visible next to the rounds it was run for.
fn log_summary_request(
    app: &AppHandle,
    session_id: Option<&str>,
    model: &str,
    sr: &StreamResult,
    duration_ms: i64,
) {
    let state = app.state::<AppState>();
    let db = crate::db::lock_db(&state);
    if let Err(err) = db.execute(
        "INSERT INTO api_requests (session_id, model, response_content, finish_reason, prompt_tokens, completion_tokens, cached_tokens, duration_ms, prefix_break) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        rusqlite::params![
            session_id,
            model,
            sr.content,
            sr.finish_reason,
            sr.prompt_tokens,
            sr.completion_tokens,
            sr.cached_tokens.map(i64::from),
            duration_ms,
            SUMMARY_REQUEST_PREFIX_BREAK,
        ],
    ) {
        log_event(
            &state,
            "WARN",
            format!("context summary request not stored: {err}"),
        );
    }
}

impl ContextCompressor<'_> {
    /// Structured conversation summary via the main model. Returns `None` on
    /// cancellation, upstream failure or a degenerate answer — the caller
    /// then falls back to the mechanical line summarizer, so compression can
    /// never fail the turn.
    pub(crate) async fn summarize(
        &self,
        transcript: &str,
        existing_summary: Option<&str>,
    ) -> (Option<String>, SummaryUsage) {
        if self.cancelled.load(Ordering::SeqCst) {
            return (None, SummaryUsage::default());
        }
        let existing_block = existing_summary
            .filter(|s| !s.trim().is_empty())
            .map(|s| {
                format!(
                    "Previous summary — this is an incremental UPDATE, not a rewrite:\n\n{s}\n\n\
                     Keep sections 1-4 (Completed Work, Decisions and Reasons, Files and \
                     Identifiers, Errors and Fixes) verbatim unless this transcript corrects or \
                     extends them; keep section 5 (User Messages) and only append the new user \
                     instructions; rewrite sections 6-7 (Pending and Next Step, Live State) so \
                     they describe the state after this transcript. Do not re-word, re-order or \
                     drop a stable line.\n\n"
                )
            })
            .unwrap_or_default();
        let req_body = json!({
            "model": self.model,
            "messages": [
                { "role": "system", "content": CONTEXT_SUMMARY_SYSTEM_PROMPT },
                { "role": "user", "content": format!(
                    "{existing_block}Transcript to summarize:\n\n{transcript}"
                ) },
            ],
            "stream": true,
        });
        let started = std::time::Instant::now();
        let result = stream_llm_request(
            self.app,
            self.client,
            self.url,
            self.api_key,
            req_body,
            self.cancelled,
            StreamOptions {
                token_event: crate::events::CHAT_TOKEN,
                task_id: None,
                // The summarizer runs with every UI event off; no session needed.
                session_id: None,
                turn_id: None,
                reasoning_event: None,
                route: None,
                emit_usage: false,
                emit_tokens: false,
                emit_errors: false,
                usage_max_tokens: None,
                headers: self.headers,
                progress: None,
            },
        )
        .await;

        let sr = match result {
            Ok(sr) => sr,
            Err(err) => {
                log_event(
                    &self.app.state::<AppState>(),
                    "WARN",
                    format!("LLM context summary failed, falling back to line summary: {err}"),
                );
                return (None, SummaryUsage::default());
            }
        };
        // The summary request is a full-price prompt of its own: report the
        // real figures so a compression can always be traced to its cost.
        let usage = SummaryUsage {
            prompt_tokens: sr.prompt_tokens as u64,
            completion_tokens: sr.completion_tokens as u64,
            cached_tokens: sr.cached_tokens.map(|cached| cached as u64),
        };
        log_summary_request(
            self.app,
            self.session_id,
            self.model,
            &sr,
            started.elapsed().as_millis() as i64,
        );
        let accepted = accept_summary(
            &sr.finish_reason,
            &sr.content,
            &SummarySource {
                transcript,
                previous: existing_summary,
            },
        );
        match &accepted {
            Ok(summary) => log_event(
                &self.app.state::<AppState>(),
                "INFO",
                format!(
                    "context summary: transcript_chars={}, summary_chars={}, prompt_tokens={}, completion_tokens={}, cached_tokens={:?}",
                    transcript.chars().count(),
                    summary.chars().count(),
                    usage.prompt_tokens,
                    usage.completion_tokens,
                    usage.cached_tokens
                ),
            ),
            Err(reason) => log_event(
                &self.app.state::<AppState>(),
                "WARN",
                format!(
                    "LLM context summary rejected ({reason}: {} chars, {} section(s), finish_reason={}), falling back to line summary; its {} prompt token(s) were still spent",
                    sr.content.trim().chars().count(),
                    summary_section_count(&sr.content),
                    if sr.finish_reason.is_empty() { "(none)" } else { sr.finish_reason.as_str() },
                    usage.prompt_tokens
                ),
            ),
        }
        (accepted.ok(), usage)
    }

    /// A window-driven compression pass. See `compress_inner`.
    pub(crate) async fn compress(
        &self,
        all_messages: &mut Vec<Value>,
        keep_recent: usize,
        window_tokens: u32,
        coverage: &CoverageState,
    ) -> Option<CompressionOutcome> {
        self.compress_inner(
            all_messages,
            keep_recent,
            window_tokens,
            coverage,
            CompressionTrigger::Window,
        )
        .await
    }

    /// A mid-conversation model switch re-prefills the whole transcript on the
    /// new model, which is why it compresses at all — but re-summarizing a
    /// transcript that is already mostly summarized only compounds the loss,
    /// so this path also requires material that is NEW since the last summary.
    pub(crate) async fn compress_for_switch(
        &self,
        all_messages: &mut Vec<Value>,
        keep_recent: usize,
        window_tokens: u32,
        coverage: &CoverageState,
    ) -> Option<CompressionOutcome> {
        self.compress_inner(
            all_messages,
            keep_recent,
            window_tokens,
            coverage,
            CompressionTrigger::ModelSwitch,
        )
        .await
    }

    /// One compression pass: split the context, summarize the older region
    /// (LLM first, mechanical fallback), rebuild the message list and report
    /// the updated coverage. `None` = nothing to compress, with `*all_messages`
    /// left byte-identical to how it arrived.
    async fn compress_inner(
        &self,
        all_messages: &mut Vec<Value>,
        keep_recent: usize,
        window_tokens: u32,
        coverage: &CoverageState,
        trigger: CompressionTrigger,
    ) -> Option<CompressionOutcome> {
        // A refused pass leaves the prompt byte-identical: `compress_prepare`
        // only reads it, so nothing is rebuilt until something is actually
        // compressed, and no refusal pays a cold re-prefill any more.
        let Some(split) = compress_prepare(all_messages, keep_recent, trigger) else {
            return None;
        };

        let transcript = cap_transcript(
            &build_summary_transcript(&split.older),
            context_summary_input_chars(window_tokens),
        );
        let (llm_summary, summary_usage) = self
            .summarize(&transcript, split.existing_summary_body.as_deref())
            .await;

        let merged_summary = match llm_summary {
            Some(summary) => summary,
            None => {
                let new_lines = summarize_older_mechanically(&split.older);
                if new_lines.is_empty() {
                    // Nothing to write: the prompt keeps its original shape,
                    // exactly like a refused pass.
                    return None;
                }
                merge_summary_lines(split.existing_summary_body.as_deref(), &new_lines)
            }
        };

        let covered_messages = coverage.offset + split.covered_frontend;
        let boundary_text = if split.covered_frontend > 0 {
            split.boundary_text
        } else {
            coverage.boundary.clone()
        };

        *all_messages = rebuild_context_messages(
            split.pinned,
            Some(merged_summary.clone()),
            split.todo_block,
            split.tail_blocks,
            split.recent,
        );

        Some(CompressionOutcome {
            summary: merged_summary,
            covered_messages,
            boundary_text,
            summary_usage,
        })
    }
}

/// Token estimate for one string: ASCII at the classic ~4 chars/token, every
/// non-ASCII character as a whole token. The second rule is deliberately
/// conservative — CJK runs at roughly 1–1.5 chars/token, so a wide character
/// counts as one token and the estimate errs HIGH. For a pre-check that is
/// the safe direction: compressing a little early beats a rejected request,
/// which is exactly what a 2-3x under-count produced for Chinese prompts.
pub(crate) fn estimate_text_tokens(text: &str) -> usize {
    let mut narrow = 0usize;
    let mut wide = 0usize;
    for ch in text.chars() {
        if (ch as u32) < 0x80 {
            narrow += 1;
        } else {
            wide += 1;
        }
    }
    let per_token = TOKEN_ESTIMATE_CHARS_PER_TOKEN.max(1);
    (narrow + per_token - 1) / per_token + wide
}

/// Rough prompt size estimate in tokens, tools payload included — the `tools`
/// array is rendered before the messages in the prompt, so its JSON counts
/// toward every request. `reasoning_content` counts too: a thinking model's
/// assistant message carries it back into every later round, and leaving it
/// out put the estimate of a long DeepSeek round 1.6× below what the provider
/// actually counted (measured over 1,060 requests — the 0.9 pre-check then
/// fired only past the window it was supposed to guard). See
/// `estimate_text_tokens` for the CJK handling.
pub(crate) fn estimate_prompt_tokens(messages: &[Value], tools: &[Value]) -> usize {
    let mut tokens: usize = 0;
    for msg in messages {
        tokens += estimate_text_tokens(&content_to_text(
            msg.get("content").unwrap_or(&Value::Null),
        ));
        if let Some(reasoning) = msg.get("reasoning_content").and_then(|v| v.as_str()) {
            tokens += estimate_text_tokens(reasoning);
        }
        if let Some(calls) = msg.get("tool_calls").and_then(|v| v.as_array()) {
            for tc in calls {
                tokens += estimate_text_tokens(&tc.to_string());
            }
        }
    }
    for tool in tools {
        tokens += estimate_text_tokens(&tool.to_string());
    }
    tokens
}

/// The prompt estimate corrected by the measured scale: the provider's
/// reported `prompt_tokens` for the previous round over the estimate computed
/// for that same round. `None` (no response yet in this turn) leaves the raw
/// estimate; the scale is clamped (see `MIN_TOKEN_ESTIMATE_SCALE`) so one odd
/// usage report cannot move the pre-check threshold more than the clamp allows.
pub(crate) fn scaled_estimate(raw: usize, scale: Option<f32>) -> usize {
    match scale {
        Some(scale) if scale.is_finite() && raw > 0 => {
            ((raw as f32) * scale.clamp(MIN_TOKEN_ESTIMATE_SCALE, MAX_TOKEN_ESTIMATE_SCALE)).round()
                as usize
        }
        _ => raw,
    }
}

/// Next EWMA step of the measured scale (see [`scaled_estimate`]). Zero on
/// either side (a provider that reports no prompt usage, an empty prompt)
/// leaves the previous value alone instead of poisoning it with 0 or infinity.
pub(crate) fn next_prompt_scale(
    previous: Option<f32>,
    reported_prompt_tokens: u32,
    raw_estimate: usize,
) -> Option<f32> {
    if reported_prompt_tokens == 0 || raw_estimate == 0 {
        return previous;
    }
    let ratio = (reported_prompt_tokens as f32 / raw_estimate as f32)
        .clamp(MIN_TOKEN_ESTIMATE_SCALE, MAX_TOKEN_ESTIMATE_SCALE);
    Some(match previous {
        Some(previous) => (previous + ratio) / 2.0,
        None => ratio,
    })
}

/// Indices of the assistant messages whose `reasoning_content` a trim would
/// blank: every one older than the newest `keep_rounds` that carry a
/// non-empty one, as `(index, character count)` pairs.
fn reasoning_trim_targets(messages: &[Value], keep_rounds: usize) -> Vec<(usize, usize)> {
    let mut targets = Vec::new();
    let mut kept = 0usize;
    for (index, message) in messages.iter().enumerate().rev() {
        if message.get("role").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        let Some(reasoning) = message.get("reasoning_content").and_then(Value::as_str) else {
            continue;
        };
        if reasoning.is_empty() {
            continue;
        }
        if kept < keep_rounds {
            kept += 1;
            continue;
        }
        targets.push((index, reasoning.chars().count()));
    }
    targets
}

/// What a trim would blank right now: `(messages, characters)` of old
/// reasoning. The engine reads this before cutting, because a cut costs a
/// prefix-cache break at the oldest blanked message and is only worth it once
/// enough has accumulated (see `REASONING_TRIM_MIN_BLANKABLE_CHARS`).
pub(crate) fn blankable_reasoning(messages: &[Value], keep_rounds: usize) -> (usize, usize) {
    let targets = reasoning_trim_targets(messages, keep_rounds);
    (
        targets.len(),
        targets.iter().map(|(_, chars)| *chars).sum(),
    )
}

/// Blank the `reasoning_content` of every assistant message older than the
/// newest `keep_rounds` that carry one, returning `(blanked, characters)`.
///
/// A thinking model sends each earlier round's reasoning back with every
/// later request — measured on this repo's own traffic: 325 rounds in one
/// turn, reasoning 53% of the final 348K-token prompt. Blanking the old ones
/// removes that from every remaining round.
///
/// The field is set to an empty string and never removed: DeepSeek-family
/// providers reject an assistant message that lacks the key altogether
/// (`providers::ensure_reasoning_passthrough` injects `""` for the same
/// reason), so an empty string keeps the shape valid. Idempotent — a second
/// call on the same list finds nothing left to blank.
pub(crate) fn trim_old_reasoning(messages: &mut [Value], keep_rounds: usize) -> (usize, usize) {
    let targets = reasoning_trim_targets(messages, keep_rounds);
    let chars: usize = targets.iter().map(|(_, chars)| *chars).sum();
    for (index, _) in &targets {
        messages[*index]["reasoning_content"] = Value::String(String::new());
    }
    (targets.len(), chars)
}

/// Block-level fingerprint of one request's prompt: one hash for the `tools`
/// array and one per message, in send order.
///
/// Two requests of the same session can then be compared to say where the
/// prompt prefix first diverged — which is what decides whether the provider's
/// prefix cache hits. Keeping only the fingerprints (not the rendered prompt)
/// makes a per-session previous-request baseline cheap enough to hold in
/// memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptShape {
    pub tools: u64,
    pub blocks: Vec<u64>,
}

/// FNV-1a 64 over the block's JSON — the same hash `db::payload_fingerprint`
/// uses, kept as an integer so no hex string is allocated per block.
fn fingerprint_block(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

pub(crate) fn prompt_shape(snapshot: &Value) -> PromptShape {
    let tools = snapshot
        .get("tools")
        .map(|tools| fingerprint_block(&tools.to_string()))
        .unwrap_or(0);
    let blocks = snapshot
        .get("messages")
        .and_then(Value::as_array)
        .map(|messages| {
            // The request-only tail notes (the per-step memory pointer and
            // the compression checkpoint) ride at the very tail of the
            // request and are gone by the next round (the messages that
            // follow occupy their slots). They are appended after everything,
            // so no cache can ever hold them and they cost the prefix nothing
            // — but left in the shape they would report a prefix break on
            // every tool round.
            let mut shown = messages.len();
            while shown > 0 && is_request_only_note(&messages[shown - 1]) {
                shown -= 1;
            }
            messages[..shown]
                .iter()
                .map(|message| fingerprint_block(&message.to_string()))
                .collect()
        })
        .unwrap_or_default();
    PromptShape { tools, blocks }
}

/// Is this one of the request-only tail notes — the per-step memory pointer
/// or the compression checkpoint?
fn is_request_only_note(message: &Value) -> bool {
    message.get("role").and_then(Value::as_str) == Some("system") && {
        let content = content_to_text(message.get("content").unwrap_or(&Value::Null));
        content.starts_with(CONTEXT_MEMORY_STEP_MARKER)
            || content.starts_with(CONTEXT_COMPRESSION_CHECKPOINT_MARKER)
    }
}

/// Name of the block at `index` of the prompt, for the `prefix_break` note.
fn block_kind(message: &Value) -> &'static str {
    let role = message.get("role").and_then(Value::as_str).unwrap_or("?");
    if role == "system" {
        return "system";
    }
    let content = content_to_text(message.get("content").unwrap_or(&Value::Null));
    if content.starts_with(CONTEXT_SUMMARY_MARKER) {
        return "summary";
    }
    if content.starts_with("INTERNAL CONTEXT - ACTIVE SKILLS")
        || content.starts_with("INTERNAL CONTEXT - DYNAMICALLY LOADED SKILL")
    {
        return "skills";
    }
    if content.starts_with(CONTEXT_TODO_MARKER) {
        return "todo";
    }
    if content.starts_with(CONTEXT_TURN_MARKER) {
        return "turn";
    }
    if content.starts_with(CONTEXT_MISSION_MARKER) {
        return "mission";
    }
    if content.starts_with(CONTEXT_GOAL_MARKER) {
        return "goal";
    }
    if content.starts_with(CONTEXT_FAILURE_MARKER) {
        return "failure";
    }
    if content.starts_with(CONTEXT_BUDGET_MARKER) {
        return "budget";
    }
    match role {
        "tool" => "tool",
        "assistant" => "assistant",
        "user" => "user",
        _ => "message",
    }
}

/// Where `current` first diverges from the previous request of the session,
/// as the short token stored in `api_requests.prefix_break`: `tools` or
/// `system@0` mean the whole prompt cache is gone; `<kind>@<index>` means the
/// tokens before that block are still cached; `truncated@<n>` means the list
/// got shorter (a compression); `model` means the request went to a different
/// model. `None` — the previous prompt is a pure prefix of this one — is the
/// cache-hit case and what every appended round should report.
pub(crate) fn first_prefix_break(
    previous: &PromptShape,
    previous_model: &str,
    current: &PromptShape,
    current_model: &str,
    messages: &[Value],
) -> Option<String> {
    if previous_model != current_model {
        return Some("model".to_string());
    }
    if previous.tools != current.tools {
        return Some("tools".to_string());
    }
    // A shorter list means the history was compressed or trimmed, and that
    // check has to come BEFORE the block comparison: after a cut every block
    // behind it moves by one, so the first differing fingerprint is an
    // artifact of the shift rather than the block that changed. Measured on a
    // real database, blocks labelled `skills@1` / `system@0` this way were
    // compressions that re-prefilled the whole prompt — the label blamed the
    // layout for a cost the compressor had already paid.
    if current.blocks.len() < previous.blocks.len() {
        return Some(format!("truncated@{}", current.blocks.len()));
    }
    let common = previous.blocks.len().min(current.blocks.len());
    for index in 0..common {
        if previous.blocks[index] != current.blocks[index] {
            let kind = messages.get(index).map(block_kind).unwrap_or("message");
            return Some(format!("{kind}@{index}"));
        }
    }
    None
}

/// Character budget for the transcript fed to the summarizer, derived from the
/// model's window instead of a fixed constant: half the window (the summary
/// has to fit the other half together with the prompt and the answer), minus
/// headroom, converted at ~1.5 chars/token — the CJK worst case — and clamped
/// into [floor, ceiling]. A 1M window still lands on the ceiling; a 32K window
/// drops from 96K to ~12K characters, which is what keeps the summary request
/// itself from being rejected on a small-window model.
pub(crate) fn context_summary_input_chars(window_tokens: u32) -> usize {
    let window = window_tokens as usize;
    let reserve = CONTEXT_SUMMARY_RESERVED_TOKENS.min(window / 4);
    let usable = (window / 2).saturating_sub(reserve);
    (usable * 3 / 2).clamp(
        CONTEXT_SUMMARY_MIN_INPUT_CHARS,
        CONTEXT_SUMMARY_INPUT_CHARS,
    )
}

/// Does an upstream error mean the request exceeded the model's context
/// window? Providers phrase it a dozen ways; a false positive costs one
/// harmless compression+retry, a false negative fails the turn.
pub(crate) fn is_context_overflow_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    const PATTERNS: &[&str] = &[
        "context_length_exceeded",
        "maximum context length",
        "context length exceeded",
        "context window",
        "too many tokens",
        "prompt is too long",
        "request too large",
        "payload too large",
        "exceeds the context",
        "input length exceeds",
        "token limit",
    ];
    PATTERNS.iter().any(|pattern| lower.contains(pattern))
}

/// Persist a compression outcome (summary + coverage bookkeeping) for the
/// session. Best-effort: a failed write only means the next turn replays the
/// full history (the old additive behavior).
pub(crate) fn persist_session_summary(
    state: &State<'_, AppState>,
    session_id: &str,
    outcome: &CompressionOutcome,
) {
    if let Ok(db_guard) = state.db.lock() {
        let _ = db::save_session_summary(
            &db_guard,
            session_id,
            &outcome.summary,
            outcome.covered_messages as i64,
            &outcome.boundary_text,
        );
    }
}
