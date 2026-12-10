//! Commands for the plugin system — thin forwarders.
//!
//! Keep the argument names identical to `src/api.ts`: they are the wire names.
//! Everything here is the *panel* side (discovery, lifecycle, diagnostics); the
//! model's own route is the `plugin` tool (`plugins::tool`), not IPC.

use crate::plugins;
use crate::AppState;
use std::path::Path;
use tauri::State;

#[tauri::command]
pub(crate) fn list_plugins(state: State<'_, AppState>) -> Vec<plugins::PluginView> {
    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    plugins::load_plugins(&workspace)
        .plugins
        .iter()
        .map(plugins::plugin_view)
        .collect()
}

#[tauri::command]
pub(crate) async fn get_plugin_diagnostics(
    state: State<'_, AppState>,
) -> Result<plugins::PluginDiagnostics, String> {
    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    let registry = plugins::load_plugins(&workspace);
    Ok(plugins::PluginDiagnostics {
        plugins: registry.plugins.iter().map(plugins::plugin_view).collect(),
        instances: state.plugins.status().await,
        issues: registry.issues,
        dir: plugins::plugins_dir(&workspace).to_string_lossy().to_string(),
    })
}

#[tauri::command]
pub(crate) async fn start_plugin(state: State<'_, AppState>, id: String) -> Result<usize, String> {
    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    let registry = plugins::load_plugins(&workspace);
    let plugin = registry
        .get(&id)
        .cloned()
        .ok_or_else(|| format!("plugin '{id}' is not installed"))?;
    let count = state.plugins.start(&plugin).await?;
    state.plugins.bump_revision();
    Ok(count)
}

#[tauri::command]
pub(crate) async fn stop_plugin(state: State<'_, AppState>, id: String) -> Result<usize, String> {
    let stopped = state.plugins.stop(&id).await;
    state.plugins.bump_revision();
    Ok(stopped)
}

/// Re-read every `plugin.json` and retire the instances of plugins that are
/// gone or disabled. Returns the (possibly broken) manifest count + issues.
#[tauri::command]
pub(crate) async fn reload_plugins(
    state: State<'_, AppState>,
) -> Result<plugins::PluginDiagnostics, String> {
    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    let registry = plugins::load_plugins(&workspace);
    for view in state.plugins.status().await {
        let keep = registry
            .get(&view.plugin_id)
            .map(|plugin| plugin.manifest.enabled)
            .unwrap_or(false);
        if !keep {
            state.plugins.stop(&view.plugin_id).await;
        }
    }
    state.plugins.bump_revision();
    Ok(plugins::PluginDiagnostics {
        plugins: registry.plugins.iter().map(plugins::plugin_view).collect(),
        instances: state.plugins.status().await,
        issues: registry.issues,
        dir: plugins::plugins_dir(&workspace).to_string_lossy().to_string(),
    })
}

#[tauri::command]
pub(crate) fn save_plugin_manifest(
    state: State<'_, AppState>,
    manifest: plugins::PluginManifest,
) -> Result<plugins::PluginView, String> {
    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    let plugin = plugins::save_plugin(&workspace, &manifest)?;
    state.plugins.bump_revision();
    Ok(plugins::plugin_view(&plugin))
}

/// Save one plugin's bridge policy from the panel.
///
/// Separate from `save_plugin_manifest` on purpose: the panel edits a section,
/// and a whole-manifest save from a form that only knows the permissions would
/// drop everything the form does not render. The policy is then handed straight
/// to the bridge, so a running instance sees the new `allow` / `events` /
/// `turns` on its next call — no restart, because the gate reads the policy per
/// call. A plugin that is not running gets the policy uploaded when it starts
/// (`ensure_started` reads the manifest anyway).
#[tauri::command]
pub(crate) fn save_plugin_ipc(
    state: State<'_, AppState>,
    plugin_id: String,
    ipc: plugins::bridge::IpcPolicy,
) -> Result<plugins::PluginView, String> {
    ipc.validate()?;
    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    let plugin = plugins::save_plugin_ipc(&workspace, &plugin_id, &ipc)?;
    state.plugins.bridge().attach(&plugin.manifest);
    state.plugins.bump_revision();
    Ok(plugins::plugin_view(&plugin))
}

#[tauri::command]
pub(crate) fn delete_plugin(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    let removed = plugins::delete_plugin(&workspace, &id)?;
    if removed {
        state.plugins.bump_revision();
    }
    Ok(removed)
}

#[tauri::command]
pub(crate) fn get_plugin_logs(
    state: State<'_, AppState>,
    plugin_id: String,
    limit: Option<usize>,
) -> Vec<plugins::PluginLogEntry> {
    state.plugins.logs(&plugin_id, limit.unwrap_or(0))
}

#[tauri::command]
pub(crate) fn clear_plugin_logs(state: State<'_, AppState>, plugin_id: String) {
    state.plugins.sink().clear_logs(&plugin_id);
}

#[tauri::command]
pub(crate) fn get_plugin_bus_records(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Vec<plugins::BusRecord> {
    state.plugins.bus_records(limit.unwrap_or(0))
}

/// Queued instance→host events (`drain: true` empties the queue).
#[tauri::command]
pub(crate) fn get_plugin_events(
    state: State<'_, AppState>,
    plugin_id: String,
    drain: Option<bool>,
) -> Vec<plugins::PluginEvent> {
    state
        .plugins
        .sink()
        .events(&plugin_id, drain.unwrap_or(false))
}

/// Pack one installed plugin into the `.zip` path the caller picked.
///
/// Secrets the plugin's settings schema declares are stripped before packing
/// (`plugins::package`), so an archive can be shared without carrying a token.
#[tauri::command]
pub(crate) async fn export_plugin_package(
    state: State<'_, AppState>,
    id: String,
    path: String,
) -> Result<plugins::package::PluginExportReport, String> {
    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    // Packing walks and deflates a whole folder: on the main thread that froze
    // the window, so it runs on the blocking pool and the panel can show its
    // wait modal meanwhile.
    tauri::async_runtime::spawn_blocking(move || {
        plugins::package::export_plugin(&workspace, &id, Path::new(&path))
    })
    .await
    .map_err(|err| format!("export task failed: {err}"))?
}

/// Install a package the caller picked.
///
/// The plugin the archive replaces is retired *before* its folder is touched:
/// an instance keeps the old directory open, and Windows refuses the rename
/// while it does. Stopping it afterwards covers a package whose id only the
/// import could resolve.
///
/// Once the files are in place the runtime is prepared the way a spawn would
/// hit it: the interpreter the manifest names, then the dependencies the folder
/// declares (`requirements.txt`, `package.json`), installed into the mounted
/// environment. A plugin that was running before the import is started again
/// only when that check is clean; otherwise its instances stay stopped and
/// `report.runtime.problems` names the fix — the same rule the experience
/// package's `install` follows.
#[tauri::command]
pub(crate) async fn import_plugin_package(
    state: State<'_, AppState>,
    path: String,
) -> Result<plugins::package::PluginImportReport, String> {
    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    let source = Path::new(&path);
    let replaced = plugins::package::package_id(source);
    let was_running = match replaced.as_deref() {
        Some(id) => state.plugins.stop(id).await > 0,
        None => false,
    };
    let mut report = match import_off_main(&workspace, source).await {
        Ok(report) => report,
        Err(err) => {
            // An import that failed must not also leave offline the plugin it
            // could not replace.
            if was_running {
                let registry = plugins::load_plugins(&workspace);
                if let Some(plugin) = replaced.as_deref().and_then(|id| registry.get(id)) {
                    let _ = state.plugins.start(plugin).await;
                    state.plugins.bump_revision();
                }
            }
            return Err(err);
        }
    };
    state.plugins.stop(&report.plugin.id).await;

    // Check and install the runtime against the same environment a spawn sees.
    // No app-data directory (tests, a host without an app handle) keeps the
    // old behaviour: files on disk, nothing checked.
    if let Some(data_dir) = state.plugins.sink().data_dir() {
        let registry = plugins::load_plugins(&workspace);
        if let Some(plugin) = registry.get(&report.plugin.id) {
            report.runtime = Some(plugins::runtime::prepare(plugin, &data_dir, true).await);
        }
    }
    let ready = report.runtime.as_ref().is_none_or(|rt| rt.is_ready());

    // Restore the state the import found: a plugin that was running before is
    // started again once its runtime is clean; one that was stopped stays so.
    if was_running && ready {
        let registry = plugins::load_plugins(&workspace);
        if let Some(plugin) = registry.get(&report.plugin.id) {
            let _ = state.plugins.start(plugin).await;
        }
    }
    state.plugins.bump_revision();
    Ok(report)
}

/// `import_plugin` on the blocking pool, its `Err` already a `String`.
///
/// Staging a folder and moving the old copy aside is disk work; kept off the
/// async worker so the runtime install that follows is not starved of a thread.
async fn import_off_main(
    workspace: &std::path::Path,
    source: &Path,
) -> Result<plugins::package::PluginImportReport, String> {
    let workspace = workspace.to_path_buf();
    let source = source.to_path_buf();
    tauri::async_runtime::spawn_blocking(move || {
        plugins::package::import_plugin(&workspace, &source)
    })
    .await
    .map_err(|err| format!("import task failed: {err}"))?
}
