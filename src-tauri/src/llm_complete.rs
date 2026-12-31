use reqwest::Client;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Manager, State};

use crate::{agents, db, mcp, skills, todos, tools, turn_guard, AppState};

fn log_event(state: &State<'_, AppState>, level: &str, message: String) {
    if let Ok(logger) = state.logger.lock() {
        logger.log(level, &message);
    }
}

/// Locks the DB and hands the connection to `f` only while interaction recording
/// is on. `save_interaction_log` drops the row anyway when it is off, so taking
/// the single writer connection for a no-op would only serialize the turn's own
/// history writes against it.
fn with_interaction_db(state: &AppState, f: impl FnOnce(&rusqlite::Connection)) {
    if !db::log_interactions() {
        return;
    }
    if let Ok(db) = state.db.lock() {
        f(&db);
    }
}

/// Union of the `loaded_skills` recorded across the conversation history, in
/// first-seen order (deterministic, so the injected prompt prefix stays stable
/// across turns). The UI records these names explicitly per message; nothing
/// is inferred from message text.
fn collect_loaded_skills(messages: &[ChatMessage]) -> Vec<String> {
    let mut loaded: Vec<String> = Vec::new();
    for m in messages {
        let Some(names) = &m.loaded_skills else {
            continue;
        };
        for name in names {
            let name = name.trim();
            if !name.is_empty() && !loaded.iter().any(|existing| existing == name) {
                loaded.push(name.to_string());
            }
        }
    }
    loaded
}

/// Append the re-injected full-instructions block for a skill that is active
/// in the session. The `--- Skill: <name> ---` framing is kept stable to avoid
/// invalidating cached prompt prefixes.
fn push_loaded_skill_block(
    out: &mut String,
    skill: &skills::Skill,
    skill_dir: &Path,
    skill_file: &Path,
) {
    let cmd_constraint = if skill.allowed_commands.is_empty() {
        String::new()
    } else {
        format!(
            "\n[Preferred commands for this skill: {}]\n",
            skill.allowed_commands.join(", ")
        )
    };
    out.push_str(&format!(
        "\n\n--- Skill: {} ---\n[Skill root: {}]\n[Skill file: {}]\n{}{}",
        skill.name,
        skill_dir.display(),
        skill_file.display(),
        cmd_constraint,
        skill.system_prompt
    ));
}

// ─── Chat ────────────────────────────────────────────────────────────────────



/// The most recent user message as plain text (empty when there is none).
fn last_user_text(messages: &[ChatMessage]) -> String {
    messages
        .iter()
        .rev()
        .find(|message| message.role == "user")
        .map(|message| content_to_text(&message.content))
        .unwrap_or_default()
}

/// The user messages before the newest one, oldest first and at most
/// `count` of them — the topic a bare follow-up ("继续", "把它改一下") is
/// still about.
///
/// A *run* of short follow-ups inherits from a predecessor that is itself
/// topic-less, so one message back was not always far enough; the hint takes
/// the newest of these it needs (`hint_query`), this only gathers them.
fn previous_user_texts(messages: &[ChatMessage], count: usize) -> Vec<String> {
    let mut texts: Vec<String> = Vec::new();
    let mut skipped_newest = false;
    for message in messages.iter().rev() {
        if message.role != "user" {
            continue;
        }
        if !skipped_newest {
            skipped_newest = true;
            continue;
        }
        let text = content_to_text(&message.content);
        if text.trim().is_empty() {
            continue;
        }
        texts.push(text);
        if texts.len() >= count {
            break;
        }
    }
    texts.reverse();
    texts
}

/// Skill names the newest user message invokes explicitly as `{skill:<name>}`,
/// in first-seen order. Auto-loading them makes the skill active (full
/// instructions + its tools) before the round runs, instead of waiting for a
/// `use_skill` call.
fn explicit_skill_invocations(messages: &[ChatMessage]) -> Vec<String> {
    let text = last_user_text(messages);
    let mut names: Vec<String> = Vec::new();
    let mut cursor = 0;
    while let Some(rel) = text[cursor..].find("{skill:") {
        let body_start = cursor + rel + "{skill:".len();
        let Some(end_rel) = text[body_start..].find('}') else {
            break;
        };
        let end = body_start + end_rel;
        let name = text[body_start..end].trim();
        if !name.is_empty() && !names.iter().any(|existing| existing == name) {
            names.push(name.to_string());
        }
        cursor = end + 1;
    }
    names
}

/// Answer-level control markers (`[goal:DONE]`, `[WAIT_EVT: …]`) only count
/// when they end the reply, after its last non-whitespace character. The
/// model is told to write them there; an occurrence anywhere else is the
/// model *writing about* the marker (quoting the rule, showing it in a code
/// block) and must stay text — it must neither end the turn nor be cut out.
/// Whether the reply ends with the goal-loop end marker. Only a marker in
/// the trailing position counts.
fn trailing_goal_marker(content: &str) -> bool {
    content.trim_end().ends_with(GOAL_DONE_MARKER)
}

/// Whether the reply ends with either control marker: the goal loop's end
/// marker, or a `[WAIT_EVT: …]` declaration.
fn has_trailing_control_marker(content: &str) -> bool {
    trailing_goal_marker(content) || wait_evt_reason(content).is_some()
}

/// The reason carried by a trailing `[WAIT_EVT: …]` marker, when the model
/// declared that the unfinished goals are waiting on an external event
/// instead of being blocked. The marker must close the reply; its body runs
/// to the last `]`, so the reason itself may contain brackets. An empty body
/// degrades to a generic phrase, so the suspension notice never prints a
/// dangling colon.
fn wait_evt_reason(content: &str) -> Option<String> {
    let trimmed = content.trim_end();
    if !trimmed.ends_with(']') {
        return None;
    }
    // The marker must be the whole tail and the only one in the reply: its
    // prefix is the first and the last before the closing bracket. A second
    // occurrence — two complete markers at the tail (`[WAIT_EVT: a]
    // [WAIT_EVT: b]`), or the model quoting the syntax before using it —
    // means the text is *about* markers, so none of it is read as control.
    let body_end = trimmed.len() - 1;
    let start = trimmed.find(WAIT_EVT_PREFIX)?;
    let body_start = start + WAIT_EVT_PREFIX.len();
    if trimmed[body_start..body_end].contains(WAIT_EVT_PREFIX) {
        return None;
    }
    let reason = trimmed[body_start..body_end].trim();
    Some(if reason.is_empty() {
        "an external event".to_string()
    } else {
        reason.to_string()
    })
}

/// Remove the answer-level control marker (goal loop or WAIT_EVT) from a
/// finished reply, when it ends the reply. Markers elsewhere in the text are
/// prose and are kept. An unterminated `[WAIT_EVT:` at the tail is left
/// alone (a marker that never closed is not a marker).
fn strip_control_markers(text: &str) -> String {
    let trimmed = text.trim_end();
    let head = if let Some(head) = trimmed.strip_suffix(GOAL_DONE_MARKER) {
        head
    } else if wait_evt_reason(trimmed).is_some() {
        &trimmed[..trimmed.find(WAIT_EVT_PREFIX).unwrap_or(0)]
    } else {
        trimmed
    };
    head.trim_end().to_string()
}

#[cfg(test)]
mod tests;

mod background;
mod conclusion;
mod context;
mod engine;
mod tool_call;

pub(crate) use self::background::*;
pub(crate) use self::conclusion::*;
pub(crate) use self::context::*;
pub(crate) use self::engine::*;
pub(crate) use crate::llm_client::*;
pub(crate) use self::tool_call::*;


const CONTEXT_COMPRESSION_THRESHOLD: f32 = 0.8;
/// Ceiling of the verbatim keep-window, in messages. The count actually used
/// is size-aware (`context::deeper_keep_recent`): a fixed count ignores how
/// big the messages are, and twelve tool-heavy rounds can be most of the
/// window — which is why a pass used to land just under the trigger and the
/// next round fired again, paying a second summary call AND a second full
/// re-prefill after the summary re-rendered the prompt.
const CONTEXT_KEEP_RECENT_MESSAGES: usize = 12;
/// Floor of the size-aware keep-window: the live round (the user's current
/// instruction plus the tool round it produced) survives verbatim, so a deep
/// pass never summarizes away the work in flight.
const CONTEXT_KEEP_MIN_TOKENS: usize = 6_000;
/// A pass keeps about 1/N of the compressible text verbatim and summarizes the
/// rest, so ONE pass lands deep enough that the following rounds do not trip
/// the trigger again. The divisor applies to the history, not to the whole
/// prompt: the static head (system, tools, pinned blocks) cannot be compressed
/// and must not inflate the keep-window.
const CONTEXT_KEEP_SHRINK_DIVISOR: usize = 3;
/// Keep-window for the reactive compression — a provider that hard-rejected
/// the request as over-window needs a much smaller tail than the predictive
/// path, because the retry must fit whatever the cap actually is.
const CONTEXT_REACTIVE_KEEP_RECENT_MESSAGES: usize = 6;
const CONTEXT_SUMMARY_MARKER: &str = "INTERNAL CONTEXT - SESSION SUMMARY";
/// Framing line under the marker, mirroring Claude Code's compact user
/// message ("This session is being continued from a previous conversation…").
/// The marker stays the FIRST line so `extract_summary_body` keeps parsing
/// both new and legacy rows.
const CONTEXT_SUMMARY_CONTINUATION_PREFIX: &str = "[This session is being continued from a previous conversation that ran out of context. The summary below covers the earlier portion of the conversation.]";
/// Legacy archive pointer (framing generation 3), no longer rendered: the
/// current generation's pointer is `CONTEXT_SUMMARY_VERIFY_NOTE`, which
/// names the archive keys and the transcript tool in one normative line.
/// This constant stays because `extract_summary_body` peels it from rows
/// written before that generation — the compressed portion was archived in
/// the session memory scope (one entry per pass, keys
/// `session-archive-<covered>`), and a detail the summary dropped — an exact
/// path, an earlier instruction, the reason for a decision — was one
/// `memory search` away instead of guessed or re-derived.
const CONTEXT_SUMMARY_ARCHIVE_NOTE: &str = "[The compressed portion is also archived in this session's memory: action `list` or `search` with scope `session`, keys starting `session-archive-`. When the summary is missing a detail you need, look it up there instead of guessing or re-deriving it.]";
/// Legacy transcript-recall pointer (framing generation 4), no longer
/// rendered: `CONTEXT_SUMMARY_VERIFY_NOTE` carries the same pointer
/// normatively after the summary body. Kept because a new line generation
/// keeps every row written before it parseable — `extract_summary_body`
/// peels one prefix per generation and still strips this note from rows
/// written before the verify note existed.
const CONTEXT_SUMMARY_RECALL_NOTE: &str = "[The messages this summary replaced are still stored verbatim for this session: call the `history_recall` tool — action `grep` with a query, or action `read` with an id — when a detail is missing here or in the archive.]";
/// Current framing generation's recall pointer, rendered AFTER the summary
/// body (the last line of the summary message, closest to the kept window).
///
/// The two notes above are conditional ("when a detail is missing"), which a
/// model that sees only the summary cannot evaluate — after a cut it has no
/// way to tell what the summary dropped. This one is normative and names a
/// first move (`history_recall` action `recent`) beside the archive keys.
/// `extract_summary_body` peels it as a suffix so it is never re-fed to the
/// next summarizer; the two older notes stay in that peel list only so rows
/// written before this generation still parse.
const CONTEXT_SUMMARY_VERIFY_NOTE: &str = "[The summary above is a lossy record of earlier messages in this session. Before you rely on an earlier instruction, path, command, number or decision, verify it from the stored transcript instead of trusting the summary: call the `history_recall` tool — action `recent` lists this session's stored messages and their ids, `read` returns an id or a `start`/`end` range verbatim, `grep` searches by text or a regular expression — or read the `session-archive-*` entries in `memory` scope `session`.]";
/// Marks the backend continuation nudge pushed after a mid-turn compression.
/// A user-role message (strict gateways reject mid-conversation `system`
/// turns), but never part of the UI history — `is_frontend_user_message`
/// excludes it from coverage counting.
const CONTEXT_CONTINUE_MARKER: &str = "INTERNAL CONTEXT - CONTEXT COMPRESSED";
const CONTEXT_TODO_MARKER: &str = "INTERNAL CONTEXT - ACTIVE TODO LIST";
/// Per-turn notes — explicit invocation, the agent pick, "no sub-agents needed"
/// — sit at the tail of the request, so the system prompt stays byte-identical
/// between turns and the provider's prefix cache survives.
const CONTEXT_TURN_MARKER: &str = "INTERNAL CONTEXT - THIS TURN";
/// The per-step memory pointer: a request-only `system` note appended after
/// every tool round, holding the titles of the memories that match the step
/// that just ran (see `tools::memory::build_round_memory_hint`). It is never
/// added to `all_messages`, so it neither enters the stored history nor
/// accumulates — and because it rides at the very tail of the request, the
/// cached prefix is untouched.
const CONTEXT_MEMORY_STEP_MARKER: &str = "INTERNAL CONTEXT - THIS STEP'S MEMORY";
/// The compression checkpoint: a request-only `system` note appended at the
/// tail of the requests that follow a compression pass (see
/// `context::render_compression_checkpoint`). It carries the imperative the
/// two pointer lines inside the summary framing cannot — after a cut the model
/// sees only the summary, so "when a detail is missing" never fires — and it
/// names a first move it can execute without guessing: `history_recall` action
/// `recent`, `read` or `grep`, plus the archive key the pass wrote. Never
/// added to `all_messages` (no stored history, no growth) and trimmed from
/// `prompt_shape` like the step note, so it cannot report a prefix break.
const CONTEXT_COMPRESSION_CHECKPOINT_MARKER: &str =
    "INTERNAL CONTEXT - CONTEXT COMPRESSION CHECKPOINT";
/// How many requests after a compression still carry the checkpoint note. Two
/// covers a model that ignores the first reminder; the note is dropped earlier
/// as soon as the model answers with a recall call (`history_recall` /
/// `memory`), so a compliant turn pays it once.
const CONTEXT_COMPRESSION_CHECKPOINT_REQUESTS: u8 = 2;
const CONTEXT_MISSION_MARKER: &str = "INTERNAL CONTEXT - MULTI-AGENT MISSION RESULTS";
/// Marks the system message that turns the last budgeted request into a
/// wrap-up request (no tools) once the turn's round / tool-call budget is
/// spent. See `turn_guard`.
const CONTEXT_BUDGET_MARKER: &str = "INTERNAL CONTEXT - TURN BUDGET";
/// Answer used when the wrap-up request produced nothing at all, so the turn
/// never ends silently.
const BUDGET_FALLBACK_ANSWER: &str =
    "The turn stopped after reaching its tool budget without a written answer. Narrow the request, or raise the limit in Settings → Advanced.";
/// Marks the wrap-up request the user asked for: the Stop button's second
/// option ("summarize, then stop") spent the turn's next request on the
/// progress summary instead of a budget limit doing it. See
/// `turn::commands::request_turn_stop_summary`.
const CONTEXT_STOP_MARKER: &str = "INTERNAL CONTEXT - USER STOPPED THIS TURN";
/// Answer used when a graceful stop produced no summary at all: the user must
/// not be left with an empty reply after pressing Stop.
const STOP_FALLBACK_ANSWER: &str =
    "Stopped at your request before a progress summary was written. The plan is kept — reply to continue from where the turn stopped.";
/// Marks the backend nudge pushed when the model tried to end the turn while
/// the session's todo list still has unfinished items (goal loop). A user-role
/// message excluded from frontend-history counting like the other notices.
const CONTEXT_GOAL_MARKER: &str = "INTERNAL CONTEXT - GOAL LOOP";
/// Marks the backend nudge pushed when a turn wrote only scratch files under
/// `.data/tmp` and no deliverable in a project folder.
const CONTEXT_DELIVERABLE_MARKER: &str = "INTERNAL CONTEXT - DELIVERABLE";
/// Marks the backend nudge pushed when a final answer follows a tool round
/// that had a failed call and no open todo plan keeps the turn going (the goal
/// loop covers that case). A user-role message excluded from frontend-history
/// counting like the other notices.
const CONTEXT_FAILURE_MARKER: &str = "INTERNAL CONTEXT - FAILED TOOL ROUND";
/// Marks the backend nudge pushed when the response hit the provider's output
/// token cap (`finish_reason: "length"`) mid-answer.
const CONTEXT_LENGTH_MARKER: &str = "INTERNAL CONTEXT - OUTPUT TRUNCATED";
/// The explicit end-of-turn marker the model writes into its final answer to
/// conclude a goal loop (or stop while items are still open, e.g. blocked).
/// It counts only as the last non-whitespace of the reply (see
/// `trailing_goal_marker`). Keep in sync with the goal-loop prompt wording
/// below and with `src/turnMarkers.ts`.
const GOAL_DONE_MARKER: &str = "[goal:DONE]";
/// Inline marker through which the model declares that the unfinished todo
/// items are waiting on an external event the app cannot schedule. The turn
/// ends and the goal loop stays suspended until the next turn (timer fire or
/// user message). Variable length: `[WAIT_EVT: what is being waited on]`,
/// closing the reply; the reason runs to the last `]`. Keep in sync with
/// `WAIT_EVT_MARKER` in `src/turnMarkers.ts`.
const WAIT_EVT_PREFIX: &str = "[WAIT_EVT:";
/// Upper bound of goal-loop continuations per turn. Each one spends a round
/// anyway, but a model that keeps answering without working must not loop
/// forever even with an unlimited round budget.
const GOAL_LOOP_MAX_NUDGES: u32 = 4;
/// Upper bound of failed-round nudges per turn — pushed when a final answer
/// follows a tool round that had a failed call and no open todo plan keeps the
/// turn going (the goal loop covers that case). One nudge: the model gets to
/// retry the call properly, take another route, or say what is blocking it,
/// and a reply that is still a final answer then ends the turn.
const FAILURE_LOOP_MAX_NUDGES: u32 = 1;
/// Upper bound of continuation requests after a `length` truncation.
const MAX_LENGTH_CONTINUES: u32 = 2;
const CONTEXT_SUMMARY_MAX_LINES: usize = 120;
/// Hard cap on a generated (LLM) summary. Dense output; cutting further is
/// the sign the summarizer ignored the prompt — better a truncated summary
/// than an unbounded one.
const CONTEXT_SUMMARY_MAX_CHARS: usize = 8_000;
/// Degenerate-output guard for the LLM summary: shorter answers are treated
/// as a failure and the mechanical fallback runs instead.
const CONTEXT_SUMMARY_MIN_CHARS: usize = 80;
/// Upper bound (characters) of the transcript fed to the LLM summarizer,
/// ≈ 24k tokens at ~4 chars/token — roughly half of a 200K-class window. The
/// effective budget scales with the model window
/// (`context_summary_input_chars`); this is only its ceiling. The mechanical
/// fallback is bounded by `CONTEXT_SUMMARY_MAX_LINES` instead.
const CONTEXT_SUMMARY_INPUT_CHARS: usize = 96_000;
/// Floor of that budget, so a small-window model still gets a usable
/// transcript instead of an empty one.
const CONTEXT_SUMMARY_MIN_INPUT_CHARS: usize = 4_000;
/// Headroom subtracted from half the window when deriving the transcript
/// budget: the summary prompt, the previous summary and the answer.
const CONTEXT_SUMMARY_RESERVED_TOKENS: usize = 8_192;
/// How many of the seven numbered sections a generated summary must carry
/// before it may replace the transcript. Anything less falls back to the
/// mechanical ledger rather than losing whole topics silently. Five of seven
/// is the bar: the ledger (completed work, files, decisions) is what a later
/// turn cannot re-derive, while a thin narrative section costs little.
const CONTEXT_SUMMARY_MIN_SECTIONS: usize = 5;
/// Compression passes per turn. Past this the bulk that remains is static
/// (system prompt + tool definitions) and another summary call buys nothing;
/// the reactive recovery path keeps its own single-use flag and is exempt.
const CONTEXT_MAX_COMPRESSIONS_PER_TURN: u32 = 2;
/// A pass must have at least this much to summarize. Rewriting the whole
/// prompt — one summary call plus a cold re-prefill — for one or two
/// aged-out messages costs more than it saves.
const CONTEXT_MIN_COMPRESS_MESSAGES: usize = 4;
/// How many covered frontend messages the persisted boundary records. One
/// anchor is a prefix compare against a single message, which a repeated
/// short message ("继续") can satisfy at the WRONG index; several anchors pin
/// the role/text sequence, so a coverage count that drifted fails to verify.
const CONTEXT_BOUNDARY_ANCHORS: usize = 3;
/// Separator between the anchors inside `session_summaries.boundary_text`.
/// Rows written before the anchors existed carry a single anchor with no
/// separator and keep verifying through the same code path.
const CONTEXT_BOUNDARY_SEPARATOR: char = '\u{1f}';
/// A model switch re-summarizes only when at least this many frontend
/// messages accrued since the last summary. Switching back and forth used to
/// re-summarize an already-summarized summary on every switch — each pass
/// lossy — to save a re-prefill of a handful of messages.
const CONTEXT_SWITCH_MIN_NEW_MESSAGES: usize = 2;
/// Per-message budget in the summary transcript (user/assistant text).
const CONTEXT_LEDGER_MSG_CHARS: usize = 2_000;
/// Tool-result preview kept in the tool ledger / mechanical summary.
const CONTEXT_LEDGER_RESULT_CHARS: usize = 200;
/// Tool-argument preview kept in the tool ledger.
const CONTEXT_LEDGER_ARG_CHARS: usize = 120;
/// ASCII characters per token for the prompt-size estimate (≈4 for English
/// and code). Non-ASCII text runs far denser (~1–1.5 chars/token for CJK), so
/// `estimate_text_tokens` charges one token per wide character instead of
/// dividing — the estimate is then conservative rather than 2-3x too low,
/// which is what made the pre-check blind to Chinese prompts.
const TOKEN_ESTIMATE_CHARS_PER_TOKEN: usize = 4;
/// Clamp on the measured scale between a provider's reported `prompt_tokens`
/// and our own estimate for the same request (see `scaled_estimate`). Fitted
/// estimates (reasoning included) land around 1.0–1.2; the band tolerates a
/// different tokenizer without letting one odd usage report move the
/// pre-check threshold by more than this.
const MIN_TOKEN_ESTIMATE_SCALE: f32 = 0.8;
const MAX_TOKEN_ESTIMATE_SCALE: f32 = 2.5;
/// Gate for trimming replayed reasoning (`config::reasoning_replay_keep_rounds`
/// → `context::trim_old_reasoning`): below this prompt estimate the trim is
/// skipped entirely — the turn is too short for the prefix re-prefill a trim
/// costs to pay for itself.
const REASONING_TRIM_MIN_PROMPT_TOKENS: usize = 60_000;
/// …and the cut itself waits until at least this many characters of old
/// reasoning have accumulated. Batching the cuts (roughly every 8 rounds at
/// this repo's own traffic: ~600 reasoning tokens a round) is what amortises
/// the re-prefill of everything after the oldest blanked message.
const REASONING_TRIM_MIN_BLANKABLE_CHARS: usize = 20_000;
/// Predictive pre-check trigger, as a fraction of the context window. Fires
/// before a request whose estimated prompt already approaches the cap.
const CONTEXT_PRECHECK_RATIO: f32 = 0.9;
const DEFAULT_MODEL_MAX_TOKENS: u32 = 524_288;

/// Wrapper around text the user pushed into a running turn. It has to read as
/// a NEW user instruction, not as an internal note: some OpenAI-compatible
/// gateways reject `system` messages that appear mid-conversation, and a
/// `user` message is what this actually is.
const MID_TURN_INJECTION_PREFIX: &str =
    "[User update received while you were working — treat this as a new user message and adjust the current work if it changes anything]";

// ── Background tool tasks ───────────────────────────────────────────────────

/// Control tool the model uses to list / wait for / fetch / cancel tasks.
const BACKGROUND_TOOL_NAME: &str = "background_task";
/// Upper bound on simultaneously running background tasks per session. Beyond
/// this the model is told to wait or cancel instead of piling up processes.
const BACKGROUND_MAX_CONCURRENT: usize = 4;
/// `run_shell` (direct) requires an explicit `timeout_seconds`; a tool without
/// one — an MCP call — gets this bound when it runs in the background, where
/// the slow case is the norm.
const BACKGROUND_DEFAULT_TIMEOUT_SECS: i64 = 600;
/// One hold round waits at most this long for results.
const BACKGROUND_HOLD_WAIT_SECS: u64 = 120;
/// How many times a turn may be held open for background results before the
/// remaining tasks are cancelled and the answer is delivered as-is.
///
/// It has to cover a task's own budget: the old ceiling of 3 rounds (360 s)
/// cancelled work that was still well inside its timeout — a background MCP
/// call gets 600 s and a background `run_shell` up to 3600 s (its
/// `timeout_seconds` ceiling), so 30 rounds of 120 s is the longest a task can
/// possibly use. The wait ends the moment nothing is running; the rounds are a
/// ceiling, not a fixed delay.
const BACKGROUND_HOLD_MAX_ROUNDS: u32 = 30;
/// Prefix of an injected result. It must read as tool output, not as a new
/// user request, or the model starts answering a message nobody wrote.
const BACKGROUND_RESULT_PREFIX: &str =
    "[BACKGROUND TASK RESULT — delivered automatically. This is the output of a tool you started earlier, NOT a new user request.]";

/// What `chat_completion` answers once a turn was admitted.
///
/// The invoke used to stay pending for the whole turn, so its *rejection* was
/// the only sign that nothing had started — a caller wanting to retry an
/// automatic continuation could only infer that from an empty transcript. The
/// start is its own answer now, in milliseconds, and the turn runs detached.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum StartOutcome {
    /// The turn is published and running; every `chat-*` event carries this id.
    Started { turn_id: String },
    /// `max_concurrent_turns` conversations are already running, so nothing
    /// started and nothing was superseded: retry once a slot frees up.
    ///
    /// Carries the sentence the rejection used to say, so the wire keeps one
    /// copy of that prose (here) instead of the webview writing a second one
    /// that could drift from what the log and the CLI report.
    Admission {
        running: usize,
        limit: u32,
        message: String,
    },
}

impl StartOutcome {
    /// The sentence a refusing outcome would have been as a rejected invoke.
    pub(crate) fn refusal_message(&self) -> String {
        match self {
            StartOutcome::Started { .. } => String::new(),
            StartOutcome::Admission { message, .. } => message.clone(),
        }
    }
}

/// How the turn's base is published, i.e. what the caller may do to a session
/// that already runs a turn.
///
/// The window's own turn starts over in its session. A caller from outside the
/// window (the IPC bridge) reserved the session first with
/// `begin_turn_exclusive` and may only replace **that reservation**: a
/// different turn in the session means the person typing there got there first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Startup {
    /// The window's own turn: a turn of the same session is superseded.
    Window,
    /// A turn that already reserved the session under this turn id.
    Reserved,
}

/// The conversation a turn continues, read from the transcript itself.
///
/// The webview used to send every message it held on each turn. Once a
/// conversation had a few thousand rows that was several megabytes through the
/// IPC on the switch that opened it and again on every turn that followed —
/// serialized, parsed and mapped on both sides, for rows the backend already
/// has. The database is the same transcript either way, so it is read here: one
/// scan, no serialization, and one mapping (`crate::turn_context`) shared with
/// the plugin bridge.
///
/// The result has to end with the user message that started this turn — a
/// context without it would answer the previous question again.
fn read_turn_context(
    state: &State<'_, AppState>,
    session_id: &str,
    up_to_row_id: i64,
) -> Result<Vec<ChatMessage>, String> {
    let rows = {
        let db = state
            .db
            .lock()
            .map_err(|_| "database lock poisoned".to_string())?;
        db::query_turn_context(&db, session_id, up_to_row_id)
            .map_err(|err| format!("could not read the conversation: {err}"))?
    };
    let messages = crate::turn_context::build_messages(&rows);
    match messages.last() {
        Some(last) if last.role == "user" => Ok(messages),
        _ => Err(
            "could not read the conversation to answer from: this turn's message is no longer in the transcript (was it deleted?)"
                .to_string(),
        ),
    }
}

/// Thin command wrapper: the turn itself plus turn-end cleanup that must run
/// on EVERY path — serve processes of THIS session are stopped and their
/// whole process trees verified dead, so a `run_shell` serve child never
/// outlives the turn that spawned it (see `ServeRegistry::shutdown_session`).
pub(crate) async fn chat_completion(
    app: AppHandle,
    messages: Vec<ChatMessage>,
    skill_ids: Vec<String>,
    session_id: String,
    model_override: Option<String>,
    use_agents: Option<bool>,
    // Automatic planning, independent of `use_agents`. Absent means the default
    // (on), so an old client keeps planning exactly as before.
    auto_plan: Option<bool>,
    embedded_agent_ids: Option<Vec<String>>,
    // Composer `#` sub-workspace for a session's FIRST turn: the folder this
    // conversation's file tools are confined to. Frozen into
    // `session_meta.sub_workspace` by the first send and read back by every
    // later turn, so a hand-crafted later call cannot widen or move it.
    sub_workspace: Option<String>,
    // Id the UI minted for this turn. Echoed on every `chat-*` event so a turn
    // that is still winding down after Stop cannot drive the turn that
    // replaced it.
    turn_id: Option<String>,
    // Where this turn's context ends in the stored transcript — the user row the
    // window wrote before sending. `Some` makes the backend read the
    // conversation itself instead of receiving every row over the IPC; `None`
    // keeps the older contract (the plugin bridge hands over its messages).
    context_row_id: Option<i64>,
    // The turn was dictated in the voice capsule (`voiceInput: true` on the
    // wire). Voice-originated turns apply the humanization layer by default
    // and carry a short-reply note in the prompt tail; typed turns are
    // untouched.
    voice_input: Option<bool>,
    // Who is starting this turn — see [`Startup`]. Passed positionally, not on
    // the wire: the command wrapper in `ipc::chat` is the only `Window` caller.
    startup: Startup,
    state: State<'_, AppState>,
) -> Result<StartOutcome, String> {
    let turn_id = turn_id.unwrap_or_default();

    // Resolve the context before the turn is published: a transcript that cannot
    // be read must refuse the send instead of starting a turn with no history.
    let messages = match context_row_id {
        Some(row_id) => read_turn_context(&state, &session_id, row_id)?,
        None => messages,
    };

    // Publish the turn base BEFORE any side effect: this supersedes a previous
    // turn of the SAME session (its cancel flag goes permanently true) — or, for
    // `Startup::Reserved`, replaces this caller's own reservation and refuses a
    // session somebody else took — and enforces the concurrency limit. A refused
    // turn must not cancel the maintenance pass or claim the sleep lock. Turns of
    // OTHER sessions are never touched — they keep running in the background.
    // The configuration is frozen into the base here; the turn never re-reads
    // live config.
    let mut config = crate::util::lock_recover(&state.config).clone();
    // Plan mode is per conversation (`session_meta.plan_mode`): fold it into
    // this turn's frozen copy only. The live config never carries it, so a
    // mid-turn toggle cannot change the tools of a turn that is already
    // running — it applies from the next turn on. Research mode
    // (`session_meta.research_mode`) is folded the same way.
    if let Ok(db) = state.db.lock() {
        config.plan_mode = crate::db::get_session_plan_mode(&db, &session_id);
        config.research_mode = crate::db::get_session_research_mode(&db, &session_id);
    }
    let from_voice = voice_input.unwrap_or(false);
    if from_voice {
        // A voice-originated turn applies the humanization layer by default:
        // the answer is heard in the capsule, and a flat product tone costs
        // more there than the humanization switch the user may have turned
        // off for typed chats. Only this turn's frozen copy is touched; the
        // live config is left as the user set it.
        config.voice.enabled = true;
    }
    let model = model_override
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or(&config.model)
        .to_string();
    let started = match startup {
        Startup::Window => state.begin_turn(app.clone(), &session_id, &turn_id, &model, config),
        Startup::Reserved => state.adopt_turn(app.clone(), &session_id, &turn_id, &model, config),
    };
    let turn = match started {
        Ok(turn) => turn,
        // Nothing ran and nothing was cancelled: the caller retries when a slot
        // is free. Every other refusal is an error, not an outcome.
        // The refusal renders the user-facing sentence itself (and
        // `StartRefused`'s `Display` delegates to it), so it is formatted rather
        // than rebuilt: a second `Admission { running, limit }` had to be kept in
        // step with the one the registry produced for no gain.
        Err(err @ crate::turn::StartRefused::Refused(crate::turn::Refusal::Admission {
            running,
            limit,
        })) => {
            return Ok(StartOutcome::Admission {
                running,
                limit,
                message: err.to_string(),
            });
        }
        Err(err) => return Err(err.to_string()),
    };

    // From here the turn runs on its own task: this call answers *whether* it
    // started and the transcript arrives on the events. A webview that reloads
    // mid-answer — or a plugin that asked and moved on — no longer decides
    // whether the turn survives.
    tauri::async_runtime::spawn(run_turn_task(
        app,
        messages,
        skill_ids,
        session_id,
        model_override,
        use_agents,
        auto_plan,
        embedded_agent_ids,
        sub_workspace,
        from_voice,
        turn,
    ));
    Ok(StartOutcome::Started { turn_id })
}

/// One turn's whole life, on the task that owns it.
///
/// This used to be the body of the `chat_completion` invoke; it is a function of
/// its own so that invoke can answer immediately (see [`StartOutcome`]).
async fn run_turn_task(
    app: AppHandle,
    messages: Vec<ChatMessage>,
    skill_ids: Vec<String>,
    session_id: String,
    model_override: Option<String>,
    use_agents: Option<bool>,
    auto_plan: Option<bool>,
    embedded_agent_ids: Option<Vec<String>>,
    sub_workspace: Option<String>,
    // The turn was dictated in the voice capsule: `run_chat_turn` renders the
    // short-reply note into the prompt tail for it.
    from_voice: bool,
    turn: std::sync::Arc<crate::turn::LlmTurn>,
) {
    let state = app.state::<AppState>();
    // From here on this future IS the turn: the token lives exactly as long as
    // this task does, so a turn that dies without reaching its cleanup (a
    // dropped future, a panic the backstop misses) is recognisable as
    // abandoned and its concurrency slot can be reclaimed.
    let _liveness = turn.claim_liveness();
    // Backstop for the unpublish + terminal emit below, installed before
    // anything else can panic: a base that outlives its work keeps a permanent
    // Running badge, a Stop pointing at nothing and its concurrency slot.
    let mut end_guard = crate::turn::TurnEndGuard::new(app.clone(), turn.clone());

    // The user's own turn always wins over the background evolution
    // maintenance pass: stop it before this turn starts working. The
    // maintenance turn uses a separate slot, so this is an explicit hand-off
    // rather than the registry's same-session supersede rule.
    crate::evolution_maintenance::cancel(&state);

    // This turn keeps the system awake (a long streaming answer or a slow
    // sub-agent mission is exactly the kind of idle-looking stretch during
    // which Windows/macOS would suspend the machine). RAII: released on every
    // exit path — final answer, upstream error, Stop — and only after the
    // turn-end cleanup below finished. Ref-counted, so parallel sessions each
    // hold their own claim.
    let sleep_guard = app.state::<crate::timer::SleepLock>().acquire();

    // `+agent` roles are frozen on the session's FIRST request. The composer
    // only offers the popup while the transcript is empty, and this guard
    // repeats the rule in the backend, so a retry or a hand-crafted call cannot
    // attach a role halfway through a conversation. The snapshot is what every
    // later turn reads, so editing or deleting the agent definition afterwards
    // leaves this session untouched.
    if let Some(ids) = embedded_agent_ids.as_deref().filter(|ids| !ids.is_empty()) {
        let first_turn = !messages.iter().any(|m| m.role == "assistant");
        if first_turn {
            let roles = agents::snapshot_embedded_roles(&state.agents_config_path, ids);
            if roles.is_empty() {
                log_event(
                    &state,
                    "WARN",
                    format!("no embeddable sub-agent role resolved: ids={ids:?}"),
                );
            } else {
                let names = roles
                    .iter()
                    .map(|role| role.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                match state
                    .db
                    .lock()
                    .map_err(|_| "database lock poisoned".to_string())
                    .and_then(|db| db::set_embedded_roles(&db, &session_id, &roles))
                {
                    Ok(()) => log_event(
                        &state,
                        "INFO",
                        format!(
                            "embedded sub-agent roles: session_id={session_id}, roles=[{names}]"
                        ),
                    ),
                    // A storage failure must not fail the user's turn: the
                    // message is answered without the role rather than erroring.
                    Err(err) => log_event(
                        &state,
                        "WARN",
                        format!("could not store embedded roles: session_id={session_id}, error={err}"),
                    ),
                }
            }
        } else {
            log_event(
                &state,
                "WARN",
                format!("ignored embedded roles on a non-first turn: session_id={session_id}"),
            );
        }
    }

    // The composer `#` sub-workspace is frozen by the same rule, but by
    // *first write* rather than by turn index: a session that already carries
    // one keeps it for good (the folder is part of the conversation, like the
    // model pin and the embedded roles), so a retried send, a restored window
    // or a hand-crafted call cannot move a conversation into another folder.
    // A bad name is reported and the session simply keeps the whole workspace
    // — a storage or validation failure must not fail the user's turn.
    if let Some(requested) = sub_workspace
        .as_deref()
        .map(|value| value.trim().replace('\\', "/"))
        .map(|value| value.trim_matches('/').to_string())
        .filter(|value| !value.is_empty())
    {
        let pinned = state
            .db
            .lock()
            .ok()
            .and_then(|db| db::get_sub_workspace(&db, &session_id));
        match pinned {
            Some(current) => log_event(
                &state,
                "WARN",
                format!(
                    "ignored a sub-workspace change on a pinned session: session_id={session_id}, pinned={current}, requested={requested}"
                ),
            ),
            None => {
                let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
                match crate::workspace::resolve_sub_workspace(&workspace_dir, &requested, true) {
                    Ok(_) => {
                        let stored = state
                            .db
                            .lock()
                            .map_err(|_| "database lock poisoned".to_string())
                            .and_then(|db| db::set_sub_workspace(&db, &session_id, &requested));
                        match stored {
                            Ok(()) => log_event(
                                &state,
                                "INFO",
                                format!(
                                    "session sub-workspace pinned: session_id={session_id}, folder={requested}"
                                ),
                            ),
                            Err(err) => log_event(
                                &state,
                                "WARN",
                                format!(
                                    "could not store the sub-workspace: session_id={session_id}, error={err}"
                                ),
                            ),
                        }
                    }
                    Err(err) => log_event(
                        &state,
                        "WARN",
                        format!(
                            "ignored an unusable sub-workspace: session_id={session_id}, folder={requested}, error={err}"
                        ),
                    ),
                }
            }
        }
    }

    crate::turn::emit_turn_state(&app, &turn, true);

    let result = run_chat_turn(
        app.clone(),
        messages,
        skill_ids,
        model_override,
        use_agents,
        auto_plan,
        from_voice,
        turn.clone(),
        state,
    )
    .await;

    // Nothing rejects an invoke any more, so a failure is announced here, on the
    // same channel as every other terminal state. `emit_error` also records the
    // announcement, which is what keeps the guard's backstop from reporting a
    // second failure; a duplicate of a `chat-error` the engine already emitted
    // for this turn is ignored by the webview, which settles a turn once.
    if let Err(ref err) = result {
        turn.emit_error(err);
    }

    crate::turn::end_turn_cleanup(&app, &turn).await;
    // Unpublish the base only after cleanup: a newer turn of the same session
    // may already have superseded it, and `remove_if` is guarded by window id.
    // The badge must not outlive the work either, so the terminal `turn-state`
    // is emitted in the same step (`TurnEndGuard::finish`).
    end_guard.finish();
    drop(sleep_guard);
}
