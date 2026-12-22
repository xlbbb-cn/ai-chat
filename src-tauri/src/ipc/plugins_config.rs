//! IPC behind the plugin manager (the tools panel's Plugin manager button and
//! the plugin toolbar menus open it as a modal in the main window). Everything
//! here forwards to `plugins::manager`, which owns the bus endpoint, the
//! instance pool and the settings files.

use serde_json::Value;
use tauri::State;

use crate::plugins::config::FieldError;
use crate::plugins::manager::{PluginConfigView, PluginManagerState};
use crate::plugins::{self, config};
use crate::AppState;

/// Plugins, their instances, the bus endpoint and settings modes in one trip.
#[tauri::command]
pub(crate) async fn get_plugin_manager_state(
    state: State<'_, AppState>,
) -> Result<PluginManagerState, String> {
    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    Ok(state.plugins.manager_state(&workspace).await)
}

/// The bridge's method table for the manager panel: every bridged verb with
/// its level, category and the one-line summary, so the policy editor can
/// offer the names as grouped checkboxes instead of a free-text box.
///
/// Static — nothing here depends on a plugin or a workspace, so the panel
/// fetches it once per window.
#[tauri::command]
pub(crate) fn list_ipc_capabilities() -> Vec<Value> {
    use crate::plugins::bridge::{all_methods, Category};
    [
        Category::Bridge,
        Category::Chat,
        Category::Turn,
        Category::Workspace,
        Category::Ui,
        Category::Config,
        Category::Other,
    ]
    .into_iter()
    .map(|category| {
        let methods: Vec<Value> = all_methods()
            .filter(|info| info.bridged && info.category() == category)
            .map(|info| {
                serde_json::json!({
                    "name": info.name,
                    "level": info.level,
                    "summary": info.summary,
                })
            })
            .collect();
        serde_json::json!({ "category": category, "methods": methods })
    })
    .collect()
}

/// The settings page of one plugin: a generic form, or the URL of its own page.
#[tauri::command]
pub(crate) fn get_plugin_config(
    state: State<'_, AppState>,
    plugin_id: String,
) -> Result<PluginConfigView, String> {
    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    let registry = plugins::load_plugins(&workspace);
    let plugin = registry
        .plugins
        .iter()
        .find(|plugin| plugin.manifest.id == plugin_id)
        .ok_or_else(|| format!("unknown plugin: {plugin_id}"))?;
    Ok(state.plugins.config_view(plugin))
}

/// One plugin's own settings page (`config_page`): its URL under the
/// `pluginpage` scheme plus the settings payload it starts with.
///
/// The URL carries a per-plugin capability token, so the page can read its own
/// folder and nothing else (`plugins/page.rs`).
#[tauri::command]
pub(crate) fn get_plugin_page(
    state: State<'_, AppState>,
    plugin_id: String,
) -> Result<plugins::page::PluginPageView, String> {
    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    let registry = plugins::load_plugins(&workspace);
    let plugin = registry
        .plugins
        .iter()
        .find(|plugin| plugin.manifest.id == plugin_id)
        .ok_or_else(|| format!("unknown plugin: {plugin_id}"))?;
    plugins::page::page_view(&state.plugins, plugin)
}

/// Validate, persist and hot-push one plugin's settings.
///
/// Errors are per field so the window can mark inputs instead of showing a
/// banner: `Vec<FieldError>` with an empty `key` for a whole-page failure.
#[tauri::command]
pub(crate) async fn save_plugin_config(
    state: State<'_, AppState>,
    plugin_id: String,
    values: Value,
) -> Result<PluginConfigView, Vec<FieldError>> {
    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    let registry = plugins::load_plugins(&workspace);
    let plugin = registry
        .plugins
        .iter()
        .find(|plugin| plugin.manifest.id == plugin_id)
        .cloned()
        .ok_or_else(|| {
            vec![FieldError {
                key: String::new(),
                message: format!("unknown plugin: {plugin_id}"),
            }]
        })?;
    state.plugins.save_config(&plugin, &values).await
}

/// Drop the stored values so the schema defaults apply again.
#[tauri::command]
pub(crate) async fn reset_plugin_config(
    state: State<'_, AppState>,
    plugin_id: String,
) -> Result<PluginConfigView, Vec<FieldError>> {
    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    let registry = plugins::load_plugins(&workspace);
    let plugin = registry
        .plugins
        .iter()
        .find(|plugin| plugin.manifest.id == plugin_id)
        .cloned()
        .ok_or_else(|| {
            vec![FieldError {
                key: String::new(),
                message: format!("unknown plugin: {plugin_id}"),
            }]
        })?;
    let path = config::values_path(&plugin.dir);
    if path.is_file() {
        std::fs::remove_file(&path).map_err(|err| {
            vec![FieldError {
                key: String::new(),
                message: format!("delete {}: {err}", path.display()),
            }]
        })?;
    }
    state.plugins.push_config(&plugin).await;
    Ok(state.plugins.config_view(&plugin))
}

/// Call one of a plugin's own tools from that plugin's settings page.
///
/// The page is a sandboxed frame on an opaque origin with no Tauri IPC, so it
/// asks the window — the trusted side of the `postMessage` bridge
/// (`utils/pluginPage.ts`) — and the window forwards one call here.
/// `plugin_id` comes from the modal's props, never from the page's message, so
/// a frame can only reach the plugin it belongs to; and only tools its manifest
/// declares are callable, so it cannot invent one.
///
/// The reply is the tool payload as JSON when it parses, else the raw text — the
/// same shape the assistant's `plugin` tool hands the model.
#[tauri::command]
pub(crate) async fn call_plugin_page_tool(
    state: State<'_, AppState>,
    plugin_id: String,
    tool: String,
    args: Option<Value>,
) -> Result<Value, String> {
    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    let registry = plugins::load_plugins(&workspace);
    let plugin = registry
        .get(&plugin_id)
        .cloned()
        .ok_or_else(|| format!("unknown plugin: {plugin_id}"))?;
    if !plugin.manifest.tools.iter().any(|declared| declared.name == tool) {
        return Err(format!("plugin `{plugin_id}` declares no tool `{tool}`"));
    }
    let timeout = plugin.manifest.call_timeout();
    let reply = state
        .plugins
        .call(
            &plugin,
            &tool,
            &plugin.manifest.id,
            args.unwrap_or(Value::Null),
            timeout,
        )
        .await?;
    Ok(serde_json::from_str(&reply).unwrap_or(Value::String(reply)))
}
