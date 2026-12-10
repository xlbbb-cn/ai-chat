//! Explicit sub-agent creation from the main agent (self-evolution mode).
//!
//! While self-evolution mode is on (the sub-agent system may be on or off:
//! building the roster must not require running it), the main agent may
//! create, update, list or delete sub-agents itself — the same
//! roster the Agents panel edits, going through the exact same cores
//! (`agents::save_sub_agent_core` / `agents::delete_sub_agent_core`), so a
//! self-created agent is indistinguishable from a panel-created one. All three
//! backends are creatable from here: `llm` (this app's tool loop), `cli` (a
//! headless coding CLI on this machine) and `cloud` (a remote HTTP endpoint).
//!
//! Prompt injection follows the manuals design (`manuals.rs`): the tool
//! description stays short and points at the `create-subagent` manual, which
//! the model reads before its first `save` of the session. The tool is
//! advertised only to the main chat — the sub-agent helper builds its tool
//! list from `get_all_tools` without this module, and the dispatcher refuses
//! the name anywhere else, so a sub-agent can never re-create the roster.

use std::path::Path;

use serde_json::{json, Value};
use tauri::AppHandle;

use super::emit_tool_progress;
use crate::agents;
use crate::AppState;

/// Whether `agent_admin` may be offered to the main agent right now.
///
/// Self-evolution mode alone decides — the sub-agent system switch does not.
/// Building the roster must not require running it: with the switch off the
/// agents a `save` creates only join the roster and cannot be delegated to
/// (`call_subagent` keeps the switch condition), which is exactly what the
/// switch means.
pub(crate) fn is_available(config: &crate::AppConfig) -> bool {
    config.self_evolution_mode
}

/// The `agent_admin` tool definition. The full text lives in `prompt.rs`.
pub(crate) fn definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "agent_admin",
            "description": crate::prompt::agent_admin_description(),
            "parameters": {
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["list", "save", "delete"],
                        "description": "'list' (default) returns the roster; 'save' creates or updates one agent from `agent`; 'delete' removes the agent with `id`."
                    },
                    "agent": {
                        "type": "object",
                        "description": "Required for 'save'. Full shape, field tables and copyable examples per `agent_type` are in `.data/manuals/create-subagent.md`: name, description, agent_type (\"llm\"|\"cli\"|\"cloud\"), plus the type's fields (llm: system_prompt/allowed_tools/model/enable_mcp; cli: cli.command/cli.args/cli.prompt_via; cloud: cloud.endpoint/cloud.body_template/cloud.result_path/cloud.poll_*). Omit `id` to create; a `save` carrying an existing `id` REPLACES that agent, so send the complete object."
                    },
                    "id": {
                        "type": "string",
                        "description": "Required for 'delete'. The agent id from 'list'."
                    }
                }
            }
        }
    })
}

/// One roster line: id, type, name, description, and the field that decides
/// whether the agent can actually run — the model has no other way to check
/// what its last `save` wrote.
fn describe_agent(agent: &agents::SubAgent) -> String {
    let kind = agents::normalize_agent_type(&agent.agent_type);
    let detail = match kind.as_str() {
        agents::AGENT_TYPE_CLI => format!("command: {}", or_missing(&agent.cli.command)),
        agents::AGENT_TYPE_CLOUD => format!("endpoint: {}", or_missing(&agent.cloud.endpoint)),
        _ => format!("prompt: {} chars", agent.system_prompt.chars().count()),
    };
    let approval = match kind.as_str() {
        agents::AGENT_TYPE_CLI | agents::AGENT_TYPE_CLOUD => {
            if agent.require_approval {
                ", approval: on"
            } else {
                ", approval: off"
            }
        }
        _ => "",
    };
    format!(
        "- {} [{}] {} — {} ({detail}{approval}){}",
        if agent.id.is_empty() {
            "(no id)"
        } else {
            agent.id.as_str()
        },
        kind,
        agent.name,
        agent.description,
        if agent.enabled { "" } else { " (disabled)" }
    )
}

fn or_missing(value: &str) -> &str {
    if value.trim().is_empty() {
        "MISSING"
    } else {
        value
    }
}

/// The field a `save` must carry for this agent type, or `None` when it does.
///
/// `save` is a whole-object replace, never a patch: an update that omits the
/// type's own field would either wipe a definition file (`llm` loses its
/// markdown prompt) or be rejected deep in the core with a message that does
/// not say why the field went missing. Checking first keeps the roster
/// untouched and points at the manual's "updating an existing agent" rule.
fn missing_required_field(agent: &agents::SubAgent) -> Option<&'static str> {
    match agents::normalize_agent_type(&agent.agent_type).as_str() {
        agents::AGENT_TYPE_CLI => agent
            .cli
            .command
            .trim()
            .is_empty()
            .then_some("cli.command"),
        agents::AGENT_TYPE_CLOUD => agent
            .cloud
            .endpoint
            .trim()
            .is_empty()
            .then_some("cloud.endpoint"),
        _ => agent
            .system_prompt
            .trim()
            .is_empty()
            .then_some("system_prompt"),
    }
}

/// Refuse an update that would silently blank an existing agent's core field.
fn check_whole_object_update(path: &Path, agent: &agents::SubAgent) -> Result<(), String> {
    let id = agent.id.trim();
    if id.is_empty() {
        return Ok(());
    }
    let Some(existing) = agents::load_sub_agent_list(path)
        .into_iter()
        .find(|candidate| candidate.id.trim() == id)
    else {
        return Ok(());
    };
    match missing_required_field(agent) {
        None => Ok(()),
        Some(field) => Err(format!(
            "`save` REPLACES the whole agent object, and this update of '{}' left out `{}` — \
             it was not written. Read .data/manuals/create-subagent.md (\"Updating an existing \
             agent\") and resend the complete object.",
            existing.id, field
        )),
    }
}

/// The tool-message text for a successful save.
fn saved_receipt(saved: &agents::SubAgent) -> String {
    format!(
        "Saved agent '{}' [{}] (id `{}`, {}). Delegate with `call_subagent` \
         {{\"agent_id\":\"{}\",\"task_description\":\"…\"}} — the roster is resolved once per \
         turn, so it is selectable from your NEXT message, not this one.",
        saved.name,
        saved.agent_type,
        saved.id,
        if saved.enabled {
            "enabled"
        } else {
            "disabled — enable it with another `save` before delegating"
        },
        saved.id
    )
}

/// Execute one `agent_admin` call and return the tool-message text.
pub(crate) async fn handle(app: &AppHandle, state: &AppState, call_id: Option<&str>, parsed: &Value) -> String {
    let action = parsed
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("list")
        .trim()
        .to_ascii_lowercase();

    let result = match action.as_str() {
        "list" | "" => {
            let roster = agents::load_sub_agent_list(&state.agents_config_path);
            let lines: Vec<String> = roster.iter().map(describe_agent).collect();
            Ok(if lines.is_empty() {
                "The roster is empty. Create the first agent with `save` \
                 (read .data/manuals/create-subagent.md first)."
                    .to_string()
            } else {
                format!("Sub-agent roster:\n{}", lines.join("\n"))
            })
        }
        "save" => {
            let Some(agent_value) = parsed.get("agent") else {
                return "Error: action 'save' requires an `agent` object — read \
                        .data/manuals/create-subagent.md for the field tables and examples."
                    .to_string();
            };
            match serde_json::from_value::<agents::SubAgent>(agent_value.clone()) {
                Ok(agent) => match check_whole_object_update(&state.agents_config_path, &agent) {
                    Err(err) => Err(err),
                    Ok(()) => match agents::save_sub_agent_core(&state.agents_config_path, agent) {
                        Ok(saved) => Ok(saved_receipt(&saved)),
                        Err(err) => Err(err),
                    },
                },
                Err(err) => Err(format!(
                    "The `agent` object does not match the schema: {err}. Read \
                     .data/manuals/create-subagent.md for the exact field shapes."
                )),
            }
        }
        "delete" => {
            let Some(id) = parsed.get("id").and_then(Value::as_str) else {
                return "Error: action 'delete' requires the agent `id`.".to_string();
            };
            match agents::delete_sub_agent_core(&state.agents_config_path, id.trim()) {
                Ok(()) => Ok(format!("Deleted agent '{}'.", id.trim())),
                Err(err) => Err(err),
            }
        }
        other => Err(format!(
            "Unknown agent_admin action '{other}' — use 'list', 'save' or 'delete'."
        )),
    };

    if let Ok(logger) = state.logger.lock() {
        logger.log(
            "INFO",
            &format!("agent_admin action={action} ok={}", result.is_ok()),
        );
    }
    emit_tool_progress(
        app,
        None,
        None::<&str>,
        call_id,
        format!("agent_admin {action}"),
    );
    match result {
        Ok(text) => text,
        Err(err) => format!("Error: {err}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent_of(kind: &str) -> agents::SubAgent {
        serde_json::from_value(json!({
            "name": "Probe",
            "description": "d",
            "agent_type": kind,
        }))
        .expect("agent parses without an id")
    }

    /// The gate is self-evolution mode alone. With the sub-agent system
    /// switched off the roster can still be built: `agent_admin` creates the
    /// first agent, `call_subagent` is what waits for the switch.
    #[test]
    fn the_sub_agent_switch_does_not_gate_the_tool() {
        let mut config = crate::AppConfig::default();
        config.self_evolution_mode = false;
        assert!(!is_available(&config), "self-evolution off: not offered");

        config.self_evolution_mode = true;
        assert!(is_available(&config), "self-evolution on: offered");
    }

    /// The manual's creation recipe omits `id`; that must reach the core.
    #[test]
    fn a_create_needs_no_id_field() {
        let agent = agent_of("cloud");
        assert_eq!(agent.id, "");
        assert_eq!(agent.agent_type, agents::AGENT_TYPE_CLOUD);
    }

    #[test]
    fn every_type_names_its_own_required_field() {
        assert_eq!(missing_required_field(&agent_of("llm")), Some("system_prompt"));
        assert_eq!(missing_required_field(&agent_of("cli")), Some("cli.command"));
        assert_eq!(
            missing_required_field(&agent_of("cloud")),
            Some("cloud.endpoint")
        );

        let mut cli = agent_of("cli");
        cli.cli.command = "opencode".to_string();
        assert_eq!(missing_required_field(&cli), None);

        let mut cloud = agent_of("cloud");
        cloud.cloud.endpoint = "https://example.com/x".to_string();
        assert_eq!(missing_required_field(&cloud), None);
    }

    /// `list` has to show what decides whether the agent can run, or the model
    /// cannot verify its own `save`.
    #[test]
    fn list_lines_show_the_runnable_field() {
        let mut cli = agent_of("cli");
        cli.id = "opencode".to_string();
        cli.name = "OpenCode".to_string();
        cli.cli.command = "opencode".to_string();
        assert!(describe_agent(&cli).contains("command: opencode"));
        assert!(describe_agent(&cli).contains("approval: on"));

        let mut cloud = agent_of("cloud");
        cloud.name = "Image API".to_string();
        assert!(describe_agent(&cloud).contains("endpoint: MISSING"));
        assert!(describe_agent(&cloud).contains("(no id)"));

        let mut llm = agent_of("llm");
        llm.system_prompt = "12345".to_string();
        llm.enabled = true;
        assert!(describe_agent(&llm).contains("prompt: 5 chars"));
    }
}
