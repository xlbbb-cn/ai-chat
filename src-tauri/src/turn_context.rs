//! The conversation a turn starts from, in the shape the model receives.
//!
//! `db::HistoryRecord` is a *storage* row: `content` and every metadata column
//! are strings, several of them JSON-in-a-string. `llm_client::ChatMessage` is
//! what a turn actually sends upstream. The webview builds that bridge in
//! `src/App.tsx` (`contextContent` / `hasContextContent` /
//! `loadedSkillsOfMessage`); this module is the same bridge on the Rust side,
//! and it has two callers:
//!
//! * `chat_completion` with a `context_row_id` — a turn whose caller no longer
//!   holds the transcript (the webview after this change: it mounts a page of
//!   the history, not all of it),
//! * the plugin bridge (`chat.messages`, `chat.send`), which hands a plugin the
//!   conversation it is about to continue.
//!
//! **Both must send the same thing.** A turn resumed from the database and a
//! turn built in the window have to be indistinguishable upstream, or the same
//! conversation would answer differently depending on how it was opened. The
//! rules below are therefore a direct transcription of the TypeScript, and the
//! tests name them individually.
//!
//! * **Content is multimodal.** A user message with an image stores an
//!   `image_url` part array as JSON text; a plain message stores plain text. A
//!   row is only treated as parts when it parses as a JSON *array*, so a message
//!   that merely starts with `[` is handed over untouched instead of mangled.
//! * **A stopped reply loses its marker.** `[Generation stopped]` (or the
//!   wording of whichever locale was active) is a UI affordance appended to the
//!   reply body; replaying it would show the model prose it never wrote.
//! * **An empty assistant turn is not sent.** An interrupted turn that produced
//!   no text and no reasoning (a rate limit before the first token) becomes no
//!   message at all instead of a blank assistant turn.
//! * **Injections are their own user messages.** What the person typed into a
//!   running turn was written to the model as separate user messages, so they
//!   are replayed that way, ahead of the assistant row that carries them.
//! * **Loaded skills ride along.** A skill already active in the session is
//!   named on the assistant rows that loaded it, so the next turn does not
//!   inject its instructions a second time.
//! * **Display-only columns stay out.** Attachments, the error text, the usage
//!   summary and the row id exist for rendering. A `ChatMessage` carries role,
//!   content, reasoning and the skills that turn loaded — sending the rest would
//!   make a database-built turn see something a window-built one does not.

use serde_json::Value;

use crate::db::HistoryRecord;
use crate::llm_client::ChatMessage;

/// The marker a stopped reply ends with, in every locale it can have been
/// written in. The stored turn is read back after the UI may already speak
/// another language, so every wording is stripped.
///
/// Mirrors `app.generationStopped` in `src/i18n/messages/*.ts`: adding a locale
/// means adding its wording here (and that is the whole cost of the bridge
/// living in Rust — the alternative, re-deriving the replay shape from the
/// webview, would have put the model's context on a wire).
const STOP_MARKERS: &[&str] = &["[Generation stopped]", "[生成已停止]"];

/// Remove every stop marker, then the whitespace they left at the end — exactly
/// `stripGenerationStopped` in `src/i18n/index.tsx`.
pub fn strip_stop_marker(content: &str) -> String {
    let mut body = content.to_string();
    for marker in STOP_MARKERS {
        if body.contains(marker) {
            body = body.replace(marker, "");
        }
    }
    body.trim_end().to_string()
}

/// The messages a turn sends for a stored conversation, oldest first.
pub fn build_messages(records: &[HistoryRecord]) -> Vec<ChatMessage> {
    let mut out: Vec<ChatMessage> = Vec::with_capacity(records.len());
    for record in records {
        // The history has no other roles, and inventing one here would put a
        // message in the transcript the window never showed.
        if record.role != "user" && record.role != "assistant" {
            continue;
        }
        let assistant = record.role == "assistant";
        let reasoning = record
            .reasoning_content
            .as_deref()
            .filter(|text| !text.trim().is_empty())
            .map(str::to_string);

        let parsed = parse_stored_content(&record.content);
        let content = match (assistant, parsed) {
            // Only text rows carry the marker; a parts payload is handed over.
            (true, Value::String(text)) => Value::String(strip_stop_marker(&text)),
            (_, other) => other,
        };

        if assistant {
            // `hasContextContent`: a non-text payload counts as no text, so an
            // interrupted turn with nothing visible is dropped — together with
            // its injections, which is what the window does (the filter runs
            // before the injections are expanded).
            let no_text = match &content {
                Value::String(text) => text.trim().is_empty(),
                _ => true,
            };
            if no_text && reasoning.is_none() {
                continue;
            }
            for text in injections_of(record) {
                out.push(ChatMessage {
                    role: "user".to_string(),
                    content: Value::String(text),
                    reasoning_content: None,
                    loaded_skills: None,
                });
            }
        }

        out.push(ChatMessage {
            role: record.role.clone(),
            content,
            reasoning_content: reasoning,
            loaded_skills: if assistant {
                loaded_skills_of(record)
            } else {
                None
            },
        });
    }
    out
}

/// The user text of every mid-turn injection stored on an assistant row.
fn injections_of(record: &HistoryRecord) -> Vec<String> {
    let Some(raw) = record.injections.as_deref() else {
        return Vec::new();
    };
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| item.get("text").and_then(Value::as_str))
        .map(str::to_string)
        .collect()
}

/// The skills this row's tool calls loaded, first-seen order and deduplicated —
/// `loadedSkillsOfMessage`. Derived from the stored `tool_calls` because that is
/// the only place the webview records them (there is no per-row skill column).
fn loaded_skills_of(record: &HistoryRecord) -> Option<Vec<String>> {
    let raw = record.tool_calls.as_deref()?;
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(raw) else {
        return None;
    };
    let mut names: Vec<String> = Vec::new();
    for item in items {
        let Some(name) = item.get("skill_name").and_then(Value::as_str) else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() || names.iter().any(|seen| seen == name) {
            continue;
        }
        names.push(name.to_string());
    }
    (!names.is_empty()).then_some(names)
}

/// Restore a multimodal `content` from its stored string form: a JSON array of
/// parts when the row holds one, the raw text otherwise.
///
/// The `[` sniff avoids parsing every plain message; the `is_array` check is
/// what keeps `"[draft] todo"` from being read as a payload.
pub fn parse_stored_content(raw: &str) -> Value {
    if raw.is_empty() {
        return Value::String(String::new());
    }
    if raw.trim_start().starts_with('[') {
        if let Ok(parsed) = serde_json::from_str::<Value>(raw) {
            if parsed.is_array() {
                return parsed;
            }
        }
    }
    Value::String(raw.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn record(role: &str, content: &str) -> HistoryRecord {
        HistoryRecord {
            id: 1,
            session_id: "s1".to_string(),
            role: role.to_string(),
            content: content.to_string(),
            timestamp: "2026-01-01T00:00:00Z".to_string(),
            tool_calls: None,
            reasoning_content: None,
            attachments: None,
            injections: None,
            error: None,
            status: None,
            usage_meta: None,
            reasoning_chars: None,
            reasoning_peek: None,
            tool_calls_digest: None,
            tool_calls_last: None,
            tool_calls_anchors: None,
        }
    }

    #[test]
    fn plain_text_stays_a_string() {
        assert_eq!(parse_stored_content("hello"), json!("hello"));
        assert_eq!(parse_stored_content(""), json!(""));
    }

    #[test]
    fn a_parts_array_is_restored() {
        let raw = r#"[{"type":"text","text":"look"},{"type":"image_url","image_url":{"url":"data:image/png;base64,AA"}}]"#;
        let value = parse_stored_content(raw);
        assert!(value.is_array(), "{value}");
        assert_eq!(value[0]["text"], json!("look"));
        assert_eq!(value[1]["image_url"]["url"], json!("data:image/png;base64,AA"));
    }

    /// A message that merely starts with `[` is text, not a broken payload —
    /// this is the case that would silently eat a user's note.
    #[test]
    fn a_bracket_that_is_not_a_payload_stays_text() {
        assert_eq!(parse_stored_content("[1, 2"), json!("[1, 2"));
        assert_eq!(parse_stored_content("[draft] todo"), json!("[draft] todo"));
        assert_eq!(parse_stored_content(r#"["ok"] trailing"#), json!(r#"["ok"] trailing"#));
    }

    /// A JSON *object* in the content column is not a parts array either.
    #[test]
    fn a_json_object_is_not_parts() {
        assert_eq!(parse_stored_content(r#"[{"a":1}]"#), json!([{"a": 1}]));
    }

    /// The live chat and a database-built turn must send the same thing: the
    /// storage columns exist for rendering, and none of them may leak upstream.
    #[test]
    fn display_only_columns_do_not_reach_the_model() {
        let mut row = record("assistant", "done");
        row.tool_calls = Some(r#"[{"id":"t1","name":"a","status":"running"}]"#.to_string());
        row.attachments = Some(r#"[{"name":"a.png"}]"#.to_string());
        row.usage_meta = Some(r#"{"duration_ms":1,"total_tokens":2}"#.to_string());
        row.error = Some("boom".to_string());
        row.status = Some("error".to_string());

        let value = serde_json::to_value(build_messages(&[row])).expect("serialize");
        let mut keys: Vec<&str> = value[0]
            .as_object()
            .expect("object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable(); // serde_json's map order is not the struct's
        assert_eq!(keys, vec!["content", "role"], "{value}");
    }

    #[test]
    fn an_empty_reasoning_column_is_not_sent() {
        let mut empty = record("assistant", "hi");
        empty.reasoning_content = Some(String::new());
        assert!(build_messages(&[empty])[0].reasoning_content.is_none());

        let mut thought = record("assistant", "hi");
        thought.reasoning_content = Some("thought".to_string());
        assert_eq!(
            build_messages(&[thought])[0].reasoning_content.as_deref(),
            Some("thought")
        );
    }

    #[test]
    fn a_transcript_keeps_its_order_and_roles() {
        let rows = vec![record("user", "one"), record("assistant", "two")];
        let messages = build_messages(&rows);
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].role, "user");
        assert_eq!(messages[0].content, json!("one"));
        assert_eq!(messages[1].role, "assistant");
        assert_eq!(messages[1].content, json!("two"));
    }

    /// Rule: the stop marker is a UI affordance. It is removed in every locale
    /// the reply could have been written in, together with the whitespace it
    /// left behind — a turn replayed after a language switch must not leak it.
    #[test]
    fn a_stopped_reply_loses_its_marker() {
        for marker in STOP_MARKERS {
            let body = format!("half an answer\n\n{marker}");
            let mut row = record("assistant", &body);
            row.status = Some("stopped".to_string());
            let messages = build_messages(&[row]);
            assert_eq!(messages[0].content, json!("half an answer"), "{marker}");
        }
        // Removed wherever it appears, not only at the end.
        assert_eq!(strip_stop_marker("a[Generation stopped]b  "), "ab");
    }

    /// Rule: an interrupted turn with nothing visible is not a blank assistant
    /// message upstream, and its injections go with it.
    #[test]
    fn an_empty_assistant_turn_is_dropped_with_its_injections() {
        let mut row = record("assistant", "\n\n[Generation stopped]");
        row.injections = Some(r#"[{"id":"i1","text":"actually, the other file"}]"#.to_string());
        let messages = build_messages(&[record("user", "go"), row]);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].role, "user");

        // With reasoning it is context again, and the injection replays.
        let mut kept = record("assistant", "");
        kept.reasoning_content = Some("thought about it".to_string());
        kept.injections = Some(r#"[{"id":"i1","text":"hurry"}]"#.to_string());
        let messages = build_messages(&[record("user", "go"), kept]);
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[1].role, "user");
        assert_eq!(messages[1].content, json!("hurry"));
        assert_eq!(messages[2].role, "assistant");
    }

    /// Rule: an injection is replayed as its own user message, ahead of the
    /// assistant row that carries it — the order the model saw it in.
    #[test]
    fn injections_replay_as_user_messages_before_their_turn() {
        let mut row = record("assistant", "done");
        row.injections = Some(
            r#"[{"id":"i1","text":"one"},{"id":"i2","text":"two"}]"#.to_string(),
        );
        let messages = build_messages(&[record("user", "go"), row]);
        let roles: Vec<&str> = messages.iter().map(|m| m.role.as_str()).collect();
        assert_eq!(roles, vec!["user", "user", "user", "assistant"]);
        assert_eq!(messages[1].content, json!("one"));
        assert_eq!(messages[2].content, json!("two"));
    }

    /// A malformed metadata column must not lose the message it belongs to.
    #[test]
    fn broken_metadata_columns_degrade_to_nothing() {
        let mut row = record("assistant", "done");
        row.injections = Some("not json".to_string());
        row.tool_calls = Some("{".to_string());
        let messages = build_messages(&[row]);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].content, json!("done"));
        assert!(messages[0].loaded_skills.is_none());
    }

    /// Rule: loaded skills are derived from the stored tool calls, so a turn
    /// resumed from the database does not re-inject a skill's instructions.
    #[test]
    fn loaded_skills_come_from_the_stored_tool_calls() {
        let mut row = record("assistant", "done");
        row.tool_calls = Some(
            r#"[{"name":"use_skill","skill_name":"code-review"},{"name":"read"},{"name":"use_skill","skill_name":"code-review"},{"name":"use_skill","skill_name":" coding-workflow "}]"#
                .to_string(),
        );
        let skills = build_messages(&[row])[0].loaded_skills.clone().expect("skills");
        assert_eq!(skills, vec!["code-review", "coding-workflow"]);
    }

    /// A user row with only an image is content, not an empty message: it must
    /// reach the model with its parts intact.
    #[test]
    fn an_image_only_user_turn_survives() {
        let raw = r#"[{"type":"image_url","image_url":{"url":"attachment://a.dataurl"}}]"#;
        let messages = build_messages(&[record("user", raw)]);
        assert_eq!(messages.len(), 1);
        assert!(messages[0].content.is_array(), "{}", messages[0].content);
    }
}
