//! Unit tests for `llm_complete.rs`.

use super::*;
// The streaming transport moved to `llm_client`; keep the historical test
// namespace (`stream::…`) so the assertions read the same.
use crate::llm_client as stream;

/// Config with empty per-model/global effort values, for the resolver tests.
fn config_with_efforts(per_model: &[(&str, &str)], global: &str) -> crate::AppConfig {
    let mut config = crate::AppConfig::default();
    config.model_reasoning_effort = per_model
        .iter()
        .map(|(model, effort)| (model.to_string(), effort.to_string()))
        .collect();
    config.model_settings.reasoning_effort = global.to_string();
    config
}

#[test]
fn reasoning_effort_prefers_the_per_model_value() {
    let config = config_with_efforts(&[("gpt-5", "high")], "low");
    assert_eq!(resolve_reasoning_effort(&config, "gpt-5"), Some("high"));
    // Models without an override fall back to the global setting.
    assert_eq!(resolve_reasoning_effort(&config, "gpt-4o"), Some("low"));
}

#[test]
fn reasoning_effort_is_omitted_when_unset() {
    let config = config_with_efforts(&[], "");
    assert_eq!(resolve_reasoning_effort(&config, "gpt-4o"), None);

    // Blank per-model entries must not shadow the global fallback.
    let config = config_with_efforts(&[("gpt-5", "   ")], "medium");
    assert_eq!(resolve_reasoning_effort(&config, "gpt-5"), Some("medium"));
}

#[test]
fn reasoning_effort_drops_unknown_values() {
    // A typo must never reach the provider — strict endpoints answer 400.
    let config = config_with_efforts(&[("gpt-5", "extreme")], "");
    assert_eq!(resolve_reasoning_effort(&config, "gpt-5"), None);

    // Known values are normalised (case-insensitive).
    let config = config_with_efforts(&[("gpt-5", "HIGH")], "");
    assert_eq!(resolve_reasoning_effort(&config, "gpt-5"), Some("high"));
}

#[test]
fn context_window_prefers_the_per_model_value() {
    let mut config = crate::AppConfig::default();
    config
        .model_context_lengths
        .insert("gpt-5".to_string(), 400_000);

    assert_eq!(resolve_context_window(&config, "gpt-5", 131_072), 400_000);
    // Whitespace around the model id must not defeat the lookup.
    assert_eq!(resolve_context_window(&config, " gpt-5 ", 131_072), 400_000);
    // Models without an entry fall back to the caller's default.
    assert_eq!(resolve_context_window(&config, "gpt-4o", 131_072), 131_072);

    // A zero/absent entry is "unknown", never a zero-token budget.
    config.model_context_lengths.insert("gpt-4o".to_string(), 0);
    assert_eq!(resolve_context_window(&config, "gpt-4o", 131_072), 131_072);
}

/// All three cache dialects the usage parser supports, and the case where
/// the endpoint reports no caching figure at all (`None`, not `Some(0)`:
/// a reported zero-hit request must stay distinguishable).
#[test]
fn extract_cached_tokens_understands_every_provider_dialect() {
    let openai = json!({
        "prompt_tokens": 500,
        "prompt_tokens_details": { "cached_tokens": 384 }
    });
    assert_eq!(extract_cached_tokens(&openai), Some(384));

    let deepseek = json!({
        "prompt_tokens": 500,
        "prompt_cache_hit_tokens": 300,
        "prompt_cache_miss_tokens": 200
    });
    assert_eq!(extract_cached_tokens(&deepseek), Some(300));

    let anthropic_style = json!({
        "prompt_tokens": 500,
        "cache_read_input_tokens": 410
    });
    assert_eq!(extract_cached_tokens(&anthropic_style), Some(410));

    assert_eq!(
        extract_cached_tokens(&json!({ "prompt_tokens": 500 })),
        None
    );
    assert_eq!(extract_cached_tokens(&json!({ "prompt_tokens": 0 })), None);

    // OpenAI wins when several dialects are present, and a reported
    // zero-hit stays a real `Some(0)`.
    let mixed = json!({
        "prompt_tokens_details": { "cached_tokens": 0 },
        "prompt_cache_hit_tokens": 999
    });
    assert_eq!(extract_cached_tokens(&mixed), Some(0));
}

#[test]
fn content_to_text_passthrough_for_string() {
    let v = json!("hello world");
    assert_eq!(content_to_text(&v), "hello world");
}

#[test]
fn content_to_text_concatenates_text_parts() {
    let v = json!([
        { "type": "text", "text": "describe this: " },
        { "type": "image_url", "image_url": { "url": "data:image/png;base64,XXX" } },
        { "type": "text", "text": "thanks" },
    ]);
    assert_eq!(content_to_text(&v), "describe this: thanks");
}

#[test]
fn content_to_text_returns_empty_for_non_text_array() {
    let v = json!([
        { "type": "image_url", "image_url": { "url": "data:image/png;base64,XXX" } },
        { "type": "file", "file": { "filename": "x.pdf", "file_data": "data:application/pdf;base64,XXX" } },
    ]);
    assert_eq!(content_to_text(&v), "");
}

#[test]
fn content_to_text_handles_null_and_other_types() {
    assert_eq!(content_to_text(&json!(null)), "");
    assert_eq!(content_to_text(&json!(42)), "");
    assert_eq!(content_to_text(&json!({})), "");
}

/// The memory hint is prefixed to the user's text, as its own paragraph, and
/// the stored content stays clean (the hint is request-only).
#[test]
fn the_memory_hint_is_prefixed_to_a_string_message() {
    let content = json!("改一下 tauri build");
    let hinted = engine::prepend_memory_hint(&content, "MEMORY (c5): tag first");
    assert_eq!(
        hinted,
        json!("MEMORY (c5): tag first\n\n改一下 tauri build")
    );
    assert_eq!(content, json!("改一下 tauri build"));
}

/// Multimodal content keeps every part in order — the hint goes in front.
#[test]
fn the_memory_hint_goes_in_front_of_every_multimodal_part() {
    let content = json!([
        { "type": "text", "text": "describe this: " },
        { "type": "image_url", "image_url": { "url": "data:image/png;base64,XXX" } },
    ]);
    let hinted = engine::prepend_memory_hint(&content, "MEMORY (c5): tag first");
    let parts = hinted.as_array().unwrap();
    assert_eq!(parts.len(), 3);
    assert_eq!(
        parts[0],
        json!({ "type": "text", "text": "MEMORY (c5): tag first" })
    );
    assert_eq!(parts[1], content[0]);
    assert_eq!(parts[2], content[1]);
}

/// A shape the request cannot carry a hint in is left untouched.
#[test]
fn the_memory_hint_leaves_other_content_shapes_untouched() {
    assert_eq!(engine::prepend_memory_hint(&json!(null), "x"), json!(null));
    assert_eq!(engine::prepend_memory_hint(&json!(42), "x"), json!(42));
}

#[test]
fn conversation_id_header_value_keeps_uuid_v4_session_ids() {
    let session_id = "01234567-89ab-4cde-8f01-23456789abcd";
    assert_eq!(conversation_id_header_value(session_id), session_id);
    // Whitespace is trimmed, so a stray newline can never reach the header.
    assert_eq!(
        conversation_id_header_value("  01234567-89ab-4cde-8f01-23456789abcd \n"),
        session_id
    );
}

#[test]
fn conversation_id_header_value_canonicalises_and_falls_back() {
    // Uppercase UUID → canonical lowercase form (same id).
    assert_eq!(
        conversation_id_header_value("01234567-89AB-4CDE-8F01-23456789ABCD"),
        "01234567-89ab-4cde-8f01-23456789abcd"
    );

    // A non-UUID session id is never forwarded verbatim: the header always
    // carries a UUID v4.
    let value = conversation_id_header_value("legacy-session");
    let parsed = uuid::Uuid::parse_str(&value).expect("fallback must be a UUID");
    assert_eq!(parsed.get_version_num(), 4);
}

#[test]
fn conversation_id_header_name_uses_the_default_when_blank_or_missing() {
    let mut config = crate::AppConfig::default();
    assert_eq!(conversation_id_header_name(&config), CONVERSATION_ID_HEADER);

    // Clearing the field in Settings must keep the default, never disable
    // the correlation header by accident.
    config.conversation_id_header = Some("   ".to_string());
    assert_eq!(conversation_id_header_name(&config), CONVERSATION_ID_HEADER);

    // A custom name is trimmed before use.
    config.conversation_id_header = Some(" X-Session-Id  ".to_string());
    assert_eq!(conversation_id_header_name(&config), "X-Session-Id");
}

#[test]
fn upstream_headers_put_the_conversation_id_before_custom_headers() {
    let mut config = crate::AppConfig::default();
    config.conversation_id_header = Some("x-chat-id".to_string());
    config.custom_headers = vec![
        crate::RequestHeader {
            name: " x-route ".to_string(),
            value: "fast".to_string(),
        },
        // A blank name is a half-typed row, never a real header.
        crate::RequestHeader {
            name: "   ".to_string(),
            value: "ignored".to_string(),
        },
        // A custom row can never shadow the conversation-id header.
        crate::RequestHeader {
            name: "X-Chat-Id".to_string(),
            value: "shadow".to_string(),
        },
    ];

    let session_id = "01234567-89ab-4cde-8f01-23456789abcd";
    let headers = upstream_request_headers(&config, session_id);
    assert_eq!(
        headers,
        vec![
            ("x-chat-id".to_string(), session_id.to_string()),
            ("x-route".to_string(), "fast".to_string()),
        ]
    );
}

#[test]
fn custom_authorization_headers_are_detected_case_insensitively() {
    assert!(has_authorization_header(&[(
        "Authorization".to_string(),
        "Basic abc".to_string()
    )]));
    assert!(!has_authorization_header(&[(
        "x-route".to_string(),
        "fast".to_string()
    )]));
    assert!(!has_authorization_header(&[]));
}

fn role(id: &str, name: &str, description: &str, prompt: &str) -> db::EmbeddedRole {
    db::EmbeddedRole {
        id: id.to_string(),
        name: name.to_string(),
        description: description.to_string(),
        token: name.to_string(),
        prompt: prompt.to_string(),
    }
}

#[test]
fn embedded_roles_render_nothing_without_content() {
    assert_eq!(render_embedded_roles(&[]), "");
    // A blank prompt contributes nothing — not even the framing block.
    assert_eq!(
        render_embedded_roles(&[role("a", "A", "desc", "   ")]),
        ""
    );
}

#[test]
fn embedded_roles_render_in_selection_order_with_one_framing_block() {
    let block = render_embedded_roles(&[
        role("a", "Embedded A", "Does A things.", "Prompt A."),
        role("b", "", "", "Prompt B."),
    ]);

    assert_eq!(block.matches("EMBEDDED ROLES").count(), 1);
    assert_eq!(block.matches("## Embedded role:").count(), 2);

    let first = block.find("## Embedded role: Embedded A").unwrap();
    let second = block.find("## Embedded role: b").unwrap();
    assert!(first < second, "selection order is preserved");

    assert!(block.contains("Does A things.\nPrompt A."));
    assert!(block.contains("Prompt B."));
    // The safety/tool precedence rule travels with the roles.
    assert!(block.contains("Safety, tool and approval rules win"));
}

#[test]
fn collect_loaded_skills_unions_messages_in_first_seen_order() {
    let messages = vec![
        ChatMessage {
            role: "user".into(),
            content: json!("hi"),
            reasoning_content: None,
            loaded_skills: None,
        },
        ChatMessage {
            role: "assistant".into(),
            content: json!("loading"),
            reasoning_content: None,
            loaded_skills: Some(vec!["alpha".into(), "beta".into()]),
        },
        ChatMessage {
            role: "assistant".into(),
            content: json!("again"),
            reasoning_content: None,
            loaded_skills: Some(vec!["beta".into(), " gamma ".into(), String::new()]),
        },
    ];

    assert_eq!(
        collect_loaded_skills(&messages),
        vec!["alpha", "beta", "gamma"]
    );
}

#[test]
fn collect_loaded_skills_ignores_legacy_marker_text() {
    // Text markers must no longer be treated as state: the old
    // "🧠 *Loading skill: …*" scanning is exactly what broke dedup.
    let messages = vec![ChatMessage {
        role: "assistant".into(),
        content: json!("🧠 *Loading skill: alpha*\n\nlegacy marker only"),
        reasoning_content: None,
        loaded_skills: None,
    }];

    assert!(collect_loaded_skills(&messages).is_empty());
}

#[test]
fn explicit_skill_invocations_reads_only_the_newest_user_message() {
    let messages = vec![
        ChatMessage {
            role: "user".into(),
            content: json!("use {skill:alpha} and {skill:beta}"),
            reasoning_content: None,
            loaded_skills: None,
        },
        ChatMessage {
            role: "assistant".into(),
            content: json!("ok"),
            reasoning_content: None,
            loaded_skills: None,
        },
        ChatMessage {
            role: "user".into(),
            content: json!("again {skill:beta} {skill: gamma } {skill:}"),
            reasoning_content: None,
            loaded_skills: None,
        },
    ];

    // Only the newest user message counts, blanks are ignored, and the name is
    // trimmed — so a repeated mention and a stray empty marker stay stable.
    assert_eq!(
        explicit_skill_invocations(&messages),
        vec!["beta", "gamma"]
    );

    let none = vec![ChatMessage {
        role: "user".into(),
        content: json!("plain question"),
        reasoning_content: None,
        loaded_skills: None,
    }];
    assert!(explicit_skill_invocations(&none).is_empty());
}

#[test]
fn reasoning_passthrough_fills_missing_assistant_reasoning_and_preserves_originals() {
    // Assistant messages without a reasoning trace (tool-call continuation
    // rounds, legacy history) get an empty-string fallback; original traces
    // stay untouched; non-assistant messages are skipped.
    let mut body = json!({
        "model": "deepseek-v4-flash",
        "messages": [
            { "role": "user", "content": "hi" },
            { "role": "assistant", "content": null, "reasoning_content": "thinking...",
              "tool_calls": [{ "id": "1", "type": "function", "function": { "name": "x", "arguments": "{}" } }] },
            { "role": "tool", "tool_call_id": "1", "content": "ok" },
            { "role": "assistant", "content": "round 2 without reasoning" },
        ]
    });
    crate::providers::ensure_reasoning_passthrough(&mut body);
    let msgs = body["messages"].as_array().unwrap();
    assert_eq!(msgs[1]["reasoning_content"], json!("thinking..."));
    assert_eq!(msgs[3]["reasoning_content"], json!(""));
    assert!(msgs[0].get("reasoning_content").is_none());
    assert!(msgs[2].get("reasoning_content").is_none());
}

#[test]
fn reasoning_passthrough_fills_null_reasoning_content() {
    let mut body = json!({
        "model": "deepseek-v4-flash",
        "messages": [
            { "role": "assistant", "content": "hello", "reasoning_content": null },
        ]
    });
    crate::providers::ensure_reasoning_passthrough(&mut body);
    assert_eq!(body["messages"][0]["reasoning_content"], json!(""));
}

#[test]
fn reasoning_passthrough_is_the_provider_adapters_decision() {
    // The shaping path applies the normalization exactly when the resolved
    // adapter asks for it: a DeepSeek model gets the field, an OpenAI-shaped
    // endpoint leaves the same messages untouched.
    let config = crate::AppConfig::default();
    let body = || {
        json!({
            "messages": [
                { "role": "user", "content": "hi" },
                { "role": "assistant", "content": "hello" },
            ]
        })
    };
    let mut deepseek = body();
    let _ = crate::providers::apply_reasoning_config(&mut deepseek, &config, "deepseek-chat", "");
    assert_eq!(deepseek["messages"][1]["reasoning_content"], json!(""));

    let mut other = body();
    let _ = crate::providers::apply_reasoning_config(&mut other, &config, "gpt-4o-mini", "");
    assert!(other["messages"][1].get("reasoning_content").is_none());
}

#[test]
fn deepseek_model_ids_resolve_to_the_deepseek_adapter_regardless_of_prefix_and_case() {
    for id in [
        "deepseek-chat",
        "deepseek-reasoner",
        "DeepSeek-V3.1",
        "deepseek-ai/DeepSeek-R1",
        "  deepseek/deepseek-chat  ",
    ] {
        assert_eq!(
            crate::providers::resolve(id, "", None).id(),
            "deepseek",
            "{id} should resolve to the DeepSeek adapter"
        );
    }
    for id in ["gpt-4o-mini", "qwen3-max", "", "  "] {
        assert_ne!(
            crate::providers::resolve(id, "", None).id(),
            "deepseek",
            "{id} should not resolve to the DeepSeek adapter"
        );
    }
}

#[test]
fn missing_tool_call_ids_are_generated_and_unique() {
    // Some relays stream the first tool call with an empty id (the real
    // failing session had `["", "call_92fd…"]`), which DashScope rejects on
    // the follow-up request as "tool_call_id does not match".
    let mut calls = vec![
        (String::new(), "file_actions".to_string(), "{}".to_string()),
        (
            "call_known".to_string(),
            "file_actions".to_string(),
            "{}".to_string(),
        ),
        (
            "   ".to_string(),
            "file_actions".to_string(),
            "{}".to_string(),
        ),
        (
            "call_known".to_string(),
            "file_actions".to_string(),
            "{}".to_string(),
        ),
    ];
    ensure_tool_call_ids(&mut calls);

    assert!(!calls[0].0.trim().is_empty());
    assert_eq!(calls[1].0, "call_known");
    assert!(!calls[2].0.trim().is_empty());
    assert_ne!(calls[3].0, "call_known", "duplicate ids are replaced");
    let ids: std::collections::HashSet<&str> =
        calls.iter().map(|call| call.0.as_str()).collect();
    assert_eq!(ids.len(), calls.len(), "ids must stay unique");
}

#[test]
fn tool_args_block_skips_empty_arguments() {
    // No arguments must not add an empty detail row to the tool entry.
    assert_eq!(tool_args_block(&json!({})), "");
    assert_eq!(tool_args_block(&Value::Null), "");
}

#[test]
fn tool_args_block_renders_a_single_line_fence() {
    let block = tool_args_block(&json!({ "path": "a.txt", "query": "x\ny" }));
    assert!(block.starts_with("```json\n"));
    assert!(block.ends_with("\n```\n"));
    // Newlines inside values stay escaped, so the UI's one-line detail row
    // never receives a real line break.
    assert_eq!(block.matches('\n').count(), 3);
    assert!(block.contains(r#""query":"x\ny""#));
}

#[test]
fn tool_args_block_truncates_long_arguments() {
    let block = tool_args_block(&json!({ "content": "a".repeat(2000) }));
    assert!(block.contains('…'));
    // 400 characters of payload plus the fence characters.
    assert!(block.chars().count() < 450);
}

#[test]
fn summary_body_round_trips_the_marker_and_framing() {
    let body = "1. Primary Request and Intent: do X";
    let content = render_summary_message_body(body);
    assert!(content.starts_with(CONTEXT_SUMMARY_MARKER));
    assert!(content.ends_with(CONTEXT_SUMMARY_VERIFY_NOTE));
    assert_eq!(extract_summary_body(&content).as_deref(), Some(body));

    // Legacy rows: marker + body, no continuation framing.
    let legacy = format!("{CONTEXT_SUMMARY_MARKER}\n{body}");
    assert_eq!(extract_summary_body(&legacy).as_deref(), Some(body));

    // Generations 2-4 still peel: continuation only, then the archive note,
    // then the conditional transcript pointer.
    let gen2 = format!("{CONTEXT_SUMMARY_MARKER}\n{CONTEXT_SUMMARY_CONTINUATION_PREFIX}\n{body}");
    assert_eq!(extract_summary_body(&gen2).as_deref(), Some(body));
    let gen3 = format!(
        "{CONTEXT_SUMMARY_MARKER}\n{CONTEXT_SUMMARY_CONTINUATION_PREFIX}\n{CONTEXT_SUMMARY_ARCHIVE_NOTE}\n{body}"
    );
    assert_eq!(extract_summary_body(&gen3).as_deref(), Some(body));
    let gen4 = format!(
        "{CONTEXT_SUMMARY_MARKER}\n{CONTEXT_SUMMARY_CONTINUATION_PREFIX}\n{CONTEXT_SUMMARY_ARCHIVE_NOTE}\n{CONTEXT_SUMMARY_RECALL_NOTE}\n\n{body}"
    );
    assert_eq!(extract_summary_body(&gen4).as_deref(), Some(body));

    // A marker with no body is not a summary.
    assert_eq!(extract_summary_body(CONTEXT_SUMMARY_MARKER), None);
    assert_eq!(extract_summary_body("not a summary"), None);
}

/// The current framing pointer is normative and trails the body — the last
/// line of the summary message, nearest the kept window — instead of the two
/// conditional clauses it replaced above the summary, which a model that
/// sees only the summary cannot evaluate.
#[test]
fn the_framing_pointer_is_normative_and_trails_the_body() {
    let content = render_summary_message_body("1. Completed Work: x");
    assert!(content.ends_with(CONTEXT_SUMMARY_VERIFY_NOTE));
    let pointer_at = content.find(CONTEXT_SUMMARY_VERIFY_NOTE).unwrap();
    let body_at = content.find("1. Completed Work").unwrap();
    assert!(
        pointer_at > body_at,
        "the pointer must follow the summary body"
    );
    assert!(CONTEXT_SUMMARY_VERIFY_NOTE.contains("lossy record"));
    assert!(CONTEXT_SUMMARY_VERIFY_NOTE.contains("`history_recall`"));
    assert!(CONTEXT_SUMMARY_VERIFY_NOTE.contains("action `recent`"));
    assert!(CONTEXT_SUMMARY_VERIFY_NOTE.contains("session-archive-*"));
    // The retired conditional lines are parse targets only, never rendered.
    assert!(!content.contains(CONTEXT_SUMMARY_ARCHIVE_NOTE));
    assert!(!content.contains(CONTEXT_SUMMARY_RECALL_NOTE));
    assert!(!content.contains("when a detail is missing"));
}
#[test]
fn frontend_user_messages_exclude_backend_notices() {
    assert!(is_frontend_user_message(
        &json!({ "role": "user", "content": "please fix the bug" })
    ));

    for notice in [
        format!("{MID_TURN_INJECTION_PREFIX}\nstop"),
        format!("{BACKGROUND_RESULT_PREFIX}\noutput"),
        format!("{CONTEXT_BUDGET_MARKER}\nstop"),
        format!("{CONTEXT_CONTINUE_MARKER}\ncontinue"),
        format!("{CONTEXT_LENGTH_MARKER}\ncontinue"),
        format!("{CONTEXT_GOAL_MARKER}\ncontinue"),
        format!("{CONTEXT_FAILURE_MARKER}\ncontinue"),
    ] {
        assert!(
            !is_frontend_user_message(&json!({ "role": "user", "content": notice })),
            "backend notice must not count as frontend history: {notice}"
        );
    }

    // Only user-role messages can be frontend messages.
    assert!(!is_frontend_user_message(
        &json!({ "role": "assistant", "content": "hi" })
    ));
}

#[test]
fn wait_evt_marker_is_parsed_and_stripped() {
    // A trailing marker with a reason yields the reason, trimmed.
    assert_eq!(
        wait_evt_reason("waiting for the CI notification [WAIT_EVT: the CI run]").as_deref(),
        Some("the CI run")
    );
    // An empty body still produces a usable phrase for the notice.
    assert_eq!(
        wait_evt_reason("blocked [WAIT_EVT:]"),
        Some("an external event".to_string())
    );
    // A marker that never closed is not a marker yet.
    assert_eq!(wait_evt_reason("[WAIT_EVT: still typing"), None);
    assert_eq!(wait_evt_reason("plain answer"), None);
    // Trailing whitespace does not hide the marker.
    assert_eq!(
        wait_evt_reason("still waiting [WAIT_EVT: the CI run]\n\n").as_deref(),
        Some("the CI run")
    );

    // A trailing control marker is removed.
    assert_eq!(strip_control_markers("done [goal:DONE]"), "done");
    assert_eq!(
        strip_control_markers("waiting for the build [WAIT_EVT: the build]"),
        "waiting for the build"
    );
    assert_eq!(strip_control_markers("done [goal:DONE] \n\n"), "done");
    // An unterminated marker stays in the text.
    assert_eq!(
        strip_control_markers("tail [WAIT_EVT: unterminated"),
        "tail [WAIT_EVT: unterminated"
    );
}

/// A marker only counts at the tail of the reply. In the prose, in a code
/// block or in quotes it is the model writing *about* the marker: it must
/// not end the goal loop and must not be cut out of the answer. Before this
/// rule a reply that merely mentioned `[goal:DONE]` (explaining the loop,
/// quoting the instruction) ended the turn over unfinished items, and a
/// `echo '[goal:DONE]'` in a code block lost the marker from the command.
#[test]
fn mid_text_markers_are_not_control() {
    let quoted = "End a reply with [goal:DONE] to stop the loop.";
    assert!(!trailing_goal_marker(quoted));
    assert_eq!(strip_control_markers(quoted), quoted);

    let code = "Run this:\n```\necho '[goal:DONE]'\n```";
    assert!(!trailing_goal_marker(code));
    assert_eq!(strip_control_markers(code), code);

    // A marker inside the prose, followed by more prose.
    let mid = "a [goal:DONE] b";
    assert!(!trailing_goal_marker(mid));
    assert_eq!(strip_control_markers(mid), mid);

    // A WAIT_EVT that is not the last thing in the reply is text too.
    let wait_mid = "I set a [WAIT_EVT: build] style wait, then continued.";
    assert_eq!(wait_evt_reason(wait_mid), None);
    assert_eq!(strip_control_markers(wait_mid), wait_mid);
}

#[test]
fn trailing_markers_survive_whitespace() {
    assert!(trailing_goal_marker(&format!("Done.\n\n{GOAL_DONE_MARKER}\n")));
    assert!(!trailing_goal_marker(&format!("{GOAL_DONE_MARKER}\nBut one more thing.")));
    assert_eq!(
        strip_control_markers(&format!("Done.\n\n{GOAL_DONE_MARKER} \n")),
        "Done."
    );
}

/// The reason runs to the last bracket, so it may itself contain one.
#[test]
fn wait_evt_reason_may_contain_brackets() {
    assert_eq!(
        wait_evt_reason("waiting [WAIT_EVT: the [CI] run]").as_deref(),
        Some("the [CI] run")
    );
    assert_eq!(
        strip_control_markers("waiting [WAIT_EVT: the [CI] run]"),
        "waiting"
    );
    // Two markers at the tail are not one well-formed marker.
    assert_eq!(wait_evt_reason("[WAIT_EVT: a] [WAIT_EVT: b]"), None);
    assert_eq!(
        strip_control_markers("[WAIT_EVT: a] [WAIT_EVT: b]"),
        "[WAIT_EVT: a] [WAIT_EVT: b]"
    );
}

/// A reply that carried only control markers is an empty answer: the turn must
/// fail loudly instead of closing on a blank bubble the user reads as "the
/// model never answered" (the model declaring `[goal:DONE]` alone did exactly
/// that).
#[test]
fn marker_only_answers_are_empty_after_stripping() {
    assert!(strip_control_markers(GOAL_DONE_MARKER)
        .trim()
        .is_empty());
    assert!(strip_control_markers("[WAIT_EVT: the CI run]")
        .trim()
        .is_empty());
    assert!(strip_control_markers(&format!("  {GOAL_DONE_MARKER}\n\n"))
        .trim()
        .is_empty());

    // A real answer keeps its text.
    assert_eq!(
        strip_control_markers(&format!("Done.\n\n{GOAL_DONE_MARKER}")),
        "Done."
    );
}

#[test]
fn clean_split_boundaries_exclude_tool_rounds() {
    assert!(is_clean_split_boundary(
        &json!({ "role": "user", "content": "hi" })
    ));
    assert!(is_clean_split_boundary(
        &json!({ "role": "assistant", "content": "done" })
    ));
    assert!(!is_clean_split_boundary(
        &json!({ "role": "tool", "tool_call_id": "1", "content": "x" })
    ));
    assert!(!is_clean_split_boundary(&json!({
        "role": "assistant",
        "content": null,
        "tool_calls": [{ "id": "1", "type": "function", "function": { "name": "f", "arguments": "{}" } }]
    })));
}

#[test]
fn summary_trim_count_verifies_the_boundary() {
    let boundary = "the last covered message".to_string();
    let tail = [boundary.clone()];
    assert_eq!(summary_trim_count(2, &boundary, &tail), Some(2));
    // Mismatch (history edited) → no trim.
    assert_eq!(
        summary_trim_count(2, &boundary, &["something else".to_string()]),
        None
    );
    // Covered beyond the history → no trim.
    assert_eq!(summary_trim_count(2, &boundary, &[]), None);
    // Legacy summary without coverage → no trim.
    assert_eq!(summary_trim_count(0, "", &tail), None);
    // Empty boundary is unverifiable → no trim.
    assert_eq!(summary_trim_count(2, "   ", &tail), None);
}

#[test]
fn summary_trim_count_checks_every_anchor() {
    // Three anchors pin the role/text sequence, so a coverage count that
    // drifted by one lands on the OTHER copy of a repeated short message.
    let boundary = join_boundary_anchors(&[
        "u1".to_string(),
        "a1".to_string(),
        "继续".to_string(),
    ]);
    let good = [
        "u1".to_string(),
        "a1".to_string(),
        "继续".to_string(),
    ];
    assert_eq!(summary_trim_count(3, &boundary, &good), Some(3));

    // Same last message, wrong predecessor: a single-anchor check would have
    // accepted this and trimmed one message of live context.
    let shifted = [
        "x0".to_string(),
        "u1".to_string(),
        "a1".to_string(),
    ];
    assert_eq!(summary_trim_count(3, &boundary, &shifted), None);

    // A legacy row (one anchor, no separator) still verifies.
    assert_eq!(
        summary_trim_count(1, "继续", &["继续".to_string()]),
        Some(1)
    );
    // Fewer covered messages than anchors: compare the newest ones only.
    assert_eq!(
        summary_trim_count(1, &boundary, &["继续".to_string()]),
        Some(1)
    );
}

#[test]
fn mechanical_summary_renders_a_tool_ledger() {
    let older = vec![
        json!({ "role": "user", "content": "read the config" }),
        json!({
            "role": "assistant",
            "content": null,
            "tool_calls": [{ "id": "c1", "type": "function",
                "function": { "name": "file_actions", "arguments": "{\"action\":\"read\",\"path\":\"a.txt\"}" } }]
        }),
        json!({ "role": "tool", "tool_call_id": "c1", "content": "the file contents\n".repeat(80) }),
    ];
    let lines = summarize_older_mechanically(&older);
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("- user: read the config"));
    assert!(lines[1].starts_with("- tool file_actions("));
    assert!(lines[1].contains("chars total"));
    // Ledger rows stay one line: newlines in results are flattened.
    assert!(!lines[1].contains('\n'));
}

#[test]
fn transcript_renders_tool_rounds_with_their_identity() {
    let messages = vec![
        json!({ "role": "user", "content": "run the build" }),
        json!({
            "role": "assistant",
            "content": null,
            "tool_calls": [{ "id": "c9", "type": "function",
                "function": { "name": "run_cmd", "arguments": "{\"command\":\"npm build\"}" } }]
        }),
        json!({ "role": "tool", "tool_call_id": "c9", "content": "build ok" }),
    ];
    let transcript = build_summary_transcript(&messages);
    assert!(transcript.contains("[user] run the build"));
    assert!(transcript.contains("[tool] run_cmd("));
    assert!(transcript.contains("→ build ok"));
}

#[test]
fn cap_transcript_keeps_both_the_opening_and_the_tail() {
    let short = "short transcript";
    assert_eq!(cap_transcript(short, CONTEXT_SUMMARY_INPUT_CHARS), short);

    // The opening request is exactly what the old head-dropping cap lost.
    let mut long = String::from("[user] build the importer for the CNC viewer\n\n");
    for _ in 0..30_000 {
        long.push_str("line\n");
    }
    let capped = cap_transcript(&long, 1_000);
    assert!(capped.starts_with("[user] build the importer"));
    assert!(capped.contains("characters of the middle were omitted"));
    assert!(capped.trim_end().ends_with("line"));
    assert!(capped.chars().count() <= 1_000 + 128);
}

#[test]
fn summary_input_budget_scales_with_the_window() {
    // A large window keeps the historical ceiling; a small one has to shrink,
    // or the summary request itself is rejected on the model it was meant to
    // rescue.
    assert_eq!(
        context_summary_input_chars(1_048_576),
        CONTEXT_SUMMARY_INPUT_CHARS
    );
    assert_eq!(
        context_summary_input_chars(262_100),
        CONTEXT_SUMMARY_INPUT_CHARS
    );
    let small = context_summary_input_chars(32_768);
    assert!(small < CONTEXT_SUMMARY_INPUT_CHARS);
    assert!(small >= CONTEXT_SUMMARY_MIN_INPUT_CHARS);
    assert_eq!(
        context_summary_input_chars(4_096),
        CONTEXT_SUMMARY_MIN_INPUT_CHARS
    );
    assert_eq!(context_summary_input_chars(0), CONTEXT_SUMMARY_MIN_INPUT_CHARS);
}

#[test]
fn estimate_counts_cjk_denser_than_ascii() {
    let cjk = "这是一段中文提示词，共二十个字。".repeat(10);
    let ascii = "a".repeat(160);
    assert_eq!(cjk.chars().count(), 160);
    // One token per wide character — never the 40 an ASCII-only estimate gives.
    assert_eq!(estimate_text_tokens(&cjk), 160);
    assert_eq!(estimate_text_tokens(&ascii), 40);
    // ... and the prompt estimate routes through it.
    let messages = vec![json!({ "role": "user", "content": cjk })];
    assert_eq!(estimate_prompt_tokens(&messages, &[]), 160);
}

fn summary_body(titles: &[&str]) -> String {
    titles
        .iter()
        .enumerate()
        .map(|(index, title)| format!("{}. {title}: detail", index + 1))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn accept_summary_guards_the_replacement() {
    let complete = summary_body(&SUMMARY_SECTION_TITLES);
    let source = SummarySource::default();
    assert!(accept_summary("stop", &complete, &source).is_ok());
    // A numbered heading survives translation, so the gate does not punish a
    // Chinese answer.
    let translated = complete.replace("Completed Work", "已完成的工作");
    assert!(accept_summary("stop", &translated, &source).is_ok());
    // The section that lost its tail is exactly the one a `length` cut eats.
    assert_eq!(
        accept_summary("length", &complete, &source).unwrap_err(),
        "truncated by the output cap"
    );
    assert_eq!(
        accept_summary("cancelled", &complete, &source).unwrap_err(),
        "cancelled"
    );
    assert_eq!(
        accept_summary("stop", "too short", &source).unwrap_err(),
        "degenerate answer"
    );
    let structureless = "x".repeat(CONTEXT_SUMMARY_MIN_CHARS + 20);
    assert_eq!(
        accept_summary("stop", &structureless, &source).unwrap_err(),
        "missing sections"
    );
}

#[test]
fn accept_summary_rejects_work_that_stopped_being_unresolved() {
    // Five sections, so the shape check passes — while the transcript still
    // carries unfinished work and the summary reports none.
    let summary = summary_body(&[
        "Completed Work",
        "Decisions and Reasons",
        "Files and Identifiers",
        "Errors and Fixes",
        "User Messages",
    ]);
    let transcript = "[assistant] the retry loop is unfinished — TODO: wire the backoff";
    let source = SummarySource {
        transcript,
        previous: None,
    };
    assert_eq!(
        accept_summary("stop", &summary, &source).unwrap_err(),
        "unresolved work lost"
    );
    // The same answer with its pending section is accepted.
    let with_pending = format!("{summary}\n6. Pending and Next Step: finish the retry loop");
    assert!(accept_summary("stop", &with_pending, &source).is_ok());
}

#[test]
fn accept_summary_rejects_identifiers_the_transcript_never_had() {
    let transcript = "[user] please retry in src-tauri/src/llm_complete/context.rs";
    let summary = format!(
        "{}\n8. Notes: touched `src-tauri/src/llm_complete/context.rs`, added \
         `RetryBackoff`, `RetryJitterClock` and `billing/charge.rs`",
        summary_body(&SUMMARY_SECTION_TITLES)
    );
    let err = accept_summary(
        "stop",
        &summary,
        &SummarySource {
            transcript,
            previous: None,
        },
    )
    .unwrap_err();
    assert!(
        err.starts_with("identifiers not in the transcript"),
        "unexpected rejection: {err}"
    );
    // A name the transcript really carries is grounded, joined or not.
    let grounded = format!(
        "{}\n8. Notes: edited `llm_complete::context` in src-tauri/src/llm_complete/context.rs",
        summary_body(&SUMMARY_SECTION_TITLES)
    );
    assert!(accept_summary(
        "stop",
        &grounded,
        &SummarySource {
            transcript,
            previous: None,
        },
    )
    .is_ok());
}

#[test]
fn accept_summary_rejects_a_dropped_stable_section() {
    let previous = summary_body(&SUMMARY_SECTION_TITLES);
    let reduced = summary_body(&[
        "Completed Work",
        "Files and Identifiers",
        "Errors and Fixes",
        "User Messages",
        "Pending and Next Step",
        "Live State",
    ]);
    let err = accept_summary(
        "stop",
        &reduced,
        &SummarySource {
            transcript: "",
            previous: Some(&previous),
        },
    )
    .unwrap_err();
    assert_eq!(err, "stable section dropped: Decisions and Reasons");
}

#[test]
fn merge_summary_lines_keeps_both_ends() {
    let existing = (0..CONTEXT_SUMMARY_MAX_LINES)
        .map(|index| format!("existing line {index}"))
        .collect::<Vec<_>>()
        .join("\n");
    let merged = merge_summary_lines(Some(&existing), &["newest line".to_string()]);
    let lines: Vec<&str> = merged.lines().collect();
    // The oldest ledger line is the one no later line repeats — a tail-only
    // trim (`split_off`) dropped exactly it.
    assert_eq!(lines.first(), Some(&"existing line 0"));
    assert_eq!(lines.last(), Some(&"newest line"));
    assert!(lines.iter().any(|line| line.contains("lines omitted")));
    assert!(lines.len() <= CONTEXT_SUMMARY_MAX_LINES);
    // Nothing is dropped while the merge fits.
    assert_eq!(
        merge_summary_lines(Some("a\nb"), &["c".to_string()]),
        "a\nb\nc"
    );
}

#[test]
fn a_refused_pass_leaves_the_prompt_layout_alone() {
    // `build_initial_messages` puts the todo block and the per-turn scaffolding
    // AFTER the history; a refused pass must not re-order them ahead of the
    // kept window (that was the no-op rebuild's cold re-prefill).
    let messages = vec![
        json!({ "role": "system", "content": "system prompt" }),
        json!({ "role": "user", "content": "u1" }),
        json!({ "role": "assistant", "content": "a1" }),
        json!({ "role": "system", "content": format!("{CONTEXT_TODO_MARKER}\n1. [ ] task") }),
        json!({ "role": "system", "content": format!("{CONTEXT_TURN_MARKER}\nclock") }),
        json!({ "role": "user", "content": "u2" }),
    ];
    let prepared = compress_prepare(&messages, 2, CompressionTrigger::Window);
    assert!(prepared.is_none());
    // The list still reads history → todo → scaffolding → the live message.
    let kinds: Vec<&str> = messages
        .iter()
        .map(|message| message["content"].as_str().unwrap_or(""))
        .collect();
    assert!(kinds[3].starts_with(CONTEXT_TODO_MARKER));
    assert!(kinds[4].starts_with(CONTEXT_TURN_MARKER));
    assert_eq!(kinds[5], "u2");
}

#[test]
fn clip_summary_keeps_the_actionable_tail() {
    let mut text = String::from("1. Primary Request and Intent: keep me\n");
    for index in 0..2_000 {
        text.push_str(&format!("filler line {index}\n"));
    }
    text.push_str("9. Next Step: run the test");
    let clipped = clip_summary(&text, 1_000);
    assert!(clipped.starts_with("1. Primary Request and Intent: keep me"));
    assert!(clipped.contains("characters omitted"));
    assert!(clipped.trim_end().ends_with("9. Next Step: run the test"));
    assert!(clipped.chars().count() <= 1_000 + 128);
    // Short text is untouched.
    assert_eq!(clip_summary("1. tiny", 1_000), "1. tiny");
}

#[test]
fn prompt_contains_every_section_title() {
    for title in SUMMARY_SECTION_TITLES {
        assert!(
            CONTEXT_SUMMARY_SYSTEM_PROMPT.contains(title),
            "section title missing from the summary prompt: {title}"
        );
    }
    assert_eq!(summary_section_count(CONTEXT_SUMMARY_SYSTEM_PROMPT), 7);
}

/// A pass used to keep a fixed number of messages, which is blind to size:
/// twelve tool-heavy rounds stayed verbatim and the next rounds compressed
/// again. The verbatim window is now sized against the compressible text.
#[test]
fn a_compression_pass_keeps_about_a_third_of_the_compressible_text() {
    let message = |index: usize, chars: usize| {
        json!({
            "role": if index % 2 == 0 { "user" } else { "assistant" },
            "content": "x".repeat(chars),
        })
    };
    // 30 messages × 2,000 tokens = 60,000: a third is 20,000, so ten messages
    // stay verbatim instead of the fixed twelve.
    let large: Vec<Value> = (0..30).map(|index| message(index, 8_000)).collect();
    assert_eq!(deeper_keep_recent(&large, 12), 10);
    // A small transcript hits the floor, not the divisor: the live round is
    // never summarized away to satisfy a ratio.
    let small: Vec<Value> = (0..3).map(|index| message(index, 100)).collect();
    assert_eq!(deeper_keep_recent(&small, 12), 3);
    // One huge newest message is kept on its own rather than dropped — and the
    // count never falls to zero.
    let mut one_huge: Vec<Value> = (0..6).map(|index| message(index, 200)).collect();
    one_huge.push(message(6, 200_000));
    assert_eq!(deeper_keep_recent(&one_huge, 12), 2);
}

/// A pass is archived in the session memory scope under a coverage key, so a
/// later pass cannot overwrite an earlier pass's detail (the `session_summaries`
/// table keeps only the newest row per session).
#[test]
fn a_compression_pass_is_archived_in_session_memory() {
    let outcome = CompressionOutcome {
        summary: "1. Completed Work: shipped the per-round tool budget".to_string(),
        covered_messages: 42,
        boundary_text: "anchor".to_string(),
        summary_usage: SummaryUsage::default(),
    };
    let entry = session_archive_entry(&outcome);
    assert_eq!(entry["key"], "session-archive-42");
    assert_eq!(entry["scope"], "session");
    assert_eq!(entry["content"], outcome.summary);
    let later = session_archive_entry(&CompressionOutcome {
        covered_messages: 60,
        ..outcome
    });
    assert_ne!(later["key"], "session-archive-42");
}

/// The checkpoint note is the imperative the framing pointers are not: it
/// names the archive key the pass wrote and a discovery action that needs no
/// invented query, so every compression path can hand the model a first move.
#[test]
fn a_compression_pass_queues_an_executable_checkpoint_note() {
    let outcome = CompressionOutcome {
        summary: "1. Completed Work: shipped the per-round tool budget".to_string(),
        covered_messages: 42,
        boundary_text: "anchor".to_string(),
        summary_usage: SummaryUsage::default(),
    };
    let note = render_compression_checkpoint(&outcome);
    assert!(note.contains("`history_recall` action `recent`"), "{note}");
    assert!(note.contains("`read`"), "{note}");
    assert!(note.contains("`grep`"), "{note}");
    assert!(note.contains("session-archive-42"), "{note}");
    assert!(note.contains("42 message(s)"), "{note}");
    assert!(note.contains("lossy"), "{note}");
    // A later pass names its own key, not the earlier one.
    let later = render_compression_checkpoint(&CompressionOutcome {
        covered_messages: 60,
        ..outcome
    });
    assert!(later.contains("session-archive-60"), "{later}");
    assert!(!later.contains("session-archive-42"), "{later}");
}

/// The compression checkpoint rides the same request-only tail slot as the
/// per-step memory note: it must not count as a block of the shape either, or
/// the first request after a compression would report a prefix break the
/// provider never saw.
#[test]
fn the_compression_checkpoint_note_is_not_part_of_the_prompt_shape() {
    let system = json!({ "role": "system", "content": "sys" });
    let summary = json!({
        "role": "user",
        "content": render_summary_message_body("1. Completed Work: x")
    });
    let user = json!({ "role": "user", "content": "hi" });
    let checkpoint = json!({
        "role": "system",
        "content": format!("{CONTEXT_COMPRESSION_CHECKPOINT_MARKER}\ncheckpoint")
    });
    let step = json!({
        "role": "system",
        "content": format!("{CONTEXT_MEMORY_STEP_MARKER}\nMEMORY (matched, verify before relying): t")
    });
    let snapshot = |messages: Vec<Value>| json!({ "messages": messages });

    let with_notes = snapshot(vec![
        system.clone(),
        summary.clone(),
        user.clone(),
        checkpoint,
        step,
    ]);
    let plain = snapshot(vec![system, summary, user]);
    assert_eq!(prompt_shape(&with_notes).blocks.len(), 3);
    assert_eq!(
        first_prefix_break(
            &prompt_shape(&with_notes),
            "model-a",
            &prompt_shape(&plain),
            "model-a",
            plain["messages"].as_array().unwrap(),
        ),
        None,
        "request-only tail notes must not report a prefix break"
    );
}

#[test]
fn split_keeps_tool_rounds_together_and_counts_frontend_messages() {
    let messages = vec![
        json!({ "role": "system", "content": "system prompt" }),
        json!({ "role": "user", "content": "first request" }),
        json!({
            "role": "assistant",
            "content": null,
            "tool_calls": [{ "id": "c1", "type": "function",
                "function": { "name": "f", "arguments": "{}" } }]
        }),
        json!({ "role": "tool", "tool_call_id": "c1", "content": "result" }),
        json!({ "role": "assistant", "content": "answer one" }),
        json!({ "role": "user", "content": "second request" }),
    ];
    let split = split_context_for_compression(messages, 2);

    assert_eq!(split.pinned.len(), 1);
    assert_eq!(split.recent.len(), 2);
    assert_eq!(split.older.len(), 3);
    // Only the user message counts as frontend history in `older`; the
    // tool round is backend-only.
    assert_eq!(split.covered_frontend, 1);
    assert_eq!(split.boundary_text, "first request");
}

#[test]
fn split_keeps_a_non_empty_tail_when_the_round_ends_on_a_tool_result() {
    let messages = vec![
        json!({ "role": "user", "content": "u1" }),
        json!({ "role": "assistant", "content": "a1" }),
        json!({ "role": "user", "content": "u2" }),
        json!({
            "role": "assistant",
            "content": null,
            "tool_calls": [{ "id": "c", "type": "function",
                "function": { "name": "f", "arguments": "{}" } }]
        }),
        json!({ "role": "tool", "tool_call_id": "c", "content": "r" }),
    ];
    let split = split_context_for_compression(messages, 2);
    // The tail may not START inside the tool round, so the split walks BACK:
    // the user's live request stays verbatim in `recent` (with its whole
    // round) and only the settled part is summarized. Summarizing everything
    // would have retried the request with a summary and no question.
    assert_eq!(split.recent.len(), 3);
    assert_eq!(split.recent[0]["content"], json!("u2"));
    assert!(is_clean_split_boundary(&split.recent[0]));
    assert_eq!(split.older.len(), 2);
    assert_eq!(split.covered_frontend, 2);
    // Both covered frontend messages become anchors, oldest first.
    assert_eq!(boundary_anchors(&split.boundary_text), vec!["u1", "a1"]);
}

#[test]
fn split_keeps_per_turn_blocks_out_of_the_static_head() {
    let messages = vec![
        json!({ "role": "system", "content": "sys prompt" }),
        json!({ "role": "user", "content": "INTERNAL CONTEXT - ACTIVE SKILLS (root: x)." }),
        json!({ "role": "user", "content": "u1" }),
        json!({ "role": "assistant", "content": "a1" }),
        json!({ "role": "user", "content": "u2" }),
        json!({ "role": "assistant", "content": "a2" }),
        json!({ "role": "system", "content": format!("{CONTEXT_TURN_MARKER}\nclock") }),
        json!({ "role": "system", "content": format!("{CONTEXT_MISSION_MARKER}\nmission") }),
        json!({ "role": "user", "content": "u3" }),
    ];
    let split = split_context_for_compression(messages, 2);
    // Only the stable head stays pinned: the system prompt and the skills
    // block. The clock note and the mission report are per-turn scaffolding and
    // must sit AFTER the summary, never in front of the cached prefix.
    assert_eq!(split.pinned.len(), 2);
    assert_eq!(split.tail_blocks.len(), 2);
    assert!(split.tail_blocks[0]["content"]
        .as_str()
        .unwrap()
        .starts_with(CONTEXT_TURN_MARKER));
    assert!(split.tail_blocks[1]["content"]
        .as_str()
        .unwrap()
        .starts_with(CONTEXT_MISSION_MARKER));
}

#[test]
fn only_system_scaffolding_is_a_tail_block() {
    assert!(is_tail_context_block(&json!({
        "role": "system",
        "content": format!("{CONTEXT_MISSION_MARKER}\nmission")
    })));
    assert!(!is_tail_context_block(&json!({
        "role": "system",
        "content": "the real system prompt"
    })));
    assert!(!is_tail_context_block(&json!({
        "role": "user",
        "content": format!("{CONTEXT_TURN_MARKER}\nnot a system block")
    })));
}

#[test]
fn split_reports_no_split_when_no_clean_boundary_exists() {
    let call = json!({
        "role": "assistant",
        "content": null,
        "tool_calls": [{ "id": "c", "type": "function",
            "function": { "name": "f", "arguments": "{}" } }]
    });
    let messages = vec![
        call.clone(),
        json!({ "role": "tool", "tool_call_id": "c", "content": "r1" }),
        json!({ "role": "tool", "tool_call_id": "c", "content": "r2" }),
        json!({ "role": "tool", "tool_call_id": "c", "content": "r3" }),
    ];
    let split = split_context_for_compression(messages, 1);
    // Nothing here may START a kept window, so the tail comes out empty and
    // the pass is refused instead of replacing the whole prompt with a
    // summary that would carry the live request off with it.
    assert!(split.recent.is_empty());
    assert_eq!(split.older.len(), 4);
    assert!(!compression_is_worthwhile(
        &split.older,
        &split.recent,
        CompressionTrigger::Window,
        split.covered_frontend,
    ));
}

#[test]
fn compression_is_not_worthwhile_below_the_minimum() {
    let older = vec![
        json!({ "role": "user", "content": "u1" }),
        json!({ "role": "user", "content": "u2" }),
        json!({ "role": "user", "content": "u3" }),
        json!({ "role": "user", "content": "u4" }),
    ];
    let recent = vec![json!({ "role": "user", "content": "tail" })];
    assert_eq!(older.len(), CONTEXT_MIN_COMPRESS_MESSAGES);
    assert!(compression_is_worthwhile(
        &older,
        &recent,
        CompressionTrigger::Window,
        0
    ));
    // One message short of the floor: a full summary call plus a cold
    // re-prefill would buy less than it costs.
    assert!(!compression_is_worthwhile(
        &older[..older.len() - 1],
        &recent,
        CompressionTrigger::Window,
        0
    ));
    // No kept window at all is never a valid pass.
    assert!(!compression_is_worthwhile(
        &older,
        &[],
        CompressionTrigger::Window,
        0
    ));
    // A model switch with nothing new since the last summary must NOT
    // re-summarize an already-summarized transcript (each pass is lossy).
    assert!(!compression_is_worthwhile(
        &older,
        &recent,
        CompressionTrigger::ModelSwitch,
        CONTEXT_SWITCH_MIN_NEW_MESSAGES - 1
    ));
    assert!(compression_is_worthwhile(
        &older,
        &recent,
        CompressionTrigger::ModelSwitch,
        CONTEXT_SWITCH_MIN_NEW_MESSAGES
    ));
}

#[test]
fn count_frontend_messages_ignores_a_backend_interim_assistant() {
    let messages = vec![
        json!({ "role": "user", "content": "u1" }),
        json!({ "role": "assistant", "content": "interim answer" }),
        json!({
            "role": "user",
            "content": format!("{CONTEXT_CONTINUE_MARKER}\nkeep going")
        }),
        json!({ "role": "assistant", "content": "final answer" }),
    ];
    let (covered, anchors) = count_frontend_messages(&messages);
    // u1 + the turn-ending assistant; the interim reply is not a turn end, so
    // it must not shift the coverage past the real boundary.
    assert_eq!(covered, 2);
    assert_eq!(anchors.last().map(String::as_str), Some("final answer"));
}

#[test]
fn count_frontend_messages_counts_a_turn_ending_assistant() {
    let ending = vec![
        json!({ "role": "user", "content": "u1" }),
        json!({ "role": "assistant", "content": "answer one" }),
    ];
    let (covered, anchors) = count_frontend_messages(&ending);
    assert_eq!(covered, 2);
    assert_eq!(anchors.last().map(String::as_str), Some("answer one"));

    // The same reply followed by a background result is a HOLD, not a turn
    // end: the UI history never had it as its own message.
    let held = vec![
        json!({ "role": "user", "content": "u1" }),
        json!({ "role": "assistant", "content": "holding for the background task" }),
        json!({
            "role": "user",
            "content": format!("{BACKGROUND_RESULT_PREFIX}\nresult")
        }),
    ];
    let (covered, anchors) = count_frontend_messages(&held);
    assert_eq!(covered, 1);
    assert_eq!(anchors.last().map(String::as_str), Some("u1"));
}

#[test]
fn rebuild_places_the_summary_as_a_user_message() {
    let rebuilt = rebuild_context_messages(
        vec![json!({ "role": "system", "content": "sys" })],
        Some("summary body".to_string()),
        None,
        Vec::new(),
        vec![json!({ "role": "user", "content": "tail" })],
    );
    assert_eq!(rebuilt.len(), 3);
    assert_eq!(rebuilt[1]["role"], json!("user"));
    let content = rebuilt[1]["content"].as_str().unwrap();
    assert_eq!(extract_summary_body(content).as_deref(), Some("summary body"));
}

#[test]
fn rebuild_keeps_per_turn_blocks_after_the_summary() {
    let rebuilt = rebuild_context_messages(
        vec![json!({ "role": "system", "content": "sys" })],
        Some("summary body".to_string()),
        Some(json!({ "role": "system", "content": format!("{CONTEXT_TODO_MARKER}\ntodo") })),
        vec![json!({ "role": "system", "content": format!("{CONTEXT_MISSION_MARKER}\nmission") })],
        vec![json!({ "role": "user", "content": "tail" })],
    );
    // static head → summary → todo → per-turn scaffolding → kept window
    assert_eq!(rebuilt.len(), 5);
    assert!(rebuilt[1]["content"]
        .as_str()
        .unwrap()
        .starts_with(CONTEXT_SUMMARY_MARKER));
    assert!(rebuilt[2]["content"]
        .as_str()
        .unwrap()
        .starts_with(CONTEXT_TODO_MARKER));
    assert!(rebuilt[3]["content"]
        .as_str()
        .unwrap()
        .starts_with(CONTEXT_MISSION_MARKER));
    assert_eq!(rebuilt[4]["content"], json!("tail"));
}

#[test]
fn context_overflow_errors_are_recognized() {
    assert!(is_context_overflow_error(
        "This model's maximum context length is 131072 tokens"
    ));
    assert!(is_context_overflow_error(
        "400 {\"error\":{\"code\":\"context_length_exceeded\"}}"
    ));
    assert!(is_context_overflow_error("Request too large for the model"));
    assert!(!is_context_overflow_error("Insufficient account funds"));
    assert!(!is_context_overflow_error("connection reset by peer"));
}

#[test]
fn retryable_statuses_cover_the_transient_relay_errors() {
    for status in [408, 429, 500, 502, 503, 504, 529] {
        assert!(
            is_retryable_status(reqwest::StatusCode::from_u16(status).unwrap()),
            "{status} should be retryable"
        );
    }
    for status in [400, 401, 403, 404, 422] {
        assert!(
            !is_retryable_status(reqwest::StatusCode::from_u16(status).unwrap()),
            "{status} must not be retried"
        );
    }
}

#[test]
fn retry_after_header_parses_seconds_and_caps() {
    let mut headers = reqwest::header::HeaderMap::new();
    assert_eq!(parse_retry_after_header(&headers), None);

    headers.insert("retry-after", "7".parse().unwrap());
    assert_eq!(parse_retry_after_header(&headers), Some(Duration::from_secs(7)));

    // Hostile values are capped so a header cannot stall the turn.
    headers.insert("retry-after", "9999".parse().unwrap());
    assert_eq!(
        parse_retry_after_header(&headers),
        Some(Duration::from_secs(30))
    );

    // The HTTP-date form is deliberately ignored (falls back to backoff).
    headers.insert(
        "retry-after",
        "Wed, 21 Oct 2026 07:28:00 GMT".parse().unwrap(),
    );
    assert_eq!(parse_retry_after_header(&headers), None);
}

#[test]
fn premature_connection_close_is_retryable() {
    // hyper's message when a chunked body ends before the terminator, as it
    // reads once `error_chain_text` has appended it to reqwest's wrapper.
    assert!(is_retryable_network_error(
        "error sending request for url (https://relay/v1): connection closed before message completed"
    ));
}

// ─── Transport errors and their cause chain ──────────────────────────────────
//
// reqwest 0.12 prints only its wrapper (`error decoding response body`); the
// reason lives in the `source()` chain. Matching the wrapper alone never
// retried a dropped stream.

/// A two-level error: its own text, and whatever it wraps.
#[derive(Debug)]
struct Wrapped(&'static str, Option<Box<Wrapped>>);

impl std::fmt::Display for Wrapped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Wrapped {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.1
            .as_deref()
            .map(|inner| inner as &(dyn std::error::Error + 'static))
    }
}

#[test]
fn error_chain_text_appends_every_cause() {
    let inner = Wrapped("connection reset by peer", None);
    let middle = Wrapped(
        "hyper::Error(IncompleteMessage)",
        Some(Box::new(inner)),
    );
    let outer = Wrapped(
        "error decoding response body",
        Some(Box::new(middle)),
    );
    assert_eq!(
        stream::error_chain_text(&outer),
        "error decoding response body: hyper::Error(IncompleteMessage): connection reset by peer"
    );
    // An error without a cause is its own text, unchanged.
    assert_eq!(
        stream::error_chain_text(&Wrapped("timed out", None)),
        "timed out"
    );
}

#[test]
fn dropped_stream_is_retryable_only_through_its_cause_chain() {
    // The wrapper reqwest 0.12 exposes — what the request log used to hold.
    let wrapper = "error decoding response body";
    assert!(!is_retryable_network_error(wrapper));

    // The same error with its cause appended is what the retry rules match.
    let cause = Wrapped(
        "error decoding response body",
        Some(Box::new(Wrapped(
            "connection closed before message completed",
            None,
        ))),
    );
    assert!(is_retryable_network_error(&stream::error_chain_text(&cause)));

    // A cause that names no transient condition stays final.
    let final_err = Wrapped(
        "error sending request for url (https://relay/v1)",
        Some(Box::new(Wrapped("invalid DNS name", None))),
    );
    assert!(!is_retryable_network_error(&stream::error_chain_text(
        &final_err
    )));
}

/// A real `reqwest::Error` of the class behind "error decoding response
/// body": a local server sends the response head and a data chunk, then
/// closes the socket without the terminating chunk.
#[tokio::test]
async fn cut_off_chunked_body_is_a_retryable_decode_error() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("accept");
        // Drain the request head (a GET has no body to wait for).
        let mut buf = [0u8; 1024];
        let mut head = Vec::new();
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = socket.read(&mut buf).expect("read request");
            assert!(n > 0, "client closed before sending its head");
            head.extend_from_slice(&buf[..n]);
        }
        socket
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                  Transfer-Encoding: chunked\r\n\r\n9\r\ndata: hi\n\n\r\n",
            )
            .expect("write head and chunk");
        socket.flush().expect("flush");
        // Dropping the socket without the `0\r\n\r\n` terminator cuts the body.
    });

    let client = stream::build_stream_client().expect("stream client");
    let url = format!("http://{addr}/v1/chat/completions");
    let res = tokio::time::timeout(Duration::from_secs(10), client.get(&url).send())
        .await
        .expect("send timed out")
        .expect("request failed");

    use futures_util::StreamExt;
    let mut body = res.bytes_stream();
    // Bound the read so a server that never closes cannot hang the test.
    let read = tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(item) = body.next().await {
            if let Err(err) = item {
                return Err(err);
            }
        }
        Ok(())
    })
    .await;
    server.join().expect("server thread panicked");
    let err = match read {
        Err(_elapsed) => panic!("the cut-off body neither errored nor ended"),
        Ok(Ok(())) => panic!("the body ended cleanly although it was cut off"),
        Ok(Err(err)) => err,
    };

    // The wrapper the request log used to stop at.
    // A failed body read carries no URL, unlike a failed send.
    assert_eq!(err.to_string(), "error decoding response body");
    assert!(err.is_decode(), "a body that fails mid-stream is a decode error");
    assert!(stream::is_retryable_transport_error(&err));
    // The chain names the cause; the wrapper alone does not.
    let chain = stream::error_chain_text(&err);
    assert!(chain.starts_with("error decoding response body"), "{chain}");
    assert!(chain.len() > err.to_string().len(), "{chain}");
}

#[test]
fn estimate_prompt_tokens_counts_messages_and_tools() {
    let messages = vec![
        json!({ "role": "user", "content": "abcdefgh" }),
        json!({ "role": "assistant", "content": "ijkl" }),
    ];
    let tools = vec![json!({ "type": "function", "function": { "name": "t", "description": "xy" } })];
    // ASCII rounds up PER STRING (3 + 1 + the tool JSON) instead of once over
    // the total, so a short message is never free; a wide character counts as
    // a full token, which is what makes a Chinese prompt estimate honest.
    let per =
        |chars: usize| (chars + TOKEN_ESTIMATE_CHARS_PER_TOKEN - 1) / TOKEN_ESTIMATE_CHARS_PER_TOKEN;
    let expected = per(8) + per(4) + per(tools[0].to_string().chars().count());
    assert_eq!(estimate_prompt_tokens(&messages, &tools), expected);
    assert_eq!(estimate_prompt_tokens(&[], &[]), 0);
}

#[test]
fn estimate_prompt_tokens_counts_reasoning_content() {
    let per = |chars: usize| (chars + TOKEN_ESTIMATE_CHARS_PER_TOKEN - 1) / TOKEN_ESTIMATE_CHARS_PER_TOKEN;
    let plain = vec![json!({ "role": "assistant", "content": "abcd" })];
    let with_reasoning = vec![json!({
        "role": "assistant",
        "content": "abcd",
        "reasoning_content": "abcdefgh"
    })];
    assert_eq!(
        estimate_prompt_tokens(&with_reasoning, &[]),
        estimate_prompt_tokens(&plain, &[]) + per(8)
    );
    // A reasoning-only message (a DeepSeek tool-call round) counts too — this
    // is the block the estimate used to drop entirely.
    let reasoning_only = vec![json!({ "role": "assistant", "reasoning_content": "abcdefgh" })];
    assert_eq!(estimate_prompt_tokens(&reasoning_only, &[]), per(8));
}

#[test]
fn scaled_estimate_applies_the_measured_scale_and_clamps() {
    assert_eq!(scaled_estimate(1000, None), 1000);
    assert_eq!(scaled_estimate(1000, Some(1.5)), 1500);
    // A scale outside the band is clamped, not honoured.
    assert_eq!(scaled_estimate(1000, Some(10.0)), 2500);
    assert_eq!(scaled_estimate(1000, Some(0.1)), 800);
    // Zero stays zero, a non-finite reading is ignored.
    assert_eq!(scaled_estimate(0, Some(2.0)), 0);
    assert_eq!(scaled_estimate(1000, Some(f32::NAN)), 1000);
}

#[test]
fn next_prompt_scale_is_an_ewma_clamped_to_the_band() {
    // The first reading sets the scale outright.
    assert_eq!(next_prompt_scale(None, 1200, 1000), Some(1.2));
    // Later readings average in.
    let next = next_prompt_scale(Some(1.0), 2000, 1000).unwrap();
    assert!((next - 1.5).abs() < 1e-6, "{next}");
    // No usage / empty prompt leaves the previous value untouched.
    assert_eq!(next_prompt_scale(Some(1.2), 0, 1000), Some(1.2));
    assert_eq!(next_prompt_scale(Some(1.2), 1200, 0), Some(1.2));
    assert_eq!(next_prompt_scale(None, 0, 0), None);
    // A wild report is clamped before it enters the average.
    let wild = next_prompt_scale(None, 9_000, 1000).unwrap();
    assert!((wild - MAX_TOKEN_ESTIMATE_SCALE).abs() < 1e-6, "{wild}");
}

#[test]
fn first_prefix_break_names_the_first_differing_block() {
    let system = json!({ "role": "system", "content": "sys" });
    let user = json!({ "role": "user", "content": "hi" });
    let assistant = json!({ "role": "assistant", "content": "hello" });
    let snapshot = |messages: Vec<Value>, tools: Vec<Value>| {
        json!({ "messages": messages, "tools": tools })
    };
    let kind_of = |previous: &Value, current: &Value, same_model: bool| {
        first_prefix_break(
            &prompt_shape(previous),
            "model-a",
            &prompt_shape(current),
            if same_model { "model-a" } else { "model-b" },
            current["messages"].as_array().unwrap(),
        )
    };

    let base = snapshot(vec![system.clone(), user.clone()], vec![]);
    // A pure append is the cache-hit case: nothing broke.
    let grown = snapshot(
        vec![system.clone(), user.clone(), assistant.clone()],
        vec![],
    );
    assert_eq!(kind_of(&base, &grown, true), None);

    // A changed tool list moves every following token: whole-prompt loss.
    let tooled = snapshot(
        vec![system.clone(), user.clone()],
        vec![json!({ "type": "function", "function": { "name": "t" } })],
    );
    assert_eq!(kind_of(&base, &tooled, true).as_deref(), Some("tools"));

    // A different model is named before any block comparison.
    assert_eq!(kind_of(&base, &tooled, false).as_deref(), Some("model"));

    // The system prompt changed → the very first block.
    let other_system = snapshot(
        vec![
            json!({ "role": "system", "content": "sys v2" }),
            user.clone(),
        ],
        vec![],
    );
    assert_eq!(
        kind_of(&base, &other_system, true).as_deref(),
        Some("system@0")
    );

    // A compaction swaps the user turn for a session summary.
    let summary = json!({
        "role": "user",
        "content": format!("{CONTEXT_SUMMARY_MARKER}\nsummary body")
    });
    let compacted = snapshot(vec![system.clone(), summary], vec![]);
    assert_eq!(
        kind_of(&base, &compacted, true).as_deref(),
        Some("summary@1")
    );

    // A changing volatile block is named by its marker.
    let todo = json!({
        "role": "user",
        "content": format!("{CONTEXT_TODO_MARKER}\n- [ ] a")
    });
    let todo_v2 = json!({
        "role": "user",
        "content": format!("{CONTEXT_TODO_MARKER}\n- [x] a")
    });
    let before = snapshot(vec![system.clone(), todo], vec![]);
    let after = snapshot(vec![system.clone(), todo_v2], vec![]);
    assert_eq!(kind_of(&before, &after, true).as_deref(), Some("todo@1"));

    // A shorter list is a truncation, not an append.
    assert_eq!(
        kind_of(&grown, &base, true).as_deref(),
        Some("truncated@2")
    );
}

/// A round's tool output shares one budget instead of each call spending the
/// per-result cap, because every appended character is prefill the provider
/// pays again on the next request.
#[test]
fn a_round_shares_one_tool_output_budget() {
    assert_eq!(
        super::engine::round_tool_shares(16_000, 4),
        vec![4_000, 4_000, 4_000, 4_000]
    );
    // A crowded round keeps the readable floor rather than a slice nobody can
    // use: the floor wins over the budget on purpose.
    assert_eq!(
        super::engine::round_tool_shares(4_000, 4),
        vec![2_500, 2_500, 2_500, 2_500]
    );
    // One call takes the whole budget (the engine skips single-call rounds).
    assert_eq!(super::engine::round_tool_shares(16_000, 1), vec![16_000]);
}

/// A compression both cuts the history and rewrites the block behind the cut,
/// so the first differing fingerprint is a shift, not the block that changed.
/// Naming the shift keeps `skills@1` / `system@0` from reporting a layout
/// problem where the compressor had already paid the whole prefix.
#[test]
fn a_shorter_prompt_is_named_a_truncation_before_the_block_that_moved() {
    let system = json!({ "role": "system", "content": "sys" });
    let skills = json!({ "role": "user", "content": "INTERNAL CONTEXT - ACTIVE SKILLS (root: x)" });
    let old_user = json!({ "role": "user", "content": "a long question" });
    let old_answer = json!({ "role": "assistant", "content": "a long answer" });
    let summary = json!({
        "role": "user",
        "content": format!("{CONTEXT_SUMMARY_MARKER}\nsummary body")
    });
    let before = json!({
        "messages": [system.clone(), skills.clone(), old_user, old_answer],
    });
    let after = json!({
        "messages": [system, skills, summary],
    });
    assert_eq!(
        first_prefix_break(
            &prompt_shape(&before),
            "model-a",
            &prompt_shape(&after),
            "model-a",
            after["messages"].as_array().unwrap(),
        )
        .as_deref(),
        // 3 blocks survive: system, skills, summary — the cut starts there.
        Some("truncated@3"),
        "a compression must be named as one, not blamed on the block it moved"
    );
}

/// The per-step memory note rides at the tail of one request and is replaced
/// by the next round's messages. It must not count as a block of the shape,
/// or every tool round would report a prefix break the provider never saw.
#[test]
fn the_step_memory_note_is_not_part_of_the_prompt_shape() {
    let system = json!({ "role": "system", "content": "sys" });
    let user = json!({ "role": "user", "content": "hi" });
    let assistant = json!({ "role": "assistant", "content": "hello" });
    let tool = json!({ "role": "tool", "tool_call_id": "c1", "content": "ok" });
    let note = |title: &str| {
        json!({
            "role": "system",
            "content": format!("{CONTEXT_MEMORY_STEP_MARKER}\nMEMORY (matched, verify before relying): {title}")
        })
    };
    let snapshot = |messages: Vec<Value>| json!({ "messages": messages });

    let round_one = snapshot(vec![
        system.clone(),
        user.clone(),
        assistant.clone(),
        tool.clone(),
        note("step one"),
    ]);
    let round_two = snapshot(vec![
        system.clone(),
        user.clone(),
        assistant.clone(),
        tool.clone(),
        assistant.clone(),
        tool.clone(),
        note("step two"),
    ]);

    assert_eq!(
        prompt_shape(&round_one).blocks.len(),
        4,
        "the trailing note is not a block"
    );
    assert_eq!(
        first_prefix_break(
            &prompt_shape(&round_one),
            "model-a",
            &prompt_shape(&round_two),
            "model-a",
            round_two["messages"].as_array().unwrap(),
        ),
        None,
        "a note behind the last message must not report a prefix break"
    );
}

// ─── Empty-completion detection ─────────────────────────────────────────────
//
// A relay can close an aborted generation with a usage chunk and `[DONE]` and
// nothing else (no content, no tool call, no `finish_reason`). Once accepted as
// an answer it ended the turn silently, leaving the previous partial text on
// screen and the task unfinished — `stream_llm_request` now treats it as a
// failed attempt instead.

fn tool_call(id: &str) -> (String, String, String) {
    (id.to_string(), "run_shell".to_string(), "{}".to_string())
}

#[test]
fn empty_completion_is_unusable_without_content_or_tool_call() {
    assert!(stream::is_empty_completion("", &[]));
    // Whitespace-only replies are empty too (models emit those on a stall).
    assert!(stream::is_empty_completion("  \n\t ", &[]));
}

#[test]
fn empty_completion_accepts_content_or_tool_call() {
    assert!(!stream::is_empty_completion("done", &[]));
    // A tool call is a usable round even without narration.
    assert!(!stream::is_empty_completion("", &[tool_call("call_1")]));
    assert!(!stream::is_empty_completion("reading", &[tool_call("call_1")]));
}

// ─── Tool-round history message ─────────────────────────────────────────────
//
// The round's narration must survive into the request history: the UI shows it,
// and a model that cannot see what it just told the user re-reads files and
// repeats itself mid-turn. A round with no narration keeps `null`.

fn streamed_call(id: &str) -> Value {
    json!({ "id": id, "type": "function", "function": { "name": "run_shell", "arguments": "{}" } })
}

#[test]
fn tool_round_message_keeps_the_narration() {
    let msg = stream::assistant_tool_message("我先读一下稿件。", "", vec![streamed_call("c1")]);
    assert_eq!(msg["role"], json!("assistant"));
    assert_eq!(msg["content"], json!("我先读一下稿件。"));
    assert_eq!(msg["tool_calls"], json!([streamed_call("c1")]));
    assert!(msg.get("reasoning_content").is_none());
}

#[test]
fn tool_round_message_leaves_silent_rounds_null() {
    let msg = stream::assistant_tool_message("   ", "", vec![streamed_call("c1")]);
    assert_eq!(msg["content"], Value::Null);
}

#[test]
fn tool_round_message_carries_thinking_along() {
    let msg = stream::assistant_tool_message("done", "让我看看目录", vec![]);
    assert_eq!(msg["reasoning_content"], json!("让我看看目录"));
}

// ─── Content-part normalization ─────────────────────────────────────────────
//
// One attachment must never fail a whole turn: a gateway that only takes text
// and images answers a `file` part with
// `400 invalid_request_error … file content parts are not supported here; send
// the image as an image_url part`. The payload decides, the capability decides,
// and neither is left to the caller.

fn user_body(parts: Value) -> Value {
    json!({
        "messages": [
            { "role": "system", "content": "sys" },
            { "role": "user", "content": parts },
        ]
    })
}

fn file_part(name: &str, data: &str) -> Value {
    json!({ "type": "file", "file": { "filename": name, "file_data": data } })
}

#[test]
fn unresolved_stored_payload_becomes_a_text_part() {
    // `attachment://…` is a payload the reader could not inflate (its file is
    // gone). Forwarding it as an image URL fails the request on every retry, so
    // it degrades to a named text part — and a real data URL is left alone.
    let mut body = user_body(json!([
        { "type": "text", "text": "看图" },
        { "type": "image_url", "image_url": { "url": "attachment://abc.dataurl" } },
        { "type": "image_url", "image_url": { "url": "data:image/png;base64,AAAA" } },
    ]));
    stream::normalize_content_parts(&mut body);
    let parts = body["messages"][1]["content"].as_array().unwrap();
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[1]["type"], json!("text"));
    assert!(parts[1]["text"]
        .as_str()
        .unwrap()
        .contains("attachment://abc.dataurl"));
    assert_eq!(parts[2]["type"], json!("image_url"));
    assert_eq!(
        parts[2]["image_url"]["url"],
        json!("data:image/png;base64,AAAA")
    );
}

#[test]
fn image_inside_a_file_part_becomes_an_image_url() {
    // A mis-classified screenshot: the part type says file, the bytes say png.
    let mut body = user_body(json!([
        { "type": "text", "text": "看图" },
        file_part("screenshot.avif", "data:image/avif;base64,AAAA"),
    ]));
    stream::normalize_content_parts(&mut body);
    let parts = body["messages"][1]["content"].as_array().unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0]["type"], json!("text"));
    assert_eq!(parts[1]["type"], json!("image_url"));
    assert_eq!(parts[1]["image_url"]["url"], json!("data:image/avif;base64,AAAA"));
}

// ─── Strict tool-pair sanitization ──────────────────────────────────────────
//
// DashScope validates a tighter shape than the lenient sanitizer pairs for:
// every `tool` response must sit in the block directly following its
// assistant, and that block must answer every declared id exactly once. Where
// the two rules diverge the lenient version blesses a sequence the provider
// then rejects with `400 … The tool_call_id in the response message does not
// match the tool_call_id in the tool_call`. On the sequences the chat loop
// builds the strict pass is a no-op.

fn round_assistant(ids: &[&str]) -> Value {
    json!({
        "role": "assistant",
        "content": null,
        "tool_calls": ids.iter().map(|id| streamed_call(id)).collect::<Vec<_>>(),
    })
}

fn tool_response(id: &str) -> Value {
    json!({ "role": "tool", "tool_call_id": id, "content": "ok" })
}

#[test]
fn strict_sanitize_keeps_healthy_rounds_and_between_round_messages() {
    let mut messages = vec![
        json!({ "role": "user", "content": "start" }),
        round_assistant(&["c1"]),
        tool_response("c1"),
        // Injections and narrations between rounds are fine: they sit after
        // the whole block, never inside one.
        json!({ "role": "user", "content": "injected note" }),
        round_assistant(&["c2", "c3"]),
        tool_response("c2"),
        tool_response("c3"),
        json!({ "role": "assistant", "content": "answer" }),
    ];
    let expected = messages.clone();
    sanitize_tool_pairs_strict(&mut messages);
    assert_eq!(messages, expected);
}

#[test]
fn strict_sanitize_drops_a_response_not_adjacent_to_its_assistant() {
    // The lenient sanitizer pairs T(c1) with A(c1) across the interleaved
    // user message; DashScope rejects exactly this shape — so the strict
    // version must drop the orphan response AND the now-incomplete round.
    let mut messages = vec![
        json!({ "role": "user", "content": "start" }),
        round_assistant(&["c1"]),
        json!({ "role": "user", "content": "interrupted" }),
        tool_response("c1"),
    ];
    sanitize_tool_pairs_strict(&mut messages);
    assert_eq!(
        messages,
        vec![
            json!({ "role": "user", "content": "start" }),
            json!({ "role": "user", "content": "interrupted" }),
        ]
    );
}

#[test]
fn strict_sanitize_drops_duplicate_and_orphaned_responses() {
    // One response per declared id, in the block: the second T(c1) is a
    // duplicate, T(c9) answers nothing.
    let mut messages = vec![
        round_assistant(&["c1", "c2"]),
        tool_response("c1"),
        tool_response("c1"),
        tool_response("c9"),
        tool_response("c2"),
        json!({ "role": "assistant", "content": "answer" }),
    ];
    sanitize_tool_pairs_strict(&mut messages);
    assert_eq!(
        messages,
        vec![
            round_assistant(&["c1", "c2"]),
            tool_response("c1"),
            tool_response("c2"),
            json!({ "role": "assistant", "content": "answer" }),
        ]
    );
}

#[test]
fn strict_sanitize_drops_an_incomplete_round_with_its_block() {
    // T(c2) never arrived (a dropped/cancelled round): the assistant and the
    // whole block go — a partial round is rejected wholesale.
    let mut messages = vec![
        round_assistant(&["c1", "c2"]),
        tool_response("c1"),
        json!({ "role": "user", "content": "next" }),
    ];
    sanitize_tool_pairs_strict(&mut messages);
    assert_eq!(messages, vec![json!({ "role": "user", "content": "next" })]);
}

#[test]
fn strict_sanitize_drops_a_duplicated_id_only_once_per_occurrence() {
    // Two calls sharing one id (a relay repeat): ensure_tool_call_ids
    // normally prevents this, but the strict pass must still consume one
    // response per occurrence and keep the round when both are answered.
    let mut messages = vec![
        round_assistant(&["c1", "c1"]),
        tool_response("c1"),
        tool_response("c1"),
    ];
    let expected = messages.clone();
    sanitize_tool_pairs_strict(&mut messages);
    assert_eq!(messages, expected);
}

// ─── Tool-pairing error classifier ──────────────────────────────────────────
//
// The turn can repair a pairing rejection (drop the offending round, retry
// once); it must be classified instead of staying fatal.

#[test]
fn pairing_error_classifier_matches_the_provider_phrasings() {
    assert!(is_tool_pairing_error(
        "<400> InternalError.Algo.InvalidParameter: The tool_call_id in the response message does not match the tool_call_id in the tool_call: messages: message[24]."
    ));
    assert!(is_tool_pairing_error(
        "400: An assistant message with 'tool_calls' must be followed by tool messages responding to each 'tool_call_id'."
    ));
    assert!(is_tool_pairing_error(
        "400: Messages with role 'tool' must be a response to a preceding message with 'tool_calls'"
    ));
    assert!(is_tool_pairing_error(
        "400 InvalidParameter: The following tool_call_ids did not have response messages: message[296].role"
    ));
    // Ordinary upstream failures must not trigger the repair.
    assert!(!is_tool_pairing_error("429: rate limited"));
    assert!(!is_tool_pairing_error(
        "400: maximum context length exceeded"
    ));
    assert!(!is_tool_pairing_error("stream closed without finish_reason/[DONE]"));
}

#[test]
fn reported_message_index_parses_the_reported_position() {
    assert_eq!(
        reported_message_index(
            "<400> InternalError.Algo.InvalidParameter: The tool_call_id in the response message does not match the tool_call_id in the tool_call: messages: message[24]."
        ),
        Some(24)
    );
    // The `messages:` prefix must not swallow the bracketed index.
    assert_eq!(
        reported_message_index("…must be followed by tool messages: message[296].role"),
        Some(296)
    );
    assert_eq!(reported_message_index("400: tool_call_id mismatch"), None);
}

#[test]
fn message_id_map_lists_roles_and_ids_without_content() {
    let messages = vec![
        json!({ "role": "system", "content": "a very long system prompt" }),
        round_assistant(&["c1", "c2"]),
        tool_response("c1"),
        json!({ "role": "user", "content": "injected" }),
    ];
    let map = message_id_map(&messages);
    assert!(map.contains("[0] system\n"));
    assert!(map.contains("[1] assistant calls=c1,c2\n"));
    assert!(map.contains("[2] tool for=c1\n"));
    assert!(map.contains("[3] user\n"));
    assert!(!map.contains("very long system prompt"));
}

// ─── Pairing-repair round drop ──────────────────────────────────────────────
//
// `drop_tool_round` removes the round the provider's `message[N]` points at
// (assistant + its following tool block), keeping everything after it.

#[test]
fn drop_tool_round_removes_the_reported_round_and_keeps_the_rest() {
    let mut messages = vec![
        json!({ "role": "user", "content": "start" }),
        round_assistant(&["c1"]),
        tool_response("c1"),
        round_assistant(&["c2"]),
        tool_response("c2"),
        json!({ "role": "user", "content": "injected mid-turn" }),
    ];
    // message[3] is the second round's assistant.
    assert!(drop_tool_round(&mut messages, Some(3)));
    assert_eq!(
        messages,
        vec![
            json!({ "role": "user", "content": "start" }),
            round_assistant(&["c1"]),
            tool_response("c1"),
            json!({ "role": "user", "content": "injected mid-turn" }),
        ]
    );
}

#[test]
fn drop_tool_round_removes_the_whole_block_when_the_index_names_a_response() {
    let mut messages = vec![
        round_assistant(&["c1", "c2"]),
        tool_response("c1"),
        tool_response("c2"),
        json!({ "role": "user", "content": "after" }),
    ];
    // message[2] is the block's second tool response: the round goes whole.
    assert!(drop_tool_round(&mut messages, Some(2)));
    assert_eq!(messages, vec![json!({ "role": "user", "content": "after" })]);
}

#[test]
fn drop_tool_round_falls_back_to_the_last_round_without_a_usable_index() {
    let mut messages = vec![
        round_assistant(&["c1"]),
        tool_response("c1"),
        round_assistant(&["c2"]),
        tool_response("c2"),
    ];
    assert!(drop_tool_round(&mut messages, None));
    assert_eq!(
        messages,
        vec![round_assistant(&["c1"]), tool_response("c1")]
    );

    // An index outside the array behaves the same way.
    let mut messages = vec![round_assistant(&["c1"]), tool_response("c1")];
    assert!(drop_tool_round(&mut messages, Some(999)));
    assert!(messages.is_empty());
}

#[test]
fn drop_tool_round_is_a_noop_without_any_round() {
    let mut messages = vec![json!({ "role": "user", "content": "hi" })];
    assert!(!drop_tool_round(&mut messages, None));
    assert_eq!(messages.len(), 1);
}

#[test]
fn image_data_url_detection_ignores_case() {
    let mut body = user_body(json!([file_part("a.png", "DATA:IMAGE/PNG;base64,CCCC")]));
    stream::normalize_content_parts(&mut body);
    assert_eq!(body["messages"][1]["content"][0]["type"], json!("image_url"));
}

#[test]
fn unreadable_file_part_degrades_to_text_instead_of_failing_the_turn() {
    let mut body = user_body(json!([
        { "type": "text", "text": "这份稿子" },
        file_part("spec.docx", "data:application/vnd.openxmlformats-officedocument.wordprocessingml.document;base64,AAAA"),
    ]));
    stream::normalize_content_parts(&mut body);
    let parts = body["messages"][1]["content"].as_array().unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0]["type"], json!("text"));
    assert_eq!(parts[1]["type"], json!("text"));
    let note = parts[1]["text"].as_str().unwrap();
    // The transcript still names the file, so the model can ask about it.
    assert!(note.contains("spec.docx"), "{note}");
    assert!(note.contains("not sent"), "{note}");
    // No `file` part survives on the wire.
    assert!(!body.to_string().contains("\"type\":\"file\""));
}

#[test]
fn text_payload_inside_a_file_part_is_inlined_instead_of_dropped() {
    // `@scripts/user_admin` was stored by an older build as an
    // `application/octet-stream` `file` part, and it succeeded the provider
    // question only once the bytes themselves reached the prompt.
    let script = "IyEvdXNyL2Jpbi9lbnYgYmFzaAo="; // "#!/usr/bin/env bash\n"
    let data = format!("data:application/octet-stream;base64,{script}");
    let mut body = user_body(json!([file_part("scripts/user_admin", &data)]));
    stream::normalize_content_parts(&mut body);
    let part = &body["messages"][1]["content"][0];
    assert_eq!(part["type"], json!("text"));
    let text = part["text"].as_str().unwrap();
    assert!(text.contains("#!/usr/bin/env bash"), "{text}");
    assert!(text.contains("scripts/user_admin"), "{text}");
    assert!(!text.contains("not sent"), "{text}");
}

#[test]
fn a_payload_that_is_not_base64_degrades_to_a_note() {
    let mut body = user_body(json!([file_part("raw.bin", "not-a-data-url")]));
    stream::normalize_content_parts(&mut body);
    let part = &body["messages"][1]["content"][0];
    assert_eq!(part["type"], json!("text"));
    assert!(part["text"].as_str().unwrap().contains("raw.bin"));
}

#[test]
fn normalization_leaves_text_and_media_parts_alone() {
    let mut body = user_body(json!([
        { "type": "text", "text": "听一下" },
        { "type": "image_url", "image_url": { "url": "data:image/png;base64,DDDD" } },
        { "type": "input_audio", "input_audio": { "data": "EEEE", "format": "wav" } },
    ]));
    let before = body.clone();
    stream::normalize_content_parts(&mut body);
    assert_eq!(body, before);
}

#[test]
fn normalization_ignores_plain_string_content() {
    let mut body = json!({
        "messages": [ { "role": "user", "content": "just text" } ]
    });
    let before = body.clone();
    stream::normalize_content_parts(&mut body);
    assert_eq!(body, before);
}

#[test]
fn parts_signature_names_the_message_index() {
    // The provider reports `.messages[N]`, so the log line must use the same
    // numbering; text-only messages are left out on purpose.
    let body = user_body(json!([
        { "type": "text", "text": "看图" },
        file_part("spec.docx", "data:application/msword;base64,AAAA"),
        { "type": "image_url", "image_url": { "url": "data:image/png;base64,FFFF" } },
    ]));
    assert_eq!(
        stream::content_parts_signature(&body),
        "parts=m1=file+image_url"
    );
    let plain = json!({ "messages": [ { "role": "user", "content": "hi" } ] });
    assert_eq!(stream::content_parts_signature(&plain), "parts=text-only");
    assert_eq!(
        stream::content_parts_signature(&json!({})),
        "parts=n/a"
    );
}

#[test]
fn trim_old_reasoning_keeps_the_newest_rounds_and_blanks_the_rest() {
    let round = |content: &str, reasoning: &str| {
        json!({
            "role": "assistant",
            "content": content,
            "reasoning_content": reasoning
        })
    };
    let mut messages = vec![
        round("r1", "aaaa"),
        json!({ "role": "user", "content": "q" }),
        round("r2", "bbbbbb"),
        round("r3", "cc"),
    ];
    // The two newest rounds keep their reasoning; the oldest is blanked.
    assert_eq!(blankable_reasoning(&messages, 2), (1, 4));
    assert_eq!(trim_old_reasoning(&mut messages, 2), (1, 4));
    // The field is still there as an empty string — a missing key is a 400.
    assert_eq!(messages[0]["reasoning_content"], json!(""));
    assert_eq!(messages[2]["reasoning_content"], json!("bbbbbb"));
    assert_eq!(messages[3]["reasoning_content"], json!("cc"));
    // Nothing left to blank: a second pass is a no-op.
    assert_eq!(trim_old_reasoning(&mut messages, 2), (0, 0));
    // With the window at zero the two remaining ones become blankable, and
    // the already-blank one is not counted again.
    assert_eq!(blankable_reasoning(&messages, 0), (2, 8));
}

#[test]
fn trim_old_reasoning_only_touches_assistant_messages() {
    let mut messages = vec![
        json!({ "role": "user", "reasoning_content": "ui-note" }),
        json!({ "role": "assistant", "content": "a", "reasoning_content": "think" }),
        json!({ "role": "assistant", "content": "b" }),
    ];
    assert_eq!(trim_old_reasoning(&mut messages, 0), (1, 5));
    assert_eq!(messages[0]["reasoning_content"], json!("ui-note"));
    assert_eq!(messages[1]["reasoning_content"], json!(""));
    // An assistant message without the field is left alone (no key added).
    assert!(messages[2].get("reasoning_content").is_none());
}
