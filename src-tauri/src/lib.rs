use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::Instant;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

// Data model and runtime state, split out of this file; re-exported under their
// original names so every `crate::X` path in the crate is unchanged.
mod config;
mod state;
mod window;
pub use config::{
    AppConfig, BackupConfig, ModelSettings, ProviderProfile, RequestHeader, SecurityConfig,
    VoiceConfig, WebDavTarget, DEFAULT_MAX_PARALLEL_TOOLS, MAX_PARALLEL_TOOLS, RETIRED_TOOL_IDS,
    SELF_EVOLUTION_REQUIRED_TOOLS, TOOL_ID_MIGRATIONS, WORKSPACE_HISTORY_LIMIT,
};
pub use state::{AppState, ConfirmPending, ConfirmState, TodoAskPending, ToolConfirmation};
// The provider layer owns the embedded model catalogue; these DTOs stay
// reachable from the crate root for the public config surface.
pub use providers::model_metadata::{ModelMetadata, ModelPricing};
// Window-level OS integration (backdrops, the notification card's work area,
// the context-menu switch, the macOS status bar) lives in `crate::platform`,
// one folder per OS.
use platform::apply_window_backdrop;
use window::{
    app_data_dir_before_tauri, create_main_window, focus_main_window, persisted_single_instance,
};
pub(crate) use window::set_window_vibrancy;
pub mod agents;
mod asr;
mod background;
mod backup;
mod db;
mod doc_mentions;
mod env;
mod event_batch;
mod events;
mod evolution_maintenance;
mod executable;
mod fatal;
mod figures;
mod git;
mod html_pdf;
mod http;
mod image_compress;
mod instance;
mod ipc;
mod llm_client;
mod llm_complete;
mod logger;
mod manuals;
// `src/utils/` is a plain folder holding standalone crates (workspace members
// `pdf2md-rs` and `knowledge-graph`), not a module: nothing here declares it.
pub mod mcp;
mod mention_cache;
mod notify;
mod open_target;
mod pdf_mentions;
mod plan;
mod research;
mod platform;
mod plugins;
mod process_guard;
mod prompt;
mod providers;
mod repo_import;
mod secret;
mod security;
mod skills;
mod speech_env;
mod speech_ipc;
mod storage;
mod system_locale;
mod takeover;
mod tools;
mod topic;
mod turn;
mod turn_context;
mod update;
mod voice_input;

// The guard family lives under `turn::guard` (class-organized tree); the
// historical `crate::turn_guard` path stays valid for every caller.
pub(crate) use turn::guard as turn_guard;
mod util;
mod workspace;
mod workspace_files;

use logger::AppLogger;
use serde::Serialize;
use tools::{timer, todos};

/// When `run()` entered — the earliest point the process owns. The startup
/// probes (`Logger initialized`, `Startup: setup finished`, the update check)
/// report their elapsed milliseconds against it, so a slow launch can be
/// located from the dated `app-*.log` files alone.
static STARTED: OnceLock<Instant> = OnceLock::new();

/// Milliseconds since `run()` started, or `0` before it ran.
pub fn startup_elapsed_ms() -> u128 {
    STARTED.get().map(|t| t.elapsed().as_millis()).unwrap_or(0)
}

pub(crate) const OPEN_APP_DATA_DIR_MENU_ID: &str = "open-app-data-dir";
pub(crate) const OPEN_WORKSPACE_DIR_MENU_ID: &str = "open-workspace-dir";
pub(crate) const SAVE_BACKUP_MENU_ID: &str = "save-backup";
pub(crate) const RESTORE_BACKUP_MENU_ID: &str = "restore-backup";
pub(crate) const MARKDOWN_EDIT_MENU_ID: &str = "markdown-edit";
pub(crate) const OPEN_ISSUE_MENU_ID: &str = "open-issue";
/// Where "Report an issue..." sends the user. Fixed on purpose — see
/// `open_issue_page`.
const ISSUE_URL: &str = "https://github.com/xlbbb-cn/ai-chat/issues/new";

// ─── App menu actions ────────────────────────────────────────────────────────
//
// Shared by the native menu (macOS global menu bar, and the File/Tools/Help
// entries on platforms that still show one) and the custom titlebar's `⋯`
// menu. The titlebar picks its paths with the dialog plugin on the frontend,
// then calls the commands below — Rust never blocks on a dialog there.

/// Open the OS file manager at the app data directory.
fn open_app_data_dir(app: &AppHandle) {
    if let Ok(data_dir) = app.path().app_data_dir() {
        let _ = app
            .opener()
            .open_path(data_dir.to_string_lossy().into_owned(), None::<&str>);
    }
}

/// Open the OS file manager at the active workspace directory.
///
/// The live `AppState.workspace_dir` is authoritative (it moves when the user
/// switches workspaces), so the command and the native menu share this helper.
fn open_workspace_dir(app: &AppHandle) -> Result<(), String> {
    let dir = crate::util::lock_recover(&app.state::<AppState>().workspace_dir).clone();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|e| e.to_string())
}

/// Open the GitHub "new issue" page in the system browser.
///
/// The destination is a constant rather than a command argument: the menu only
/// ever needs this one page, and a command that opens arbitrary URLs would let
/// anything running in the webview drive the browser.
fn open_issue_page(app: &AppHandle) -> Result<(), String> {
    app.opener()
        .open_url(ISSUE_URL, None::<&str>)
        .map_err(|e| e.to_string())
}

/// Read a Markdown file and hand it to the built-in editor via events.
fn read_markdown_into_editor(app: &AppHandle, markdown_path: &Path) {
    match fs::read_to_string(markdown_path) {
        Ok(content) => {
            let payload = events::MarkdownEditPayload {
                path: markdown_path.to_string_lossy().to_string(),
                content,
            };
            crate::events::emit(&app, events::MARKDOWN_EDIT_OPEN, payload);
        }
        Err(err) => {
            let msg = format!("Failed to open markdown file: {err}");
            crate::util::lock_recover(&app.state::<AppState>().logger).log("ERROR", &msg);
            crate::events::emit(&app, events::MARKDOWN_EDIT_ERROR, msg);
        }
    }
}

/// Restore a backup archive and log failures without interrupting the caller.
fn import_backup_archive(app: &AppHandle, backup_path: &Path) {
    if let Err(err) = backup::import_backup(app, backup_path) {
        crate::util::lock_recover(&app.state::<AppState>().logger)
            .log("ERROR", &format!("Restore backup failed: {err}"));
    }
}

// ─── Custom titlebar commands ────────────────────────────────────────────────

pub(crate) fn app_open_data_dir(app: AppHandle) {
    open_app_data_dir(&app);
}

pub(crate) fn app_open_workspace_dir(app: AppHandle) -> Result<(), String> {
    open_workspace_dir(&app)
}

/// Open `<workspace>/.data/tmp` — the workspace scratch root.
///
/// It holds the PDF conversion cache (expires on its own), the composer
/// pastes (24 h) and the sub-agent exchange batches (`agents/`).
pub(crate) fn app_open_workspace_tmp_dir(app: AppHandle) -> Result<(), String> {
    let workspace = crate::util::lock_recover(&app.state::<AppState>().workspace_dir).clone();
    let dir = workspace::tmp_root(&workspace);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|e| e.to_string())
}

/// Open `<workspace>/.data/` — the workspace state directory (database,
/// memory, skills, scripts, tmp).
pub(crate) fn app_open_ws_data_dir(app: AppHandle) -> Result<(), String> {
    let workspace = crate::util::lock_recover(&app.state::<AppState>().workspace_dir).clone();
    let dir = workspace::data_root(&workspace);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|e| e.to_string())
}

/// Open the GitHub new-issue page (titlebar `⋯` menu → Report an issue…).
pub(crate) fn app_open_issue_page(app: AppHandle) -> Result<(), String> {
    open_issue_page(&app)
}

/// Open `<app_data>/agents` — the folder holding every `llm` agent definition.
pub(crate) fn app_open_agents_dir(app: AppHandle) -> Result<(), String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("agents");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|e| e.to_string())
}

pub(crate) fn app_open_markdown(app: AppHandle, path: String) {
    read_markdown_into_editor(&app, Path::new(&path));
}

pub(crate) fn app_export_backup(app: AppHandle, path: String) -> Result<(), String> {
    if path.trim().is_empty() {
        return Err("Backup path is empty".into());
    }
    backup::spawn_backup_export(app, PathBuf::from(path));
    Ok(())
}

pub(crate) async fn app_import_backup(app: AppHandle, path: String) -> Result<(), String> {
    if path.trim().is_empty() {
        return Err("Backup path is empty".into());
    }
    let backup_path = PathBuf::from(path);
    // Import rewrites the workspace and the SQLite snapshot, so keep it off
    // the IPC thread.
    tauri::async_runtime::spawn_blocking(move || backup::import_backup(&app, &backup_path))
        .await
        .map_err(|err| format!("Backup import task failed: {err}"))?
}

/// Print an exported document — a Markdown draft, a reply — to `out_path`.
///
/// The HTML is built in the webview — it owns the rendered markup, KaTeX and
/// all — and printed here by a headless Chromium. `NO_PDF_ENGINE` means no
/// browser is installed, which the frontend answers with the print dialog
/// rather than an error.
pub(crate) async fn app_export_pdf(html: String, out_path: String) -> Result<String, String> {
    if html.trim().is_empty() {
        return Err("The document is empty".into());
    }
    if out_path.trim().is_empty() {
        return Err("PDF path is empty".into());
    }
    let out = PathBuf::from(out_path);
    html_pdf::export(&html, &out).await?;
    Ok(out.to_string_lossy().into_owned())
}

fn resolve_workspace_path(
    app: &AppHandle,
    instance: &instance::Instance,
    workspace_dir: Option<&str>,
) -> Result<PathBuf, String> {
    Ok(match workspace_dir.filter(|s| !s.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => {
            let app_workspace = app
                .path()
                .app_data_dir()
                .map_err(|e| e.to_string())?
                .join("workspace");
            instance.default_workspace(app_workspace)
        }
    })
}

/// Create the hidden `<workspace>/.data` layout (best effort, logged on error).
fn ensure_workspace_data_layout(state: &AppState, workspace_dir: &PathBuf) {
    if let Err(err) = workspace::ensure_data_layout(workspace_dir) {
        crate::util::lock_recover(&state.logger).log(
            "WARN",
            &format!(
                "Failed to create workspace data directory '{}': {err}",
                workspace::data_root(workspace_dir).display()
            ),
        );
    }
    // The built-in `plan-mode` skill: seeded once per workspace, an existing
    // copy is never overwritten (the mode's own instructions are compiled in,
    // so editing or deleting the seeded file does not change the mode).
    if let Err(err) = plan::ensure_builtin_skill(workspace_dir) {
        crate::util::lock_recover(&state.logger).log(
            "WARN",
            &format!(
                "Failed to seed the built-in plan-mode skill in '{}': {err}",
                workspace::skills_root(workspace_dir).display()
            ),
        );
    }
    // The built-in `research-mode` skill: same create-only seed, same
    // compiled-in instructions.
    if let Err(err) = research::ensure_builtin_skill(workspace_dir) {
        crate::util::lock_recover(&state.logger).log(
            "WARN",
            &format!(
                "Failed to seed the built-in research-mode skill in '{}': {err}",
                workspace::skills_root(workspace_dir).display()
            ),
        );
    }
}

/// Point the SQLite connection at `workspace_dir`'s database.
///
/// The database lives inside the workspace (`<workspace>/.data/chat.db`), so a
/// workspace switch must close the old connection and open (creating if
/// needed) the new one — otherwise history rows would keep landing in the
/// previous workspace's file.
fn reopen_workspace_db(state: &AppState, workspace_dir: &PathBuf) -> Result<(), String> {
    ensure_workspace_data_layout(state, workspace_dir);
    let db_path = workspace::db_path(workspace_dir);
    let db = db::open_db(&db_path)
        .map_err(|e| format!("failed to open database '{}': {e}", db_path.display()))?;
    let retention_days = crate::util::lock_recover(&state.config).log_retention_days as i64;
    match db::prune_old_logs(&db, retention_days) {
        Ok(0) => {}
        Ok(removed) => crate::util::lock_recover(&state.logger).log(
            "INFO",
            &format!("Log retention: removed {removed} rows older than {retention_days} days"),
        ),
        Err(err) => crate::util::lock_recover(&state.logger)
            .log("WARN", &format!("Log retention failed: {err}")),
    }
    // Same repair as at startup: a database written by an older build (or
    // edited by hand) can hold log rows of sessions that no longer exist.
    match db::prune_orphan_session_rows(&db, db::ORPHAN_ROW_MIN_AGE_MINUTES) {
        Ok(0) => {}
        Ok(removed) => crate::util::lock_recover(&state.logger).log(
            "INFO",
            &format!("Removed {removed} row(s) of deleted sessions from the log tables"),
        ),
        Err(err) => crate::util::lock_recover(&state.logger)
            .log("WARN", &format!("Orphan session sweep failed: {err}")),
    }
    // Swapping the connection in is exactly where a poisoned lock would strand
    // the workspace switch, and the fresh connection is the point either way.
    *db::lock_db(state) = db;
    Ok(())
}

pub(crate) fn apply_config(
    app: &AppHandle,
    state: &AppState,
    config: AppConfig,
) -> Result<(), String> {
    // Self-evolution mode owns `file_actions` and `memory`: they are forced
    // on before anything is written, so no caller (UI, backup restore) can switch them off while the
    // mode is active.
    let mut config = config;
    config.strip_retired_tools();
    config.enforce_self_evolution_tools();
    config.normalize_turn_limits();
    config.normalize_image_compression();
    config.normalize_removed_palette();
    // Tier / mood ids this build has no words for fall back here, so the
    // prompt renderer never has to guess.
    config.voice.normalize();
    config.voice_input.normalize();

    // The workspace history lives in the persisted config, so the resolved
    // path must be recorded *before* the file is written. Resolving it here
    // (the switch logic below reuses the value) means every route that
    // applies a config — Settings save, titlebar switch, backup restore — feeds
    // the same list.
    let new_workspace_path =
        resolve_workspace_path(app, &state.instance, config.workspace_dir.as_deref())?;
    config.remember_workspace(&new_workspace_path.to_string_lossy());

    let json = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?;
    // `write_config` serialises writes to the *shared* config, so a shadow
    // window merging its workspace history on exit cannot interleave with this
    // read-modify-write (a shadow's own copy needs no lock).
    state
        .instance
        .write_config(&state.config_path, &json)
        .map_err(|e| e.to_string())?;

    let logger_output = config.logger_output.clone();
    // A changed failure limit must also release tools that were disabled under
    // the old value: raising the limit is how a user un-breaks a session
    // without restarting the app.
    let (previous_failure_limit, log_payload_max_kb, log_interactions) = {
        let mut current = crate::util::lock_recover(&state.config);
        let previous = current.tool_failure_limit;
        *current = config;
        (
            previous,
            current.log_payload_max_kb,
            current.log_interactions,
        )
    };
    db::set_log_payload_max_kb(log_payload_max_kb);
    db::set_log_interactions(log_interactions);
    let failure_limit_changed =
        previous_failure_limit != crate::util::lock_recover(&state.config).tool_failure_limit;
    if failure_limit_changed {
        state.tool_guard.reset_all();
        crate::util::lock_recover(&state.logger)
            .log("INFO", "Tool failure guard reset (limit changed)");
    }
    // The MCP timeout is process-global in `mcp` (the transports have no
    // config handle): push the new value in; the next request reads it.
    crate::mcp::set_request_timeout_secs(
        crate::util::lock_recover(&state.config).mcp_request_timeout_secs,
    );

    fs::create_dir_all(&new_workspace_path).ok();
    // Note: `<workspace>/.data/skills` is NOT created eagerly. Skills are
    // discovered by scanning; a missing folder simply yields no workspace
    // skills until the Skills panel (or self-evolution) creates one.
    let previous_workspace_path = std::mem::replace(
        &mut *crate::util::lock_recover(&state.workspace_dir),
        new_workspace_path.clone(),
    );

    // A silent maintenance pass belongs to the workspace (and to the mode) it
    // started in. A switch or turning self-evolution off cancels it, so it can
    // never keep writing into a workspace the user just left.
    if previous_workspace_path != new_workspace_path
        || !crate::util::lock_recover(&state.config).self_evolution_mode
    {
        evolution_maintenance::cancel(state);
    }

    // The database, memories, todo lists and skills are all workspace-scoped
    // (`<workspace>/.data`), so a workspace switch must re-point the SQLite
    // connection before the UI reloads anything from it.
    if previous_workspace_path != new_workspace_path {
        // Stdio MCP children are rooted in the workspace they were started in
        // (`mcp::build_stdio_cmd`), so a switch must retire them. The next MCP
        // tool call re-spawns them through `ensure_stdio_process`, now rooted
        // in the new workspace.
        let app_handle = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Some(state) = app_handle.try_state::<AppState>() {
                mcp::stop_all_stdio_processes(&state).await;
            }
        });

        // Plugin instances are rooted in the workspace they were started in
        // (their `PLUGIN_WORKSPACE` and their folder), so a switch retires
        // them; the first plugin call in the new workspace spawns its own.
        let app_handle = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Some(state) = app_handle.try_state::<AppState>() {
                state.plugins.stop_all().await;
                // Page tokens name a folder in the workspace that just closed.
                state.plugins.clear_page_tokens();
            }
        });

        reopen_workspace_db(state, &new_workspace_path)?;

        // Timers resume a chat session that lives in this workspace's
        // database, so the registry moves with the workspace: the current set
        // is flushed back to the old file (it re-arms when that workspace is
        // opened again) and the new file's set is armed here.
        timer::rebase_workspace(app, workspace::timers_path(&new_workspace_path));

        // The session memory scope is persisted per workspace
        // (`<workspace>/.data/memory/session`): swap the in-memory map for the
        // new workspace's files.
        *crate::util::lock_recover(&state.session_memories) =
            tools::memory::load_session_memories(&new_workspace_path);

        // The active skill list is workspace-scoped too: skills that came from
        // the old workspace may not exist in the new one. Notify the UI so it
        // can reload `skills.status` and re-validate the selection.
        crate::events::emit(
            &app,
            events::WORKSPACE_CHANGED,
            new_workspace_path.to_string_lossy().to_string(),
        );
    } else {
        ensure_workspace_data_layout(state, &new_workspace_path);
    }

    if let Some(win) = app.get_webview_window("main") {
        let title = state.instance.window_title(&new_workspace_path);
        let _ = win.set_title(&title);
    }

    let mut logger = crate::util::lock_recover(&state.logger);
    logger.set_output(logger_output);
    logger.log("INFO", "Configuration updated");

    Ok(())
}

// ─── App State ───────────────────────────────────────────────────────────────

// ─── Config commands ──────────────────────────────────────────────────────────

pub(crate) fn get_config(state: State<'_, AppState>) -> AppConfig {
    let mut config = crate::util::lock_recover(&state.config).clone();
    // Retired tool ids are dropped on the way out too, so the UI never renders
    // a switch for a tool that no longer exists.
    config.strip_retired_tools();
    // The UI must see the enforced selection, so the two self-evolution tools
    // always show as enabled while the mode is on.
    config.enforce_self_evolution_tools();
    // A value written by an older build must not reach the UI either.
    config.normalize_removed_palette();
    config.voice.normalize();
    config.voice_input.normalize();
    config
}

pub(crate) fn save_config(
    app: AppHandle,
    state: State<'_, AppState>,
    config: AppConfig,
) -> Result<(), String> {
    apply_config(&app, &state, config)
}

/// Store (or clear) the context window for one model id.
///
/// The Settings form only edits the main model's window, but an `llm`
/// sub-agent may run a different model. The budget is keyed by model id and
/// shared by every agent that uses it, so the Agents panel updates just this
/// entry instead of round-tripping the whole `AppConfig` form.
pub(crate) fn set_model_context_length(
    app: AppHandle,
    state: State<'_, AppState>,
    model: String,
    context_length: Option<u32>,
) -> Result<(), String> {
    let model = model.trim().to_string();
    if model.is_empty() {
        return Err("A model id is required to store a context window.".to_string());
    }

    let mut config = crate::util::lock_recover(&state.config).clone();
    match context_length.filter(|value| *value > 0) {
        Some(value) => {
            config.model_context_lengths.insert(model, value);
        }
        None => {
            config.model_context_lengths.remove(&model);
        }
    }
    apply_config(&app, &state, config)
}

pub(crate) async fn fetch_models(
    state: State<'_, AppState>,
    api_base_url: Option<String>,
    api_key: Option<String>,
    custom_headers: Option<Vec<RequestHeader>>,
    model_patterns: Option<Vec<String>>,
) -> Result<Vec<RemoteModel>, String> {
    // The settings panel must be able to list the models of an endpoint it has
    // not saved yet, so the caller may override the connection fields. `None`
    // keeps the saved configuration, and nothing here is ever written back.
    // `model_patterns` carries a provider profile's patterns: with a usable one
    // only the ids it matches come back (`ProviderProfile::matches`'s rules),
    // so a provider fetch never pulls the endpoint's unrelated models.
    let mut config = crate::util::lock_recover(&state.config).clone();
    if let Some(base_url) = api_base_url {
        config.api_base_url = base_url;
    }
    if let Some(key) = api_key {
        config.api_key = key;
    }
    if let Some(headers) = custom_headers {
        config.custom_headers = headers;
    }

    let base_url = config.api_base_url.trim().trim_end_matches('/').to_string();
    if base_url.is_empty() {
        return Err("Enter the API base URL before fetching the model list.".to_string());
    }
    let provider = crate::providers::resolve("", &base_url, None);
    let url = provider.models_url(&base_url);

    let client = llm_complete::build_http_client()?;
    let headers = llm_complete::custom_request_headers(&config);
    let mut request = client
        .get(&url)
        .header(reqwest::header::ACCEPT, "application/json");
    if !llm_complete::has_authorization_header(&headers) {
        request = request.bearer_auth(&config.api_key);
    }
    let res = llm_complete::apply_request_headers(request, &headers)
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !res.status().is_success() {
        let body = res
            .text()
            .await
            .unwrap_or_else(|_| "failed to fetch models".to_string());
        return Err(llm_complete::extract_upstream_error_message(&body));
    }

    let body: serde_json::Value = res.json().await.map_err(|e| e.to_string())?;
    if let Some(object_type) = body.get("object").and_then(|v| v.as_str()) {
        if object_type != "list" {
            return Err(format!(
                "Invalid models response: expected object='list', got '{object_type}'"
            ));
        }
    }
    let models = body
        .get("data")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "Invalid models response: missing data array".to_string())?;

    let patterns = model_patterns.unwrap_or_default();
    let mut models_out: Vec<RemoteModel> = models
        .iter()
        .filter_map(|m| {
            let id = m.get("id").and_then(|id| id.as_str())?.to_string();
            if !crate::config::model_allowed_by_patterns(&patterns, &id) {
                return None;
            }
            Some(RemoteModel {
                id,
                context_length: provider.context_length(m),
            })
        })
        .collect();

    models_out.sort_by(|a, b| a.id.cmp(&b.id));
    models_out.dedup_by(|a, b| a.id == b.id);
    Ok(models_out)
}

/// One entry of the remote `/models` listing.
#[derive(Debug, Clone, Serialize)]
pub struct RemoteModel {
    pub id: String,
    /// Context window in tokens, when the provider reports one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_length: Option<u64>,
}
/// Snapshot of the background tasks of one chat session (UI management).
pub(crate) fn list_background_tasks(
    session_id: Option<String>,
    state: State<'_, AppState>,
) -> Vec<tools::background::BackgroundTaskSnapshot> {
    match session_id {
        Some(session_id) => state.background_tasks.list(&session_id),
        None => Vec::new(),
    }
}

/// Cancel one background task (the UI's cancel button). Returns the updated
/// snapshot so the caller can update its entry without waiting for an event.
pub(crate) fn cancel_background_task(
    task_id: String,
    state: State<'_, AppState>,
) -> Result<tools::background::BackgroundTaskSnapshot, String> {
    state
        .background_tasks
        .cancel(&task_id)
        .ok_or_else(|| format!("Unknown background task '{task_id}'"))
}

/// The session's active todo list, or `null` when it has none. The todo panel
/// is mounted per assistant message, so a list created in an earlier turn (or
/// before a reload) has to be fetched instead of waiting for the next
/// `todo-state` event.
pub(crate) fn get_active_todo_list(
    app: AppHandle,
    session_id: String,
) -> Result<Option<todos::TodoListSummary>, String> {
    todos::get_active_list(&app, &session_id)
}

/// Called by the frontend to confirm or deny a pending dangerous-command execution.
/// `request_id` must match the currently pending request; stale confirmations
/// from an earlier dialog are ignored so they cannot approve the wrong command.
pub(crate) fn confirm_command(
    app: AppHandle,
    state: State<'_, AppState>,
    request_id: String,
    confirmed: bool,
    username: Option<String>,
    password: Option<String>,
) {
    let mut slots = crate::util::lock_recover(&state.confirm.sender);
    // A stale answer must not take a newer request's slot: only the matching
    // request id is consumed, everything else is left untouched. The scan is
    // over the few conversations that have a dialog open right now.
    let key = slots
        .iter()
        .find(|(_, pending)| pending.request_id == request_id)
        .map(|(key, _)| key.clone());
    let Some(key) = key else { return };
    if let Some(pending) = slots.remove(&key) {
        // The user answered: this is a decision, so `unanswered` stays false.
        let _ = pending.tx.send(ToolConfirmation {
            confirmed,
            unanswered: false,
            username,
            password,
        });
    }
    drop(slots);
    note_gates(&app);
}

/// How many conversations are blocked on the user right now: a tool approval or
/// a `todos ask` form. The two slots share one gate per conversation, so the
/// same chat is never counted twice.
pub(crate) fn waiting_gate_count(state: &AppState) -> usize {
    let approvals = state.confirm.sender.lock().map(|slots| slots.len()).unwrap_or(0);
    let asks = state.confirm.todo_ask.lock().map(|slots| slots.len()).unwrap_or(0);
    approvals + asks
}

/// Hand the current waiting-gate count to the platform bar (the macOS menu bar
/// badge). The one funnel for every gate slot change — register, answer,
/// timeout, cancel — so the badge cannot drift from `AppState.confirm`.
pub(crate) fn note_gates(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    crate::platform::note_gates(app, waiting_gate_count(&state));
}

/// Close this conversation's pending gates without an answer.
///
/// The "summarize, then stop" half of the Stop button needs the turn to reach
/// its next request boundary, and a turn parked on a dialog never will: that
/// wait ends on an answer, on its ceiling, or on the turn's cancel flag — and a
/// graceful stop raises none of them. The gates are therefore closed the way a
/// timeout closes them: `unanswered` / `answers: None` say that nobody decided
/// anything, so no tool runs and the model is not told the user refused.
pub(crate) fn close_pending_gates(app: &AppHandle, state: &AppState, session_id: &str) {
    let approval = {
        let mut slots = crate::util::lock_recover(&state.confirm.sender);
        slots.remove(session_id)
    };
    if let Some(pending) = approval {
        let _ = pending.tx.send(ToolConfirmation {
            confirmed: false,
            unanswered: true,
            ..Default::default()
        });
    }
    let ask = {
        let mut slots = crate::util::lock_recover(&state.confirm.todo_ask);
        slots.remove(session_id)
    };
    if let Some(pending) = ask {
        if let Some(tx) = pending.tx {
            let _ = tx.send(crate::todos::TodoAskReply { answers: None });
        }
    }
    // The wait is over for this conversation, so the platform badge has to
    // recount — the same funnel every other slot change goes through.
    note_gates(app);
}

/// The still-open approval request — a webview reload loses the listener and
/// the dialog, so the restored UI fetches the pending payload the same way
/// `get_pending_todo_ask` restores the question form.
///
/// `session_id` narrows it to one conversation, which is what a window that
/// just switched to that chat needs. Without it any pending request answers,
/// which is what a plugin asking "what is waiting for me?" meant before the
/// gates became per-conversation.
pub(crate) fn get_pending_confirm(
    state: State<'_, AppState>,
    session_id: Option<String>,
) -> Option<serde_json::Value> {
    let slots = state.confirm.sender.lock().ok()?;
    match session_id {
        Some(sid) => slots.get(&sid).map(|pending| pending.payload.clone()),
        None => slots.values().next().map(|pending| pending.payload.clone()),
    }
}

/// Every still-open approval, one per conversation — what a window restores on
/// load, so a gate that belongs to a conversation the user is *not* looking at
/// still badges its row in the History panel.
pub(crate) fn get_pending_confirms(state: State<'_, AppState>) -> Vec<serde_json::Value> {
    let Ok(slots) = state.confirm.sender.lock() else {
        return Vec::new();
    };
    slots
        .values()
        .map(|pending| pending.payload.clone())
        .collect()
}

/// The frontend's answer to a pending `todos ask` form. `answers` carries one
/// `{ id, value }` pair per question on submit; `None` dismisses the form
/// (the tool then tells the model the user skipped it). `request_id` must
/// match the pending request, so a stale panel cannot answer a newer form.
pub(crate) fn todo_ask_reply(
    app: AppHandle,
    state: State<'_, AppState>,
    request_id: String,
    answers: Option<Vec<todos::TodoAskAnswer>>,
) {
    let mut slots = crate::util::lock_recover(&state.confirm.todo_ask);
    let key = slots
        .iter()
        .find(|(_, pending)| pending.request_id == request_id)
        .map(|(key, _)| key.clone());
    let Some(key) = key else { return };
    if let Some(pending) = slots.remove(&key) {
        if let Some(tx) = pending.tx {
            let _ = tx.send(todos::TodoAskReply { answers });
        }
    }
    drop(slots);
    note_gates(&app);
}

/// The still-open `todos ask` form — a webview reload loses the listener and
/// the panel, so the restored UI fetches the pending payload the same way
/// `get_evolution_maintenance_state` restores the napping face. `session_id`
/// narrows it to one conversation; without it, any pending form answers.
pub(crate) fn get_pending_todo_ask(
    state: State<'_, AppState>,
    session_id: Option<String>,
) -> Option<serde_json::Value> {
    let slots = state.confirm.todo_ask.lock().ok()?;
    match session_id {
        Some(sid) => slots.get(&sid).map(|pending| pending.payload.clone()),
        None => slots.values().next().map(|pending| pending.payload.clone()),
    }
}

/// Every still-open question form, one per conversation (see
/// [`get_pending_confirms`]).
pub(crate) fn get_pending_todo_asks(state: State<'_, AppState>) -> Vec<serde_json::Value> {
    let Ok(slots) = state.confirm.todo_ask.lock() else {
        return Vec::new();
    };
    slots
        .values()
        .map(|pending| pending.payload.clone())
        .collect()
}

pub(crate) fn get_workspace_dir(state: State<'_, AppState>) -> String {
    crate::util::lock_recover(&state.workspace_dir)
        .to_string_lossy()
        .to_string()
}

/// Windows paths differ only in case and separator style, so the workspace
/// switcher compares them the way the history dedup does.
fn same_workspace_path(a: &str, b: &str) -> bool {
    let normalize = |value: &str| {
        value
            .trim()
            .trim_end_matches(['/', '\\'])
            .replace('\\', "/")
            .to_lowercase()
    };
    normalize(a) == normalize(b)
}

/// Switch the workspace in place — the titlebar's workspace indicator.
///
/// The Settings panel *stages* `workspace_dir` and only applies it on "Save
/// Changes"; the titlebar is a shortcut, so it writes that one field onto the
/// current config instead of round-tripping the whole form. A form copy that
/// predates another panel's edit must never overwrite it, which is why this is
/// a dedicated command (same reason as `set_model_context_length`).
pub(crate) fn set_workspace_dir(
    app: AppHandle,
    state: State<'_, AppState>,
    workspace_dir: Option<String>,
) -> Result<String, String> {
    // A running turn owns the workspace it started in: its tool calls resolve
    // paths against it, and its rows are written through the database handle
    // the switch closes. Several sessions can run at once, so ANY active turn
    // refuses the switch. The UI disables the rows while streaming; this guard
    // is what makes a hand-crafted invoke fail instead of corrupting a turn.
    if state.turns.any() {
        return Err(
            "A reply is still streaming — switch the workspace when every running turn ends."
                .to_string(),
        );
    }

    // The user picked this folder, so it may be created — but it has to be
    // usable *before* the config is written: `apply_config` persists the path
    // first and opens the database afterwards, so an unusable folder (a missing
    // drive, a path that is really a file, a read-only volume) would be saved
    // and the window would keep pointing at a workspace it never opened.
    if let Some(dir) = workspace_dir
        .as_deref()
        .map(str::trim)
        .filter(|dir| !dir.is_empty())
    {
        workspace::prepare_workspace(Path::new(dir))?;
    }

    let mut config = crate::util::lock_recover(&state.config).clone();
    config.workspace_dir = workspace_dir
        .map(|dir| dir.trim().to_string())
        .filter(|dir| !dir.is_empty());
    apply_config(&app, &state, config)?;
    Ok(crate::util::lock_recover(&state.workspace_dir)
        .to_string_lossy()
        .to_string())
}

/// One row of the titlebar workspace switcher.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct WorkspaceHistoryEntry {
    path: String,
    /// Whether the folder is still on disk — a recorded workspace may have
    /// been moved or deleted since it was last used.
    exists: bool,
    /// Whether this is the workspace the window shows now. Compared against
    /// the *resolved* path, so the default (app-data) workspace highlights
    /// correctly even though `config.workspace_dir` is `None` there.
    current: bool,
}

/// The workspaces the titlebar switcher offers — one call, everything the
/// popup needs.
///
/// The list is derived (recorded history + resolved current path), so the UI
/// never rebuilds it from `AppConfig`: that only knows `workspace_dir: None`
/// for the default workspace, not the path it resolves to.
pub(crate) fn workspace_history_entries(state: State<'_, AppState>) -> Vec<WorkspaceHistoryEntry> {
    let current = crate::util::lock_recover(&state.workspace_dir)
        .to_string_lossy()
        .to_string();
    let config = crate::util::lock_recover(&state.config);
    config
        .workspace_history
        .iter()
        .filter(|entry| !entry.trim().is_empty())
        .map(|entry| WorkspaceHistoryEntry {
            path: entry.clone(),
            exists: PathBuf::from(entry).is_dir(),
            current: same_workspace_path(entry, &current),
        })
        .collect()
}

/// Remove one row from the titlebar switcher's list — the row's trailing
/// remove action.
///
/// This is a **list-only** edit: nothing on disk is touched, so the folder,
/// its hidden `.data` state and its chat database stay exactly where they are.
/// Picking the folder again (or using "Choose another folder…") adds it back.
/// The active workspace is refused: every config write re-records the resolved
/// current path, so removing it would silently undo itself on the next save.
pub(crate) fn forget_workspace(
    app: AppHandle,
    state: State<'_, AppState>,
    workspace_path: String,
) -> Result<(), String> {
    let target = workspace_path.trim();
    if target.is_empty() {
        return Err("A workspace path is required.".to_string());
    }
    let current = crate::util::lock_recover(&state.workspace_dir)
        .to_string_lossy()
        .to_string();
    if same_workspace_path(target, &current) {
        return Err(
            "The workspace in use cannot be removed — switch to another one first.".to_string(),
        );
    }

    let mut config = crate::util::lock_recover(&state.config).clone();
    if !forget_workspace_entry(&mut config.workspace_history, target) {
        return Ok(()); // no such row — nothing to persist
    }
    apply_config(&app, &state, config)
}

/// Pure list edit behind `forget_workspace`, so the case / separator matching
/// is testable without an `AppHandle`. Returns whether a row was removed.
fn forget_workspace_entry(history: &mut Vec<String>, target: &str) -> bool {
    let before = history.len();
    history.retain(|entry| !same_workspace_path(entry, target));
    history.len() != before
}

/// Which window this is: the primary, or a shadow running on a temporary copy
/// of the configuration (see `instance.rs`). The Settings panel uses it to
/// explain why this window's changes will not be remembered.
pub(crate) fn get_instance_info(state: State<'_, AppState>) -> instance::InstanceInfo {
    state.instance.info()
}

pub(crate) fn save_markdown_file(path: String, content: String) -> Result<(), String> {
    fs::write(PathBuf::from(path), content).map_err(|e| e.to_string())
}

// ─── Entry point ─────────────────────────────────────────────────────────────

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = STARTED.set(Instant::now());
    let context = tauri::generate_context!();

    // A packaged build has no console, and the logger is not created until
    // `setup`: anything that dies on the way up is otherwise silent, with no
    // `app-*.log` line and nothing in the Windows event log. `fatal` records it
    // in `crash.log` and puts a message box in front of the user.
    let identifier = context.config().identifier.clone();
    fatal::init(app_data_dir_before_tauri(&identifier));

    // Multi-instance bookkeeping (see `instance.rs`): the first process takes
    // the primary role and keeps the shared config; every later one has to run
    // on a private copy. The role is settled here because the lock is the only
    // thing that tells a second process not to write the shared file — but the
    // shadow *directory* is only created in `setup`, so a launch the
    // single-instance plugin aborts leaves nothing behind.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let claimed_instance = app_data_dir_before_tauri(context.config().identifier.as_str())
        .map(instance::Instance::claim);
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let claimed_instance: Option<instance::Instance> = None;

    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default();

    // Must stay the first plugin: a second instance has to be detected before
    // any other setup runs. The switch is read from disk here because the
    // plugin is installed before `setup` (and therefore before `AppState`).
    //
    // Release builds only: a debug build shares the bundle identifier with the
    // installed app, so registering the plugin there would make `tauri dev`
    // exit (and focus the packaged app) whenever it is already running.
    // A `tauri dev` build shares the identifier with the packaged app and must
    // keep running next to it, so it neither registers the plugin nor closes
    // anything. That is a runtime decision rather than a `cfg`, so the takeover
    // below is still type-checked in every profile.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if cfg!(not(debug_assertions)) && persisted_single_instance(&identifier) {
        // The plugin keys its mutex on the identifier alone, so a process of an
        // older version counts as "the instance" too: an upgrade that starts
        // the new exe while the previous one is still open ends in the
        // hand-over path — command line forwarded to the old window, `exit(0)`,
        // no window and no log line. Close what the upgrade left behind first.
        match takeover::close_stale(&identifier) {
            takeover::Outcome::Stuck(pid, err) => {
                fatal::fatal(
                    "Rabbit Chat Studio 无法启动 / failed to start",
                    &format!(
                        "上一个版本（pid {pid}）仍在运行，并且无法自动关闭。\n\
                         An older version (pid {pid}) is still running and could not be closed.\n\n\
                         {err}\n\n\
                         请手动结束它后重新启动 / end it in Task Manager, then start again."
                    ),
                );
                std::process::exit(1);
            }
            outcome => {
                if let Some(summary) = outcome.summary() {
                    fatal::note("TAKEOVER", &summary);
                }
            }
        }
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            focus_main_window(app);
        }));
    }

    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        // A plugin's own settings page (`config_page`) and its sibling assets.
        // One scheme for every plugin; the token in the path scopes a request
        // to one folder, and every response carries the page's CSP
        // (`plugins/page.rs`).
        .register_uri_scheme_protocol(
            crate::plugins::page::PAGE_SCHEME,
            crate::plugins::page::serve,
        )
        .on_menu_event(|app, event| {
            if event.id() == OPEN_APP_DATA_DIR_MENU_ID {
                open_app_data_dir(app);
            } else if event.id() == OPEN_WORKSPACE_DIR_MENU_ID {
                let _ = open_workspace_dir(app);
            } else if event.id() == SAVE_BACKUP_MENU_ID {
                if let Some(path) = app
                    .dialog()
                    .file()
                    .add_filter("Backup", &["zip"])
                    .set_file_name(backup::default_export_file_name(app))
                    .blocking_save_file()
                {
                    if let Some(backup_path) = path.into_path().ok() {
                        backup::spawn_backup_export(app.clone(), backup_path);
                    }
                }
            } else if event.id() == RESTORE_BACKUP_MENU_ID {
                if let Some(path) = app
                    .dialog()
                    .file()
                    .add_filter("Backup", &["zip"])
                    .blocking_pick_file()
                {
                    if let Some(backup_path) = path.into_path().ok() {
                        import_backup_archive(app, &backup_path);
                    }
                }
            } else if event.id() == MARKDOWN_EDIT_MENU_ID {
                if let Some(path) = app
                    .dialog()
                    .file()
                    .add_filter("Markdown", &["md", "markdown", "mdown", "mkd"])
                    .blocking_pick_file()
                {
                    if let Some(markdown_path) = path.into_path().ok() {
                        read_markdown_into_editor(app, &markdown_path);
                    }
                }
            } else if event.id() == OPEN_ISSUE_MENU_ID {
                let _ = open_issue_page(app);
            }
        })
        .setup(move |app| {
            crate::event_batch::start(app.handle());
            let data_dir = app
                .path()
                .app_data_dir()
                .expect("failed to get app data dir");
            fs::create_dir_all(&data_dir).ok();
            // The master key that seals `api_key` (and the `secret.key` file
            // holding it) live next to `config.json`, so `secret` has to know
            // the directory Tauri really resolved before the first read of the
            // config — that read deserializes a sealed key.
            secret::set_data_dir(&data_dir);

            // Only macOS gets a native menu bar (`platform::install_app_menu`):
            // there it lands in the system-wide bar. On GTK/Win32 `set_menu`
            // would draw a bar *inside* the window, stacked above our
            // decorations-less custom titlebar — so those platforms rely on
            // the titlebar's `⋯` menu, which carries the very same entries
            // (see `TitleBar.tsx`).
            crate::platform::install_app_menu(app);

            // Multi-instance: drop copies left behind by killed windows, then
            // settle this process's role. The primary keeps using the shared
            // `config.json`; every later window gets a private snapshot so it
            // can neither read nor move another window's workspace.
            //
            // The claim was taken before Tauri existed, from the same path
            // `app_data_dir()` resolves to. Should the two ever diverge, release
            // the wrong claim and take the real one: continuing with it would
            // read and seed a config in a directory the app does not use.
            let mut instance = match claimed_instance {
                Some(instance) if instance.data_dir() == data_dir => instance,
                Some(instance) => {
                    instance.shutdown();
                    instance::Instance::claim(data_dir.clone())
                }
                None => instance::Instance::claim(data_dir.clone()),
            };
            let swept = instance::collect_garbage(&data_dir);
            // The per-host Python environment lives in app data (a venv cannot
            // travel with the workspace). Export its root so every child
            // process — shell scripts, plugins, MCP servers — can find the
            // interpreter without a baked-in absolute path (`env.rs`).
            env::publish(instance.data_dir());
            // Reported to the dated `app-*.log` below — the logger does not exist yet.
            let mut prepare_error: Option<String> = None;
            let config_path = instance.prepare().unwrap_or_else(|err| {
                // Opening the app beats perfect isolation: fall back to the
                // shared config instead of refusing to start.
                prepare_error = Some(err);
                instance.main_config_path()
            });

            let mcp_servers_path = data_dir.join("mcp_servers.json");
            let agents_config_path = data_dir.join("sub_agents.json");
            let raw_config = if config_path.exists() {
                fs::read_to_string(&config_path).ok()
            } else {
                None
            };
            // An `api_key` still sitting in the file as plaintext (written by a
            // build before the key was sealed) is upgraded by the startup write
            // below instead of waiting for the user to save Settings once.
            let key_needs_sealing = raw_config
                .as_deref()
                .is_some_and(secret::needs_upgrade);
            let config: AppConfig = raw_config
                .as_deref()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();
            // A config edited outside the app may be missing the tools that
            // self-evolution mode requires — re-add them before the first turn.
            let mut config = config;
            config.strip_retired_tools();
            config.enforce_self_evolution_tools();
            config.normalize_turn_limits();
            config.normalize_image_compression();
            // A palette this build no longer ships is dropped now; the startup
            // write below persists the cleaned value.
            let removed_palette = config.palette.as_deref() == Some("sakura");
            config.normalize_removed_palette();
            config.voice.normalize();
            config.voice_input.normalize();
            // Frosted glass became opt-in: the default is now `off` — the opaque
            // "faux glass" band, no `backdrop-filter`, no native backdrop (see
            // docs/agents/interface-design.md, "Frosted glass"). A profile that
            // already has a config file predates that default, so it keeps the
            // glass it has been showing: stamp `standard` once. A fresh install
            // has no file yet and stays unset, which every reader treats as
            // `off`. A level already in the file is a `Some(...)` and untouched.
            let legacy_glass_default = config_path.exists() && config.glass_effect.is_none();
            if legacy_glass_default {
                config.glass_effect = Some("standard".to_string());
            }

            // Resolve the active workspace first: the database, memory, todo
            // lists and skills all live in its hidden `.data` directory, so the
            // workspace must be known before the database is opened.
            // A configured workspace has to be there *now*: an unplugged drive
            // or a moved folder would otherwise be recreated as an empty
            // workspace and its history would look lost, so such a start falls
            // back to the default (app-data) workspace. The configuration keeps
            // the user's path — plug the drive back in and the next start
            // returns to it; the reason goes to `app.log` below.
            let resolved = workspace::resolve_startup_workspace(
                config
                    .workspace_dir
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(Path::new),
                instance.default_workspace(data_dir.join("workspace")),
            );
            let workspace_fallback = resolved.fallback;
            let workspace_dir = resolved.path;
            // Warm the memory-entry cache off the request path. The first turn
            // of a session builds its hint from every evolution entry, and on a
            // large scope that read+parse+tokenize pass (~1.6 s at 6 000
            // entries) is latency the user would otherwise feel before the
            // model starts. A plain thread keeps it off startup as well.
            let warm_workspace = workspace_dir.clone();
            std::thread::spawn(move || {
                crate::tools::memory::warm_memory_cache(&warm_workspace)
            });
            // First launch (or a config that never carried a choice): adopt the
            // OS user-interface language once and persist it. The value is a
            // decision, not a default — a pick in Settings or an imported
            // backup is never overwritten — so the UI cannot silently switch
            // language later when the system language changes.
            let mut config_dirty = removed_palette || legacy_glass_default || key_needs_sealing;
            let mut adopted_language: Option<String> = None;
            if !config
                .language
                .as_deref()
                .is_some_and(system_locale::is_supported)
            {
                if let Some(locale) = system_locale::detect() {
                    config.language = Some(locale.to_string());
                    adopted_language = config.language.clone();
                    config_dirty = true;
                }
            }
            // Seed the history with the workspace we are about to open: on the
            // first launch after the upgrade this is the only entry, and it
            // becomes pickable again as soon as the user switches away once.
            // A fallback start records nothing: the configured path is still
            // the user's choice, and the switcher would otherwise fill up with
            // the default workspace they never picked.
            if workspace_fallback.is_none()
                && config.remember_workspace(&workspace_dir.to_string_lossy())
            {
                config_dirty = true;
            }
            // One write for both: the first launch seeds the history and the
            // language, a later launch usually writes nothing at all.
            if config_dirty {
                if let Ok(json) = serde_json::to_string_pretty(&config) {
                    instance.write_config(&config_path, &json).ok();
                }
            }
            // `<workspace>/.data/skills` is created on demand (e.g. by the Skills
            // panel or self-evolution); skill listing tolerates its absence.

            let db_path = workspace::db_path(&workspace_dir);
            // An unusable database used to abort startup here. A corrupt page
            // (the job-object kill at exit can leave a hot journal), a
            // read-only or full `.data` directory, or a second instance
            // holding the file must not make the app unopenable with no
            // explanation — `reopen_workspace_db` already reports this same
            // failure instead of panicking, so fall back to an in-memory
            // transcript and record why once there is a logger to record it in.
            let (db, db_fallback) = match db::open_db(&db_path) {
                Ok(db) => (db, None),
                Err(err) => (
                    db::open_memory_db().expect("an in-memory database always opens"),
                    Some(format!(
                        "Workspace database '{}' is unusable ({err}); this session's history and logs stay in memory only",
                        db_path.display()
                    )),
                ),
            };

            let app_logger = AppLogger::new(
                cfg!(debug_assertions),
                config.logger_output.clone(),
                data_dir.clone(),
                format!("{}-{}", instance.role().as_str(), std::process::id()),
            );
            app_logger.log(
                "INFO",
                &format!("Logger initialized (startup {}ms)", startup_elapsed_ms()),
            );
            if let Some(message) = &db_fallback {
                app_logger.log("ERROR", message);
            }

            // The window is created here, not by Tauri before this closure runs,
            // so that a webview which will not come up is an error we can show
            // instead of a panic nobody sees (see `fatal`). The frontend cannot
            // get ahead of us: its `invoke` calls are dispatched on this same
            // thread, which is still inside `setup`.
            if let Err(err) = create_main_window(app) {
                let chain = fatal::error_chain(&err);
                let mut body = format!(
                    "窗口和 WebView2 创建失败，程序无法继续启动。\n\
                     The window and its WebView2 could not be created.\n\n\
                     {chain}\n\n版本 / version {}",
                    env!("CARGO_PKG_VERSION")
                );
                if let Some(hint) = fatal::hint_for(&chain) {
                    body.push_str(&format!("\n提示 / hint：{hint}"));
                }
                body.push_str(&format!("\n数据目录 / data directory：{}", data_dir.display()));
                app_logger.log("ERROR", &format!("Main window creation failed: {chain}"));
                fatal::fatal("Rabbit Chat Studio 无法启动 / failed to start", &body);
                app.handle().exit(1);
                return Ok(());
            }

            if let Some(language) = adopted_language.as_deref() {
                app_logger.log(
                    "INFO",
                    &format!("UI language: {language} (adopted from the system)"),
                );
            }
            if let Some(reason) = workspace_fallback.as_deref() {
                app_logger.log("WARN", &format!("Workspace fallback: {reason}"));
            }

            if swept > 0 {
                app_logger.log(
                    "INFO",
                    &format!("Multi-instance: removed {swept} leftover shadow directory(ies)"),
                );
            }
            if let Some(err) = prepare_error {
                app_logger.log(
                    "WARN",
                    &format!("Multi-instance: {err}; using the shared config"),
                );
            }

            // Timers used to live in the app data directory, shared by every
            // workspace; they now sit next to the sessions they resume. Move
            // the old file into the active workspace once.
            let timers_path = workspace::timers_path(&workspace_dir);
            if let Err(err) =
                timer::migrate_legacy_file(&data_dir.join("timers.json"), &timers_path)
            {
                app_logger.log("WARN", &format!("Timer migration failed: {err}"));
            }

            // Log retention: request/interaction rows are debugging data, so
            // drop anything past the retention window (Settings → Debug) on
            // startup. Conversations in `history` are never touched.
            match db::prune_old_logs(&db, config.log_retention_days as i64) {
                Ok(0) => {}
                Ok(removed) => app_logger.log(
                    "INFO",
                    &format!(
                        "Log retention: removed {removed} rows older than {} days",
                        config.log_retention_days
                    ),
                ),
                Err(err) => app_logger.log("WARN", &format!("Log retention failed: {err}")),
            }

            // Sessions deleted by an older build kept their log and
            // orchestration rows: the Monitor queries by the current session,
            // so nothing can reach them, yet they hold their disk space until
            // the window expires. Sweep them once per open.
            match db::prune_orphan_session_rows(&db, db::ORPHAN_ROW_MIN_AGE_MINUTES) {
                Ok(0) => {}
                Ok(removed) => app_logger.log(
                    "INFO",
                    &format!("Removed {removed} row(s) of deleted sessions from the log tables"),
                ),
                Err(err) => app_logger.log("WARN", &format!("Orphan session sweep failed: {err}")),
            }

            // The dated log files follow the same window (`0` = keep forever):
            // startup sweeps `app-*.log` so they cannot accumulate forever.
            let removed_logs = logger::sweep_dated_files(&data_dir, config.log_retention_days);
            if removed_logs > 0 {
                app_logger.log(
                    "INFO",
                    &format!(
                        "Log retention: removed {removed_logs} app-*.log file(s) older than {} days",
                        config.log_retention_days
                    ),
                );
            }

            // The log payload budget is process-global (the write path has no
            // config handle), so it is pushed in before the first request can
            // be logged.
            db::set_log_payload_max_kb(config.log_payload_max_kb);
            db::set_log_interactions(config.log_interactions);
            // Same reason as the log budget: the MCP transports have no config
            // handle, so the timeout is pushed into `mcp` before the first
            // request can read it.
            mcp::set_request_timeout_secs(config.mcp_request_timeout_secs);

            // One observation feed shared by every session of this workspace:
            // the `file_actions` guard publishes into it, the
            // `session_activity` tool and the History panel read from it.
            let session_activity =
                std::sync::Arc::new(tools::session_activity::SessionActivityRegistry::default());

            app.manage(AppState {
                config: Mutex::new(config),
                config_path,
                instance,
                workspace_dir: Mutex::new(workspace_dir.clone()),
                db: Mutex::new(db),
                logger: Mutex::new(app_logger),
                mcp_servers_path: mcp_servers_path.clone(),
                agents_config_path,
                turns: turn::TurnRegistry::default(),
                evolution_maintenance: Mutex::new(None),
                turn_seq: AtomicU64::new(1),
                confirm: ConfirmState::default(),
                mcp_logs: std::sync::Arc::new(Mutex::new(Default::default())),
                mcp_cancelled_tests: std::sync::Arc::new(Mutex::new(Default::default())),
                mcp_schema_costs: std::sync::Arc::new(Mutex::new(Default::default())),
                mcp_children: std::sync::Arc::new(tokio::sync::Mutex::new(Default::default())),
                mcp_tool_cache: Default::default(),
                mcp_revision: AtomicU64::new(1),
                serve_processes: Default::default(),
                // The host keeps an `AppHandle` for its `plugin-*` events; the
                // bus and the instance pools start empty and are filled on
                // demand (first call / `plugin` action "start").
                plugins: plugins::PluginHost::new(Some(app.handle().clone())),
                file_locks: tools::file_locks::FileLockRegistry::with_activity(
                    session_activity.clone(),
                ),
                session_activity,
                background_tasks: Default::default(),
                session_memories: Mutex::new(tools::memory::load_session_memories(&workspace_dir)),
                prompt_shapes: Mutex::new(Default::default()),
                tool_guard: Default::default(),
                startup_maintenance: Mutex::new(Default::default()),
            });

            // Delayed "continue the task" timers, mirrored to
            // `<workspace>/.data/timers.json` so a pending wait survives an app
            // restart *and* stays with the workspace whose session it resumes.
            let sleep_lock = timer::SleepLock::new(app.handle().clone());
            app.manage(sleep_lock.clone());
            app.manage(timer::TimerRegistry::load(timers_path, sleep_lock));
            timer::restore_on_startup(app.handle());

            // Automatic backup loop: one tick a minute, a run when
            // `backup.auto_hours` says one is due. Only the primary instance
            // owns the schedule — a shadow window works on a private config.
            if app.state::<AppState>().instance.is_primary() {
                crate::backup::spawn_auto_backup_scheduler(app.handle().clone());
            }

            // A database inflated by an older build (full prompts in every log
            // row) is brought back to the budget once per launch, in the
            // background: rewrite the oversized rows, then `VACUUM`.
            db::startup_maintenance(app.handle().clone());

            // Window title: the active workspace, tagged when this is a shadow
            // window so two of them are distinguishable in the task bar.
            if let Some(win) = app.get_webview_window("main") {
                let title = app.state::<AppState>().instance.window_title(&workspace_dir);
                let _ = win.set_title(&title);
            }

            // Window backdrop: the glass level is a native, window-level effect
            // (DWM on Windows, an `NSVisualEffectView` sheet on macOS), so it is
            // applied once here and re-applied whenever Settings changes it.
            // `data-vibrancy` is written only when a backdrop really is in
            // effect — the opaque canvas then stays the fallback instead of a
            // transparent window over a raw desktop.
            if let Some(win) = app.get_webview_window("main") {
                let (level, dark) = {
                    let state = app.state::<AppState>();
                    let config = crate::util::lock_recover(&state.config);
                    (
                        config
                            .glass_effect
                            .clone()
                            .unwrap_or_else(|| "off".to_string()),
                        config.theme.as_deref() == Some("dark"),
                    )
                };
                if let Some(kind) = apply_window_backdrop(&win, &level, dark) {
                    let _ = win.eval(&format!(
                        "document.documentElement.dataset.vibrancy = '{kind}'"
                    ));
                }
            }

            // Right-click: WebView2's own menu is a browser surface — reload,
            // save the page, Inspect — and has no place in a shipped build.
            // Release only (see `platform/windows/context_menu.rs`); `tauri dev`
            // keeps it, because Inspect is the only way into a running page.
            if let Some(win) = app.get_webview_window("main") {
                crate::platform::disable_default_context_menu(&win);
            }

            // The macOS menu bar status item (the blinking rabbit: left click
            // focuses the window, right click starts a new conversation, the
            // badge counts running sessions). Primary instance only; no-op on
            // the other desktops.
            platform::setup_status_bar(app.handle());

            // Warmup: auto-start all enabled stdio MCP servers, then validate
            // every enabled server's `tools/list` once to fill the cross-turn
            // tool cache (see `mcp/cache.rs`) — later turns read the cache
            // instead of paying the handshake before their first request.
            {
                // Servers the assistant built live in the workspace roster
                // (`.data/mcp.conf`); fold any leftover ones out of the
                // app-data file before the merged roster is read.
                let managed = app.try_state::<AppState>();
                if let Some(state) = managed.as_deref() {
                    match mcp::migrate_self_built_servers(state) {
                        Ok(0) => {}
                        Ok(moved) => crate::util::lock_recover(&state.logger).log(
                            "INFO",
                            &format!(
                                "Moved {moved} self-built MCP server(s) into <workspace>/.data/mcp.conf"
                            ),
                        ),
                        Err(err) => crate::util::lock_recover(&state.logger).log(
                            "WARN",
                            &format!("Could not move self-built MCP servers into the workspace: {err}"),
                        ),
                    }
                }
                let servers = match managed.as_deref() {
                    Some(state) => mcp::load_effective_servers(state),
                    None => mcp::load_servers(&mcp_servers_path),
                };
                let enabled: Vec<_> = servers.iter().filter(|s| s.enabled).cloned().collect();
                if !enabled.is_empty() {
                    let app_handle = app.handle().clone();
                    tauri::async_runtime::spawn(async move {
                        if let Some(state) = app_handle.try_state::<AppState>() {
                            for server in enabled
                                .iter()
                                .filter(|s| matches!(s.transport, mcp::McpTransport::Stdio))
                            {
                                let _ = mcp::start_stdio_process(&state, server).await;
                            }
                            mcp::warm_tool_cache(&state).await;
                        }
                    });
                }
            }

            // Startup timing marker: everything synchronous in `setup` is done
            // (state, timers, window title, backdrop). What remains before the
            // UI is usable is the webview boot itself — measured from here by
            // the update check's `startup=` figure and the frontend's
            // `[startup]` console marks.
            if let Some(state) = app.try_state::<AppState>() {
                crate::util::lock_recover(&state.logger).log(
                    "INFO",
                    &format!("Startup: setup finished at {}ms", startup_elapsed_ms()),
                );
            }

            // The notification card window is created here instead of
            // `tauri.conf.json`, a few seconds after startup: its webview
            // (renderer process + the 355 KB card artwork + the shared
            // stylesheet) no longer competes with the main window's first
            // paint. A toast that fires earlier creates it on demand
            // (`show_notify_card`), so behaviour is unchanged — only the boot
            // cost moves off the critical path.
            let notify_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                let _ = tauri::async_runtime::spawn_blocking(move || {
                    if let Err(err) = notify::ensure_notify_window(&notify_handle) {
                        if let Some(state) = notify_handle.try_state::<AppState>() {
                            crate::util::lock_recover(&state.logger)
                                .log("WARN", &format!("Notify card prewarm failed: {err}"));
                        }
                    }
                })
                .await;
            });

            // Everything that can kill the process on the way up has run: from
            // here on a panic is a runtime bug and belongs in `crash.log` only.
            fatal::startup_finished();

            Ok(())
        })
        .on_window_event(|window, event| {
            match window.label() {
                // The main window closing means the app is exiting: tear down
                // every child tree (MCP servers, serve processes, CLI agents)
                // instead of only the MCP pool.
                "main" => {
                    if let tauri::WindowEvent::CloseRequested { .. } = event {
                        process_guard::kill_all();
                        // A shadow window merges its workspace history and deletes its
                        // temporary config; the primary releases its lock. Idempotent,
                        // because the exit hook below runs again on quits that never
                        // close a window.
                        if let Some(state) = window.app_handle().try_state::<AppState>() {
                            if let Some(warning) = state.instance.shutdown() {
                                crate::util::lock_recover(&state.logger)
                                    .log("WARN", &format!("Multi-instance: {warning}"));
                            }
                        }
                        // The runtime only exits the event loop once EVERY window is
                        // destroyed (`tauri-runtime-wry` fires `ExitRequested` on
                        // `windows.is_empty()`), and the hidden `notify` card window
                        // survives app-lifetime. So take the card down FIRST — it is
                        // the only window keeping the loop alive — and let the main
                        // window close normally: with both gone the runtime exits on
                        // its own and the `RunEvent::Exit` hook below runs, repeating
                        // the calls above (all idempotent).
                        let app = window.app_handle();
                        // A window beyond the main one and the card would keep the
                        // loop alive after this close (there is none today, but the
                        // cost of checking is one map scan). Only trust the natural
                        // exit when it holds; otherwise quit explicitly.
                        let has_other_window = app.webview_windows().keys().any(|label| {
                            let label = label.as_str();
                            label != "main" && label != notify::NOTIFY_WINDOW
                        });
                        // `destroy` bypasses the card's own `CloseRequested`
                        // interceptor, which exists to stop a stray close from
                        // tearing the window down mid-session.
                        if let Some(notify) = app.get_webview_window(notify::NOTIFY_WINDOW) {
                            let _ = notify.destroy();
                        }
                        if has_other_window {
                            app.exit(0);
                        }
                    }
                    // The card belongs to a background moment: the moment the
                    // user looks at the main window again, it is gone.
                    if let tauri::WindowEvent::Focused(true) = event {
                        notify::clear_notify_cards(window.app_handle());
                        // Back at the app: the rabbit smiles — on the status
                        // item too, which outlives the window.
                        crate::platform::tray_smile();
                    }
                }
                // The card window must survive app-lifetime: a close (Alt+F4,
                // a WM that cleans up hidden windows) hides it instead of
                // destroying it.
                notify::NOTIFY_WINDOW => {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
        ipc::plugins_config::get_plugin_manager_state,
        ipc::plugins_config::list_ipc_capabilities,
        ipc::plugins_config::get_plugin_config,
        ipc::plugins_config::get_plugin_page,
        ipc::plugins_config::call_plugin_page_tool,
        ipc::plugins_config::call_plugin_page_tool,
        ipc::plugins_config::save_plugin_config,
        ipc::plugins_config::reset_plugin_config,
            // App shell: folders, backups, PDF export, window/instance actions.
            ipc::app::app_open_data_dir,
            ipc::app::app_open_workspace_dir,
            ipc::app::app_open_workspace_tmp_dir,
            ipc::app::app_open_ws_data_dir,
            ipc::app::app_open_issue_page,
            ipc::app::app_open_agents_dir,
            ipc::app::app_open_markdown,
            ipc::app::app_export_backup,
            ipc::app::app_import_backup,
            ipc::app::backup_run_now,
            ipc::app::backup_list,
            ipc::app::backup_restore_remote,
            ipc::app::backup_test_connection,
            ipc::app::backup_auto_status,
            ipc::app::app_export_pdf,
            ipc::app::save_markdown_file,
            ipc::app::set_window_vibrancy,
            // Voice input bar (local SenseVoice engine, or OS dictation:
            // Windows Win+H / macOS startDictation:).
            ipc::voice_input::enter_voice_bar,
            ipc::voice_input::resize_voice_bar,
            ipc::voice_input::exit_voice_bar,
            ipc::voice_input::start_voice_dictation,
            ipc::voice_input::stop_voice_dictation,
            // Local ASR model: status + on-demand download (≈230 MB, official URLs).
            ipc::asr::asr_model_status,
            ipc::asr::asr_download_model,
            ipc::app::get_instance_info,
            ipc::app::is_debug_build,
            // Chat background photo (app-data `backgrounds/`).
            ipc::app::set_chat_background,
            ipc::app::use_default_chat_background,
            ipc::app::clear_chat_background,
            ipc::app::read_chat_background,
            // Notification card.
            ipc::notify::show_notify_card,
            ipc::notify::dismiss_notify_card,
            ipc::notify::hide_notify_card,
            ipc::notify::focus_main_from_notify,
            ipc::notify::notify_turn_action,
            ipc::notify::refresh_notify_backdrop,
            // Configuration and model catalogue.
            ipc::config::get_config,
            ipc::config::save_config,
            ipc::config::read_soul,
            ipc::config::save_soul,
            ipc::config::set_model_context_length,
            ipc::config::fetch_models,
            ipc::config::fetch_model_metadata,
            ipc::config::provider_adapter_ids,
            // Injection checks (Settings → Security).
            ipc::security::run_injection_probe,
            ipc::security::get_user_injection_report,
            // Chat turn: start/stop, injection, confirmations, todos, background.
            ipc::chat::chat_completion,
            ipc::chat::get_session_model,
            // Plan mode (per-conversation read-only planning).
            ipc::plan::get_session_plan_mode,
            ipc::plan::set_session_plan_mode,
            ipc::plan::get_plan,
            ipc::plan::plan_save_edit,
            // Research mode (per-conversation research + report file).
            ipc::research::get_session_research_mode,
            ipc::research::set_session_research_mode,
            ipc::research::get_research,
            ipc::chat::get_session_sub_workspace,
ipc::chat::get_session_embedded_roles,
            ipc::chat::stop_chat_completion,
            ipc::chat::request_turn_stop_summary,
            ipc::chat::list_active_turns,
            ipc::chat::list_session_activity,
            ipc::chat::get_turn_snapshot,
            ipc::chat::inject_user_message,
            ipc::chat::confirm_command,
            ipc::chat::todo_ask_reply,
            ipc::chat::get_pending_todo_ask,
            ipc::chat::get_pending_todo_asks,
            ipc::chat::get_pending_confirm,
            ipc::chat::get_pending_confirms,
            ipc::chat::get_active_todo_list,
            ipc::chat::list_background_tasks,
            ipc::chat::cancel_background_task,
            // Evolution maintenance.
            ipc::evolution::start_evolution_maintenance,
            ipc::evolution::stop_evolution_maintenance,
            ipc::evolution::get_evolution_maintenance_state,
            ipc::evolution::get_review_queue_count,
            // History / monitor database.
            ipc::history::save_history,
            ipc::history::list_history_sessions,
            ipc::history::load_session_messages,
            ipc::history::load_session_messages_page,
            ipc::history::load_row_reasoning,
            ipc::history::load_rows_reasoning,
            ipc::history::load_row_tool_calls,
            ipc::history::delete_history,
            ipc::history::delete_message,
            ipc::history::delete_messages_after,
            ipc::history::fork_session,
            ipc::history::list_session_meta,
            ipc::history::update_session_meta,
            ipc::history::clear_logs,
            ipc::history::compact_database,
            ipc::history::get_startup_maintenance_state,
            ipc::history::list_interactions,
            ipc::history::get_interaction,
            ipc::history::get_session_stats,
            // Skills.
            ipc::skills::list_skills,
            ipc::skills::save_skill,
            ipc::skills::delete_skill,
            ipc::skills::filter_existing_skills,
            ipc::skills::get_skills_status,
            ipc::skills::save_skills_status,
            ipc::skills::list_skill_usage,
            // Repository import (the Skills / Sub Agents panels' import page).
            ipc::import::list_import_catalog,
            ipc::import::import_catalog_items,
            // MCP servers.
            ipc::mcp::list_mcp_servers,
            ipc::mcp::save_mcp_server,
            ipc::mcp::delete_mcp_server,
            ipc::mcp::test_mcp_server,
            ipc::mcp::get_mcp_logs,
            ipc::mcp::clear_mcp_logs,
            ipc::mcp::get_mcp_schema_costs,
            ipc::mcp::mcp_start_stdio,
            ipc::mcp::mcp_stop_stdio,
            // Plugin system (manifest panel + instance diagnostics).
            ipc::plugins::list_plugins,
            ipc::plugins::get_plugin_diagnostics,
            ipc::plugins::reload_plugins,
            ipc::plugins::start_plugin,
            ipc::plugins::stop_plugin,
            ipc::plugins::save_plugin_manifest,
            ipc::plugins::save_plugin_ipc,
            ipc::plugins::delete_plugin,
            ipc::plugins::get_plugin_logs,
            ipc::plugins::clear_plugin_logs,
            ipc::plugins::get_plugin_bus_records,
            ipc::plugins::get_plugin_events,
            ipc::plugins::export_plugin_package,
            ipc::plugins::import_plugin_package,
            // Sub-agents and missions.
            ipc::agents::list_sub_agents,
            ipc::agents::list_agent_mentions,
            ipc::agents::refresh_agent_index,
            ipc::agents::save_sub_agent,
            ipc::agents::delete_sub_agent,
            ipc::agents::get_agent_orchestration,
            ipc::agents::save_agent_orchestration,
            ipc::agents::list_agent_missions,
            ipc::agents::list_mission_bus_messages,
            ipc::agents::get_agent_thread,
            ipc::agents::send_agent_chat,
            ipc::agents::publish_room_message,
            ipc::agents::probe_agent_cli,
            ipc::agents::probe_agent_cloud,
            // Tool-side panels: timers, serve processes, evolution memory.
            ipc::tools::list_timers,
            ipc::tools::cancel_timer,
            ipc::tools::snooze_timer,
            ipc::tools::get_sleep_lock_state,
            ipc::tools::list_serve_processes,
            ipc::tools::stop_serve_process,
            ipc::tools::list_evolution_memory,
            ipc::tools::read_evolution_entry,
            ipc::tools::list_archived_skills,
            // Workspace files, PDF mentions and workspace switching.
            ipc::workspace::list_workspace_files,
            ipc::workspace::list_workspace_dirs,
            ipc::workspace::create_workspace_folder,
            ipc::workspace::read_workspace_file_range,
            ipc::workspace::read_workspace_file_bytes,
            ipc::workspace::read_workspace_image,
            ipc::workspace::save_pasted_file,
            ipc::workspace::import_workspace_paths,
            ipc::workspace::convert_pdf_mention,
            ipc::workspace::convert_document_mention,
            ipc::workspace::convertible_extensions,
            ipc::workspace::get_workspace_dir,
            ipc::workspace::set_workspace_dir,
            ipc::workspace::workspace_history_entries,
            ipc::workspace::forget_workspace,
            // Git branch mark (workspace titlebar): HEAD, branch list, switch.
            ipc::workspace::workspace_git_head,
            ipc::workspace::workspace_git_branches,
            ipc::workspace::workspace_git_switch,
            // Update check and release assets.
            ipc::update::check_update,
            ipc::update::download_update,
            ipc::update::open_update_file,
            ipc::update::reveal_update_file,
            ipc::update::open_release_page,
            ipc::update::get_app_version,
            // Figures saved from the transcript.
            ipc::figures::save_figure,
            ipc::figures::save_figure_html,
            ipc::figures::app_open_figures_dir,
            // "Go there" cards: a `webbrowse` / `webfile` block the user clicks.
            ipc::open_target::open_web_target,
            ipc::open_target::open_workspace_target,
            ipc::open_target::stat_workspace_paths,
        ])
        .build(context)
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            // Normal quit path. `kill_all` is idempotent, so running it after
            // the window-close hook is harmless; it also covers tray/menu
            // quits that never emit `CloseRequested`.
            if let tauri::RunEvent::Exit = event {
                process_guard::kill_all();
                if let Some(state) = app_handle.try_state::<AppState>() {
                    // Interaction data is a debugging aid, not user data:
                    // backups leave it out and only the monitor reads it
                    // back. What goes is the log of a conversation that no
                    // longer has history; a conversation the user can reopen
                    // keeps its rows (and its monitor stats). The file rewrite
                    // is left to the next launch, so a quit never waits for a
                    // `VACUUM`.
                    match db::purge_orphaned_logs_at(&state.db_path()) {
                        Ok(purged) => {
                            if purged.removed_interactions > 0 || purged.removed_api_requests > 0 {
                                crate::util::lock_recover(&state.logger).log(
                                    "INFO",
                                    &format!(
                                        "Log purge: removed {} interaction(s) and {} API row(s) of deleted conversations, {:.2} MB to reclaim at the next launch",
                                        purged.removed_interactions,
                                        purged.removed_api_requests,
                                        purged.freed_bytes as f64 / 1_048_576.0
                                    ),
                                );
                            }
                        }
                        Err(e) => {
                            crate::util::lock_recover(&state.logger).log(
                                "WARN",
                                &format!("Log purge failed: {e}"),
                            );
                        }
                    }
                    // Fold this session's pages into the file on the way out: the
                    // next thing that looks at `chat.db` — a copy, a backup tool,
                    // a support request — should find a self-contained database
                    // instead of an empty first page and a sidecar holding
                    // everything. `try_lock`, because this is the quit path: a
                    // turn that is mid-write skips the checkpoint rather than
                    // holding the exit (`journal_size_limit` keeps the sidecar
                    // from growing without bound meanwhile).
                    if let Ok(db) = state.db.try_lock() {
                        match db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                            Ok((
                                row.get::<_, i64>(0)?,
                                row.get::<_, i64>(1)?,
                                row.get::<_, i64>(2)?,
                            ))
                        }) {
                            Ok((0, _, moved)) if moved > 0 => {
                                crate::util::lock_recover(&state.logger).log(
                                    "INFO",
                                    &format!(
                                        "WAL checkpoint: folded {moved} frame(s) into chat.db on quit"
                                    ),
                                );
                            }
                            Ok(_) => {}
                            Err(err) => crate::util::lock_recover(&state.logger).log(
                                "WARN",
                                &format!("WAL checkpoint on quit failed: {err}"),
                            ),
                        }
                    }
                    if let Some(warning) = state.instance.shutdown() {
                        crate::util::lock_recover(&state.logger)
                            .log("WARN", &format!("Multi-instance: {warning}"));
                    }
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An older `config.json` gets the turn-guard defaults, and absurd values
    /// are clamped instead of trusted.
    #[test]
    fn turn_guards_default_and_clamp() {
        let legacy: AppConfig = serde_json::from_str(
            r#"{
                "api_base_url": "https://api.openai.com/v1",
                "api_key": "sk-test",
                "model": "gpt-4o-mini"
            }"#,
        )
        .expect("a config without the new fields still parses");
        assert_eq!(
            legacy.main_agent_max_rounds,
            turn_guard::DEFAULT_MAIN_AGENT_MAX_ROUNDS
        );
        assert_eq!(
            legacy.main_agent_max_tool_calls,
            turn_guard::DEFAULT_MAIN_AGENT_MAX_TOOL_CALLS
        );
        assert_eq!(
            legacy.tool_failure_limit,
            turn_guard::DEFAULT_TOOL_FAILURE_LIMIT
        );

        let mut config = AppConfig::default();
        config.main_agent_max_rounds = u32::MAX;
        config.main_agent_max_tool_calls = 99_999;
        config.tool_failure_limit = 999;
        config.normalize_turn_limits();
        assert_eq!(
            config.main_agent_max_rounds,
            turn_guard::MAX_MAIN_AGENT_ROUNDS
        );
        assert_eq!(
            config.main_agent_max_tool_calls,
            turn_guard::MAX_MAIN_AGENT_TOOL_CALLS
        );
        assert_eq!(
            config.tool_failure_limit,
            turn_guard::MAX_TOOL_FAILURE_LIMIT
        );

        // `0` means "no limit" and must survive normalization.
        config.main_agent_max_rounds = 0;
        config.main_agent_max_tool_calls = 0;
        config.tool_failure_limit = 0;
        config.normalize_turn_limits();
        assert_eq!(config.main_agent_max_rounds, 0);
        assert_eq!(config.main_agent_max_tool_calls, 0);
        assert_eq!(config.tool_failure_limit, 0);
    }

    /// The workspace dropdown lists the workspaces that were really active:
    /// newest first, no duplicates (Windows paths differ only in case), capped.
    #[test]
    fn workspace_history_is_deduped_and_capped() {
        let mut config = AppConfig::default();

        config.remember_workspace("D:\\projects\\alpha");
        config.remember_workspace("D:\\projects\\beta");
        assert_eq!(
            config.workspace_history,
            vec!["D:\\projects\\beta", "D:\\projects\\alpha"]
        );

        // Re-activating an entry moves it to the front instead of duplicating
        // it, and the comparison ignores case.
        config.remember_workspace("d:\\PROJECTS\\alpha");
        assert_eq!(
            config.workspace_history,
            vec!["d:\\PROJECTS\\alpha", "D:\\projects\\beta"]
        );

        // Blank values (the "default workspace" form) are not history.
        config.remember_workspace("   ");
        assert_eq!(config.workspace_history.len(), 2);

        for index in 0..WORKSPACE_HISTORY_LIMIT + 5 {
            config.remember_workspace(&format!("C:\\tmp\\ws{index}"));
        }
        assert_eq!(config.workspace_history.len(), WORKSPACE_HISTORY_LIMIT);
        assert_eq!(
            config.workspace_history[0],
            format!("C:\\tmp\\ws{}", WORKSPACE_HISTORY_LIMIT + 4)
        );
    }

    /// The titlebar switcher marks the active row by comparing the recorded
    /// entry against the *resolved* workspace path.
    #[test]
    fn workspace_paths_compare_across_case_and_separators() {
        assert!(same_workspace_path(
            "D:\\projects\\alpha",
            "d:/projects/alpha"
        ));
        // A trailing separator is not a different workspace.
        assert!(same_workspace_path(
            "/home/leonard/acme/",
            "/home/leonard/acme"
        ));
        assert!(same_workspace_path(
            "  /home/leonard/acme  ",
            "/home/leonard/acme"
        ));
        assert!(!same_workspace_path(
            "/home/leonard/acme",
            "/home/leonard/acme2"
        ));
        assert!(!same_workspace_path("C:\\one", "C:\\two"));
    }

    /// Removing a row is case / separator insensitive, touches only that row,
    /// and is a no-op when the path is not recorded.
    #[test]
    fn forgetting_a_workspace_only_edits_the_list() {
        let mut history = vec![
            "D:\\projects\\beta".to_string(),
            "D:\\projects\\alpha".to_string(),
            "/home/leonard/acme".to_string(),
        ];

        assert!(forget_workspace_entry(&mut history, "d:/PROJECTS/alpha"));
        assert_eq!(history, vec!["D:\\projects\\beta", "/home/leonard/acme"]);

        // Already gone: no change, reported as such.
        assert!(!forget_workspace_entry(&mut history, "D:\\projects\\alpha"));
        assert_eq!(history.len(), 2);

        // A trailing separator / different case still matches the same row.
        assert!(forget_workspace_entry(&mut history, "/home/leonard/acme/"));
        assert_eq!(history, vec!["D:\\projects\\beta"]);
    }

}
