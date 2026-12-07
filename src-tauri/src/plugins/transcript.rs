//! The persisted transcript, in the shape a turn receives.
//!
//! `db::HistoryRecord` is a *storage* row: `content` and every metadata column
//! are strings, several of them JSON-in-a-string. `llm_client::ChatMessage` is
//! what a turn actually sends upstream. The webview bridges the two in
//! `src/historyRows.ts::recordsToMessages`; this module is that same bridge for
//! a plugin — `chat.messages` reads a conversation the way a turn sees it — and
//! for `chat.send`, which has to assemble the messages a turn starts from.
//!
//! Two rules matter, and both are inherited from the TypeScript original:
//!
//! * **Content is multimodal.** A user message with an image stores an
//!   `image_url` part array as JSON text; a plain message stores plain text. A
//!   row is only treated as parts when it parses as a JSON *array*, so a message
//!   that merely starts with `[` is handed over untouched instead of mangled.
//! * **Display-only columns stay out.** Tool calls, attachments, injections, the
//!   error text and the usage summary exist for rendering. A `ChatMessage`
//!   carries role, content, reasoning and the skills that turn loaded — sending
//!   the rest would make a plugin-started turn see something a window-started
//!   turn does not, and the two paths must stay indistinguishable.

use serde_json::Value;

use crate::db::HistoryRecord;
use crate::llm_client::ChatMessage;

/// Convert the stored rows of one session into the messages a turn would send.
pub fn to_chat_messages(records: &[HistoryRecord]) -> Vec<ChatMessage> {
    records.iter().map(to_chat_message).collect()
}

/// One row, in model-facing shape. `role` is passed through as stored
/// (`user` / `assistant`): the history has no other roles, and inventing one
/// here would put a message in the transcript the window never showed.
pub fn to_chat_message(record: &HistoryRecord) -> ChatMessage {
    ChatMessage {
        role: record.role.clone(),
        content: parse_stored_content(&record.content),
        reasoning_content: record
            .reasoning_content
            .as_ref()
            .filter(|text| !text.is_empty())
            .cloned(),
        // Not persisted per row: the webview keeps `loaded_skills` for the live
        // turn only, so a reloaded conversation has none either.
        loaded_skills: None,
    }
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

    /// The live chat and a plugin-started turn must send the same thing: the
    /// storage columns exist for rendering, and none of them may leak upstream.
    #[test]
    fn display_only_columns_do_not_reach_the_model() {
        let mut row = record("assistant", "done");
        row.tool_calls = Some(r#"[{"id":"t1","name":"a","status":"running"}]"#.to_string());
        row.attachments = Some(r#"[{"name":"a.png"}]"#.to_string());
        row.injections = Some(r#"[{"text":"stop"}]"#.to_string());
        row.usage_meta = Some(r#"{"duration_ms":1,"total_tokens":2}"#.to_string());
        row.error = Some("boom".to_string());
        row.status = Some("error".to_string());

        let value = serde_json::to_value(to_chat_message(&row)).expect("serialize");
        let mut keys: Vec<&str> = value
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
        let mut row = record("assistant", "hi");
        row.reasoning_content = Some(String::new());
        assert!(to_chat_message(&row).reasoning_content.is_none());

        row.reasoning_content = Some("thought".to_string());
        assert_eq!(
            to_chat_message(&row).reasoning_content.as_deref(),
            Some("thought")
        );
    }

    #[test]
    fn a_transcript_keeps_its_order_and_roles() {
        let rows = vec![record("user", "one"), record("assistant", "two")];
        let messages = to_chat_messages(&rows);
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].role, "user");
        assert_eq!(messages[0].content, json!("one"));
        assert_eq!(messages[1].role, "assistant");
        assert_eq!(messages[1].content, json!("two"));
    }
}
