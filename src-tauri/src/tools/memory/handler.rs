//! `handler` part of the memory tool (see `mod.rs`).
use crate::db;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

use super::super::emit_tool_progress;
use super::super::search::{run_integrated_search, SearchOptions};
use super::super::truncate_tool_output;
use super::*;

/// Handle the `memory` tool call.
///
/// `scope: "all"` re-runs this same tool once per concrete scope and merges
/// the results, so `all` behaves exactly like three separate calls. Mutating
/// actions deliberately require one concrete scope.
#[allow(clippy::too_many_arguments)]
pub(in crate::tools) async fn handle_memory_tool(
    app: &AppHandle,
    args: &Value,
    session_id: Option<&str>,
    workspace_dir: &Path,
    config: &crate::AppConfig,
    protected_skill_root: Option<&Path>,
    mission_id: Option<&str>,
    active_skill_dirs: &[(String, PathBuf)],
    // `tool_call.id` of the call being executed (see `emit_tool_progress`).
    call_id: Option<&str>,
) -> String {
    let action = args["action"].as_str().unwrap_or("");
    let scope = args["scope"].as_str().unwrap_or("session");
    let key = args["key"].as_str().unwrap_or("").to_string();
    let content = args["content"].as_str().unwrap_or("").to_string();
    let query = args["query"].as_str().unwrap_or("").to_string();
    // One reader for every string-list argument, so two of them cannot learn
    // different rules about a non-string member.
    let string_list = |name: &str| -> Vec<String> {
        args[name]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|value| value.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    };
    let tags = string_list("tags");
    let aliases = string_list("aliases");

    // The evolution scope only exists while self-evolution mode is on.
    if scope == EVOLUTION_SCOPE && !config.self_evolution_mode {
        return format!(
            "Error: the '{}' memory scope is only available while self-evolution mode is on.",
            EVOLUTION_SCOPE
        );
    }
    if action == "consolidate" && scope != EVOLUTION_SCOPE {
        return "Error: memory consolidate requires scope 'evolution'.".to_string();
    }

    // ── All scopes (read-only fan-out) ──────────────────────────────
    // `scope: "all"` re-runs this same tool once per concrete scope and
    // merges the results, so `all` behaves exactly like three separate
    // calls. Mutating actions deliberately require one concrete scope.
    if scope == "all" {
        if !matches!(action, "get" | "list" | "search") {
            if matches!(action, "add" | "delete") {
                return format!(
                    "Error: memory scope 'all' is read-only (get, list, search). Call the memory tool again with scope 'session', 'user', 'repo'{} to {}.",
                    if config.self_evolution_mode {
                        ", or 'evolution'"
                    } else {
                        ""
                    },
                    if action == "add" {
                        "add a memory"
                    } else {
                        "delete a memory"
                    }
                );
            }
            return format!(
                "Unknown memory action '{}'. Supported: add, get, list, search, delete, consolidate.",
                action
            );
        }
        if action == "search" && query.is_empty() {
            return "Error: 'query' is required for memory search.".to_string();
        }
        if action == "get" && key.is_empty() {
            return "Error: 'key' is required for memory get.".to_string();
        }

        let _ = emit_tool_progress(
            app,
            mission_id,
            session_id,
            call_id,
            format!("*Memory {} across all scopes*\n", action),
        );

        let mut sections: Vec<String> = Vec::new();
        for sub_scope in concrete_scopes(config.self_evolution_mode) {
            let mut sub_args = args.clone();
            sub_args["scope"] = json!(sub_scope);
            let sub_args_str = sub_args.to_string();
            let result = Box::pin(super::super::execute_tool(
                app,
                "memory",
                &sub_args_str,
                workspace_dir.to_path_buf(),
                config,
                protected_skill_root,
                mission_id,
                session_id,
                call_id,
                active_skill_dirs,
                None,
                None,
            ))
            .await;
            sections.push(format!("### {}\n{}", sub_scope, result.text));
        }

        let merged = format!(
            "Memory {} across all scopes:\n\n{}",
            action,
            sections.join("\n\n")
        );
        return truncate_tool_output(merged);
    }

    // ── Session-scoped (in-memory) ──────────────────────────────────
    if scope == "session" {
        let session_id = session_id.unwrap_or("default");
        let state = app.state::<crate::AppState>();
        let mut memories = crate::util::lock_recover(&state.session_memories);
        let session_mem = memories.entry(session_id.to_string()).or_default();

        match action {
            "add" => {
                if key.is_empty() {
                    return "Error: 'key' is required for memory add.".to_string();
                }
                let entry = serde_json::json!({
                    "key": key,
                    "content": content,
                    "tags": tags,
                    "scope": "session",
                });
                session_mem.insert(key.clone(), entry.clone());
                persist_session_memory(workspace_dir, session_id, session_mem);
                let _ = emit_tool_progress(
                    app,
                    mission_id,
                    session_id,
                    call_id,
                    format!("*Session memory stored: {}*\n", key),
                );
                serde_json::to_string_pretty(&entry).unwrap_or_else(|_| entry.to_string())
            }
            "get" => {
                if key.is_empty() {
                    return "Error: 'key' is required for memory get.".to_string();
                }
                match session_mem.get(&key) {
                    Some(entry) => {
                        let _ = emit_tool_progress(
                            app,
                            mission_id,
                            session_id,
                            call_id,
                            format!("*Session memory retrieved: {}*\n", key),
                        );
                        serde_json::to_string_pretty(entry).unwrap_or_else(|_| entry.to_string())
                    }
                    None => format!("No session memory found for key '{}'.", key),
                }
            }
            "list" => {
                if session_mem.is_empty() {
                    return "(no session memories)".to_string();
                }
                let out = render_session_list(session_mem);
                let _ = emit_tool_progress(
                    app,
                    mission_id,
                    session_id,
                    call_id,
                    format!("*Listing {} session memories*\n", session_mem.len()),
                );
                out
            }
            "search" => {
                if query.is_empty() {
                    return "Error: 'query' is required for memory search.".to_string();
                }

                // ── In-memory search (concept tokens + substring fallback) ──
                let query_lower = query.to_lowercase();
                let query_concepts = hint_keywords(&query);
                let in_memory_matches: Vec<&serde_json::Value> = session_mem
                    .values()
                    .filter(|entry| {
                        let key_str = entry["key"].as_str().unwrap_or("");
                        let content_str = entry["content"].as_str().unwrap_or("");
                        let tags_str = entry["tags"]
                            .as_array()
                            .map(|items| {
                                items
                                    .iter()
                                    .filter_map(|v| v.as_str())
                                    .collect::<Vec<_>>()
                                    .join(" ")
                            })
                            .unwrap_or_default();
                        let substr_match = key_str.to_lowercase().contains(&query_lower)
                            || content_str.to_lowercase().contains(&query_lower)
                            || tags_str.to_lowercase().contains(&query_lower);
                        if substr_match {
                            return true;
                        }
                        if query_concepts.is_empty() {
                            return false;
                        }
                        let fields = [
                            tokenize(key_str),
                            Vec::new(),
                            tokenize(&tags_str),
                            tokenize(content_str),
                        ];
                        keyword_match(&fields, &query_concepts)
                            .map(|hit| hit.is_credible())
                            .unwrap_or(false)
                    })
                    .collect();

                // ── DB history search across past sessions ──
                let db_guard = crate::db::lock_db(&state);
                let history_matches =
                    db::search_history_messages(&db_guard, session_id, &query, 20);
                let summary_matches =
                    db::search_session_summaries(&db_guard, session_id, &query, 5);
                drop(db_guard);

                let _ = emit_tool_progress(
                    app,
                    mission_id,
                    session_id,
                    call_id,
                    format!("*Searching session memories for '{}'*\n", query),
                );

                let has_in_memory = !in_memory_matches.is_empty();
                let has_history = history_matches
                    .as_ref()
                    .map(|h| !h.is_empty())
                    .unwrap_or(false);
                let has_summaries = summary_matches
                    .as_ref()
                    .map(|s| !s.is_empty())
                    .unwrap_or(false);

                if !has_in_memory && !has_history && !has_summaries {
                    format!(
                        "No session memories or past conversations match '{}'.",
                        query
                    )
                } else {
                    let mut result = json!({
                        "scope": "session",
                        "query": query,
                        "in_memory_matches": in_memory_matches,
                        "in_memory_count": in_memory_matches.len(),
                    });
                    if let Ok(hist) = history_matches {
                        result["session_history_matches"] =
                            serde_json::to_value(&hist).unwrap_or_default();
                        result["session_history_count"] = json!(hist.len());
                    }
                    if let Ok(sum) = summary_matches {
                        result["session_summaries"] =
                            serde_json::to_value(&sum).unwrap_or_default();
                        result["session_summaries_count"] = json!(sum.len());
                    }
                    serde_json::to_string_pretty(&result).unwrap_or_else(|_| result.to_string())
                }
            }
            "delete" => {
                if key.is_empty() {
                    return "Error: 'key' is required for memory delete.".to_string();
                }
                match session_mem.remove(&key) {
                    Some(_) => {
                        persist_session_memory(workspace_dir, session_id, session_mem);
                        let _ = emit_tool_progress(
                            app,
                            mission_id,
                            session_id,
                            call_id,
                            format!("*Session memory deleted: {}*\n", key),
                        );
                        format!("Session memory '{}' deleted.", key)
                    }
                    None => format!("No session memory found for key '{}'.", key),
                }
            }
            _ => format!(
                "Unknown memory action '{}'. Supported: add, get, list, search, delete.",
                action
            ),
        }
    // ── Evolution scoped (structured, ranked, archive-aware) ────────
    } else if scope == EVOLUTION_SCOPE {
        handle_evolution_scope(
            app,
            args,
            action,
            &key,
            &content,
            &query,
            &tags,
            &aliases,
            workspace_dir,
            mission_id,
            session_id,
            call_id,
        )
    // ── User / Repo scoped (file-backed) ─────────────────────────────
    } else if scope == "user" || scope == "repo" {
        let memory_root = crate::workspace::memory_root(workspace_dir).join(scope);
        let _ = fs::create_dir_all(&memory_root);

        match action {
            "add" => {
                if key.is_empty() {
                    return "Error: 'key' is required for memory add.".to_string();
                }
                // Sanitize key for use as filename
                let safe_key = safe_memory_key(&key);
                let file_path = memory_root.join(format!("{}.md", safe_key));

                let title = args["title"].as_str().unwrap_or("").trim();
                let title_line = if title.is_empty() {
                    String::new()
                } else {
                    format!("title: {title}\n\n")
                };
                // The trailing `tags:` / `aliases:` lines are read back by
                // `parse_legacy_note`, which strips them from the bottom up and
                // stops at the first line that is neither — so they must be
                // the last lines, in either order.
                let trailing_line = |label: &str, items: &[String]| -> String {
                    (!items.is_empty())
                        .then(|| format!("\n{label}: {}\n", items.join(", ")))
                        .unwrap_or_default()
                };
                let file_content = format!(
                    "# {key}\n\n{title_line}{content}{}{}\n",
                    trailing_line("tags", &tags),
                    trailing_line("aliases", &aliases)
                );

                match fs::write(&file_path, &file_content) {
                    Ok(_) => {
                        let _ = emit_tool_progress(
                            app,
                            mission_id,
                            session_id,
                            call_id,
                            format!("*{} memory stored: {}*\n", scope, key),
                        );
                        let entry = json!({
                            "key": key,
                            "content": content,
                            "tags": tags,
                            "aliases": aliases,
                            "scope": scope,
                            "file": file_path.to_string_lossy(),
                        });
                        serde_json::to_string_pretty(&entry).unwrap_or_else(|_| entry.to_string())
                    }
                    Err(e) => format!("Error writing memory file: {}", e),
                }
            }
            "get" => {
                if key.is_empty() {
                    return "Error: 'key' is required for memory get.".to_string();
                }
                let safe_key = safe_memory_key(&key);
                let file_path = memory_root.join(format!("{}.md", safe_key));

                match fs::read_to_string(&file_path) {
                    Ok(content) => {
                        let _ = emit_tool_progress(
                            app,
                            mission_id,
                            session_id,
                            call_id,
                            format!("*{} memory retrieved: {}*\n", scope, key),
                        );
                        content
                    }
                    Err(_) => format!("No {} memory found for key '{}'.", scope, key),
                }
            }
            "list" => match fs::read_dir(&memory_root) {
                Ok(entries) => {
                    let mut items: Vec<serde_json::Value> = Vec::new();
                    for entry in entries.flatten() {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if name.ends_with(".md") {
                            let display_key = name.trim_end_matches(".md").to_string();
                            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                            items.push(json!({
                                "key": display_key,
                                "file": name,
                                "size_bytes": size,
                            }));
                        }
                    }
                    let _ = emit_tool_progress(
                        app,
                        mission_id,
                        session_id,
                        call_id,
                        format!("*Listing {} {} memories*\n", items.len(), scope),
                    );
                    if items.is_empty() {
                        format!("(no {} memories)", scope)
                    } else {
                        serde_json::to_string_pretty(&json!({
                            "scope": scope,
                            "entries": items,
                            "count": items.len(),
                        }))
                        .unwrap_or_else(|_| "[]".to_string())
                    }
                }
                Err(e) => format!("Error listing memory directory: {}", e),
            },
            "search" => {
                if query.is_empty() {
                    return "Error: 'query' is required for memory search.".to_string();
                }
                let _ = emit_tool_progress(
                    app,
                    mission_id,
                    session_id,
                    call_id,
                    format!("*Searching {} memories for '{}'*\n", scope, query),
                );
                // Notes come most relevant first. The literal file sweep below
                // stays the fallback for a query the tokenizer cannot use.
                if let Some(listing) = render_note_matches(workspace_dir, scope, &query) {
                    return listing;
                }
                match run_integrated_search(
                    &query,
                    &memory_root,
                    workspace_dir,
                    &SearchOptions {
                        include_hidden: false,
                        glob: Some("**/*.md".to_string()),
                        ..SearchOptions::default()
                    },
                ) {
                    Ok(output) => {
                        if output.is_empty() || output == "(no matches)" {
                            format!("No {} memories match '{}'.", scope, query)
                        } else {
                            output
                        }
                    }
                    Err(e) => format!("Error: {}", e),
                }
            }
            "delete" => {
                if key.is_empty() {
                    return "Error: 'key' is required for memory delete.".to_string();
                }
                let safe_key = safe_memory_key(&key);
                let file_path = memory_root.join(format!("{}.md", safe_key));

                match fs::remove_file(&file_path) {
                    Ok(_) => {
                        let _ = emit_tool_progress(
                            app,
                            mission_id,
                            session_id,
                            call_id,
                            format!("*{} memory deleted: {}*\n", scope, key),
                        );
                        format!("{} memory '{}' deleted.", scope, key)
                    }
                    Err(e) => format!("Error deleting memory '{}': {}", key, e),
                }
            }
            _ => format!(
                "Unknown memory action '{}'. Supported: add, get, list, search, delete.",
                action
            ),
        }
    } else {
        format!(
            "Unknown memory scope '{}'. Supported scopes: session, user, repo, all{}.",
            scope,
            if config.self_evolution_mode {
                ", evolution"
            } else {
                ""
            }
        )
    }
}

/// Confidence at or below which a fact is flagged as low trust, so the model
/// re-verifies it before relying on it again.
pub(in crate::tools::memory) const LOW_TRUST_CONFIDENCE: u32 = 2;

/// Warning line for a fact recorded at low confidence. `None` while the fact is
/// still trusted.
pub(in crate::tools::memory) fn low_trust_hint(entry: &EvolutionEntry) -> Option<String> {
    if entry.meta.confidence > LOW_TRUST_CONFIDENCE {
        return None;
    }
    let mut hint = format!("Low trust: confidence {}/5", entry.meta.confidence.max(1));
    if entry.meta.contradictions > 0 {
        hint.push_str(&format!(", contradicted {}×", entry.meta.contradictions));
    }
    if let Some(reason) = entry
        .meta
        .last_conflict
        .as_deref()
        .filter(|r| !r.is_empty())
    {
        hint.push_str(&format!(" — last conflict: {reason}"));
    }
    hint.push_str(
        ". Verify it against the real environment before relying on it; if it is still wrong, \
         `add` the same key with `conflict: true` and an optional `note` — the contradicted record \
         is deleted, and the corrected `content` is stored as a fresh entry.",
    );
    Some(hint)
}

/// Report a refuted fact that was removed from memory.
///
/// The response is the only record left: the file that carried the fact is gone,
/// so it names what was deleted and why.
pub(in crate::tools::memory) fn render_conflict_removal(outcome: &UpsertOutcome) -> String {
    let mut payload = json!({
        "key": outcome.entry.meta.key,
        "deleted": true,
        "removed_keys": outcome.removed_keys,
        "removed_files": outcome.removed_keys.len(),
        "confidence_before": outcome.confidence_before,
        "scope": EVOLUTION_SCOPE,
    });
    if let Some(note) = outcome.conflict_note.as_deref() {
        payload["reason"] = json!(note);
    }
    if let Some(replacement) = &outcome.replacement {
        payload["replacement"] = json!({
            "key": replacement.meta.key,
            "title": replacement.display_title(),
            "confidence": replacement.meta.confidence,
            "evidence": replacement.meta.evidence,
        });
    }
    let mut text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string());
    text.push_str(
        "\n\nThe contradicted record was deleted (every copy of it) instead of being kept at low \
         trust, so nothing stale can answer a later search. A corrected fact is not lost: store it \
         with a plain add.",
    );
    text
}

#[allow(clippy::too_many_arguments)]
pub(in crate::tools::memory) fn handle_evolution_scope(
    app: &AppHandle,
    args: &Value,
    action: &str,
    key: &str,
    content: &str,
    query: &str,
    tags: &[String],
    aliases: &[String],
    workspace_dir: &Path,
    mission_id: Option<&str>,
    session_id: Option<&str>,
    call_id: Option<&str>,
) -> String {
    let dir = evolution_dir(workspace_dir);
    let _ = fs::create_dir_all(&dir);

    // One-time upgrade of legacy entries. Idempotent, and never part of the
    // prompt-building path (which must not write).
    let _ = persist_evolution_migration(workspace_dir);

    match action {
        "add" => {
            if key.is_empty() {
                return "Error: 'key' is required for memory add.".to_string();
            }
            let title = args["title"].as_str().unwrap_or("");
            let kind = args["kind"].as_str().unwrap_or("");
            let importance = args["importance"]
                .as_u64()
                .map(|value| value.clamp(1, 5) as u32);
            let pinned = args["pinned"].as_bool().unwrap_or(false);
            let merge = args["merge"].as_bool().unwrap_or(true);
            let trust = TrustUpdate {
                confidence: args["confidence"]
                    .as_u64()
                    .map(|value| value.clamp(1, 5) as u32),
                conflict: args["conflict"].as_bool().unwrap_or(false),
                note: args["note"].as_str().unwrap_or("").to_string(),
                confirm: true,
            };

            match upsert_evolution_entry_trusted_with_aliases(
                workspace_dir,
                key,
                content,
                title,
                kind,
                importance,
                pinned,
                tags,
                aliases,
                merge,
                trust,
            ) {
                Ok(outcome) => {
                    let _ = emit_tool_progress(
                        app,
                        mission_id,
                        session_id,
                        call_id,
                        format!(
                            "*Evolution memory {}: {}*\n",
                            if outcome.deleted {
                                "removed (contradicted)"
                            } else if outcome.created {
                                "stored"
                            } else {
                                "updated"
                            },
                            outcome.entry.meta.key
                        ),
                    );
                    if outcome.deleted {
                        return render_conflict_removal(&outcome);
                    }
                    let mut payload = json!({
                        "key": outcome.entry.meta.key,
                        "title": outcome.entry.display_title(),
                        "kind": outcome.entry.meta.kind,
                        "tags": outcome.entry.meta.tags,
                        "aliases": outcome.entry.meta.aliases,
                        "importance": outcome.entry.meta.importance,
                        "confidence": outcome.entry.meta.confidence,
                        "confidence_before": outcome.confidence_before,
                        "contradictions": outcome.entry.meta.contradictions,
                        "evidence": outcome.entry.meta.evidence,
                        "scope": EVOLUTION_SCOPE,
                        "created": outcome.created,
                    });
                    if let Some(merged_into) = outcome.merged_into {
                        payload["merged_into"] = json!(merged_into);
                    }
                    if let Some(reason) = outcome
                        .entry
                        .meta
                        .last_conflict
                        .as_deref()
                        .filter(|reason| !reason.is_empty())
                    {
                        payload["last_conflict"] = json!(reason);
                    }
                    let mut text = serde_json::to_string_pretty(&payload)
                        .unwrap_or_else(|_| payload.to_string());
                    if let Some(hint) = low_trust_hint(&outcome.entry) {
                        text.push_str(&format!("\n\n{hint}"));
                    }
                    text
                }
                Err(error) => format!("Error: {error}"),
            }
        }
        "get" => {
            if key.is_empty() {
                return "Error: 'key' is required for memory get.".to_string();
            }
            let ranked = ranked_evolution_entries(workspace_dir);
            if let Some(index) = resolve_entry_index(
                &ranked
                    .iter()
                    .map(|scored| scored.entry.clone())
                    .collect::<Vec<_>>(),
                key,
            ) {
                let entry = &ranked[index].entry;
                bump_uses(workspace_dir, &[entry.meta.key.clone()]);
                let _ = emit_tool_progress(
                    app,
                    mission_id,
                    session_id,
                    call_id,
                    format!("*Evolution memory retrieved: {}*\n", entry.meta.key),
                );
                let mut text = evolution_entry_to_md(entry);
                if let Some(hint) = low_trust_hint(entry) {
                    text.push_str(&format!("\n{hint}\n"));
                }
                return text;
            }
            if let Some((skill, path)) = find_archived_entry(workspace_dir, key) {
                return format!(
                    "Memory '{key}' was archived into skill '{skill}'. Load the skill with \
                     `use_skill`, or read its `skill.md` with `file_actions` where `use_skill` is \
                     not offered; the archived file is {}.",
                    path.display()
                );
            }
            format!("No evolution memory found for key '{}'.", key)
        }
        "list" => {
            let ranked = ranked_evolution_entries(workspace_dir);
            let _ = emit_tool_progress(
                app,
                mission_id,
                session_id,
                call_id,
                format!("*Listing {} evolution memories*\n", ranked.len()),
            );
            if ranked.is_empty() {
                return "(no evolution memories)".to_string();
            }
            let entries: Vec<Value> = ranked
                .iter()
                .enumerate()
                .map(|(index, scored)| {
                    json!({
                        "rank": index + 1,
                        "key": scored.entry.meta.key,
                        "title": scored.entry.display_title(),
                        "kind": scored.entry.meta.kind,
                        "tags": scored.entry.meta.tags,
                        "importance": scored.entry.meta.importance,
                        "confidence": scored.entry.meta.confidence,
                        "contradictions": scored.entry.meta.contradictions,
                        "last_conflict": scored.entry.meta.last_conflict,
                        "evidence": scored.entry.meta.evidence,
                        "uses": scored.entry.meta.uses,
                        "pinned": scored.entry.meta.pinned,
                        "source": scored.entry.meta.source,
                        "score": (scored.score * 100.0).round() / 100.0,
                    })
                })
                .collect();
            serde_json::to_string_pretty(&json!({
                "scope": EVOLUTION_SCOPE,
                "count": entries.len(),
                "entries": entries,
                "archived_skills": collect_archived_skills(workspace_dir).len(),
            }))
            .unwrap_or_else(|_| "[]".to_string())
        }
        "search" => {
            if query.is_empty() {
                return "Error: 'query' is required for memory search.".to_string();
            }
            let _ = emit_tool_progress(
                app,
                mission_id,
                session_id,
                call_id,
                format!("*Searching evolution memories for '{}'*\n", query),
            );
            let matches = rank_keyword_matches(ranked_evolution_entries(workspace_dir), query);
            if matches.is_empty() {
                // Nothing matched a keyword (a one-character query, or a phrase
                // that does not tokenize): fall back to a literal sweep so an
                // archived file that `load_evolution_entries` skips is still
                // findable.
                return match run_integrated_search(
                    query,
                    &dir,
                    workspace_dir,
                    &SearchOptions {
                        include_hidden: false,
                        glob: Some("**/*.md".to_string()),
                        ..SearchOptions::default()
                    },
                ) {
                    Ok(output) if output.is_empty() || output == "(no matches)" => {
                        format!("No evolution memories match '{}'.", query)
                    }
                    Ok(output) => output,
                    Err(error) => format!("Error: {error}"),
                };
            }

            // Only explicit `get` increments `uses`: counting `search` result
            // listings turned broad queries into self-reinforcing popularity
            // and refreshed `last_used_at` on noise entries (preventing decay
            // and shielding `auto-*` entries from `forgettable()`).
            let credible: Vec<String> = matches
                .iter()
                .filter(|(hit, _)| hit.is_credible())
                .map(|(_, scored)| scored.entry.meta.key.clone())
                .collect();

            // Count what the render lists: the folded weak line is a pointer,
            // not one of the answers.
            let mut text = format!(
                "{} credible evolution {} for '{}', most relevant first (experience, then recency):\n{}",
                credible.len(),
                if credible.len() == 1 { "match" } else { "matches" },
                query,
                render_search_matches(&matches)
            );
            let low_trust: Vec<String> = matches
                .iter()
                .filter_map(|(_, scored)| {
                    low_trust_hint(&scored.entry)
                        .map(|hint| format!("- {}: {hint}", scored.entry.meta.key))
                })
                .collect();
            if !low_trust.is_empty() {
                text.push_str("\n\nLow-trust matches — re-verify before use:\n");
                text.push_str(&low_trust.join("\n"));
            }
            text
        }
        "delete" => {
            if key.is_empty() {
                return "Error: 'key' is required for memory delete.".to_string();
            }
            if key == MAINTENANCE_PROGRESS_KEY {
                return "The evolution-maintenance progress entry is the resume note and cannot be deleted manually. Run the maintenance again to complete it.".to_string();
            }
            match remove_evolution_records(workspace_dir, key) {
                Ok(report) => {
                    let _ = emit_tool_progress(
                        app,
                        mission_id,
                        session_id,
                        call_id,
                        format!("*Evolution memory deleted: {}*\n", key),
                    );
                    if report.keys.len() > 1 {
                        format!(
                            "Evolution memory '{key}' deleted — {} files stated the same fact: {}.",
                            report.files,
                            report.keys.join(", ")
                        )
                    } else {
                        format!("Evolution memory '{key}' deleted.")
                    }
                }
                Err(error) => error,
            }
        }
        "consolidate" => {
            if mission_id.is_some() {
                return "Error: memory consolidation is not available inside a sub-agent mission — run it in the main chat.".to_string();
            }
            let report = consolidate_report(args, workspace_dir, session_id);
            let _ = emit_tool_progress(
                app,
                mission_id,
                session_id,
                call_id,
                "*Consolidating evolution memory*\n".to_string(),
            );
            report
        }
        _ => format!(
            "Unknown memory action '{}'. Supported: add, get, list, search, delete, consolidate.",
            action
        ),
    }
}

/// Coverage encoded in a compression archive key (`session-archive-<n>`).
fn archive_coverage(key: &str) -> Option<usize> {
    key.strip_prefix("session-archive-")
        .and_then(|rest| rest.parse::<usize>().ok())
}

/// Cap of the one-line preview `memory list` prints per session entry.
const SESSION_LIST_PREVIEW_CHARS: usize = 140;

/// One-line head of a session entry for `memory list`: whitespace collapsed,
/// cut at `SESSION_LIST_PREVIEW_CHARS`.
fn session_list_preview(content: &str) -> String {
    let flat = content.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= SESSION_LIST_PREVIEW_CHARS {
        return flat;
    }
    let head: String = flat.chars().take(SESSION_LIST_PREVIEW_CHARS).collect();
    format!("{head}…")
}

/// Render `memory list` for the session scope: one line per entry — the key,
/// what a compression archive covers, its tags and the first line of its
/// content. The bare key list it replaces told the model nothing about what
/// `session-archive-57` held, so listing was not a discovery path after a
/// compression; here an archive reads as `covers 57 message(s): 1. Primary
/// Request and Intent: …` and the model can pick the key to `get`.
///
/// Archives come first, ordered by the coverage they carry; the model's own
/// notes follow, by key — deterministic, so repeated listings read the same.
pub(super) fn render_session_list(entries: &HashMap<String, Value>) -> String {
    if entries.is_empty() {
        return "(no session memories)".to_string();
    }
    let mut sorted: Vec<(&str, &Value)> =
        entries.iter().map(|(key, value)| (key.as_str(), value)).collect();
    sorted.sort_by(|(left, _), (right, _)| {
        let left_covered = archive_coverage(left);
        let right_covered = archive_coverage(right);
        (left_covered.is_none(), left_covered.unwrap_or(0), *left).cmp(&(
            right_covered.is_none(),
            right_covered.unwrap_or(0),
            *right,
        ))
    });
    let mut out = format!(
        "scope: session — {} entries (one line each; `memory get` with a key reads one in full)\n",
        sorted.len()
    );
    for (key, entry) in sorted {
        out.push_str("- ");
        out.push_str(key);
        if let Some(covered) = archive_coverage(key) {
            out.push_str(&format!(" — covers {covered} message(s)"));
        }
        let tags = entry["tags"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|value| value.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        if !tags.is_empty() {
            out.push_str(&format!(" [{tags}]"));
        }
        out.push_str(": ");
        out.push_str(&session_list_preview(
            entry["content"].as_str().unwrap_or(""),
        ));
        out.push('\n');
    }
    truncate_tool_output(out.trim_end().to_string())
}

// ─── Panel commands ──────────────────────────────────────────────────────────
