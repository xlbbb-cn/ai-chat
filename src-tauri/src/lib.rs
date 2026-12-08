use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::Instant;
#[cfg(target_os = "macos")]
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

pub mod agents;
mod background;
mod backup;
mod db;
mod doc_mentions;
mod env;
mod events;
mod executable;
mod evolution_maintenance;
mod experience;
mod fatal;
mod figures;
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
pub mod model_metadata;
mod notify;
mod open_target;
mod pdf_mentions;
mod plugins;
mod prompt;
mod process_guard;
mod security;
mod skills;
mod system_locale;
mod takeover;
mod topic;
mod tools;
mod turn;
mod update;

// The guard family lives under `turn::guard` (class-organized tree); the
// historical `crate::turn_guard` path stays valid for every caller.
pub(crate) use turn::guard as turn_guard;
mod util;
mod webview_menu;
mod workspace;
mod workspace_files;

use logger::{AppLogger, LoggerOutput};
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

const OPEN_APP_DATA_DIR_MENU_ID: &str = "open-app-data-dir";
const OPEN_WORKSPACE_DIR_MENU_ID: &str = "open-workspace-dir";
const SAVE_BACKUP_MENU_ID: &str = "save-backup";
const RESTORE_BACKUP_MENU_ID: &str = "restore-backup";
const MARKDOWN_EDIT_MENU_ID: &str = "markdown-edit";
const OPEN_ISSUE_MENU_ID: &str = "open-issue";
/// Where "Report an issue..." sends the user. Fixed on purpose — see
/// `open_issue_page`.
const ISSUE_URL: &str = "https://github.com/xlbbb-cn/ai-chat/issues/new";


/// Tool ids that no longer exist in the tool set.
///
/// They can still linger in a persisted `selected_tools` (the knowledge graph
/// tool was removed, its client now lives in the standalone `knowledge-graph`
/// crate at `src/utils/knowledge_graph`; `run_cmd` was merged into
/// `run_shell`). Dropping them on load / save / read keeps the prompt, the
/// dispatcher and the Tools panel free of phantom tools.
pub const RETIRED_TOOL_IDS: [&str; 2] = ["knowledge_graph", "run_cmd"];

/// Tool ids that moved into another tool.
///
/// A selection carrying the old id follows it instead of losing the capability
/// (`run_cmd` was merged into `run_shell`, so a config that only ever had
/// `run_cmd` keeps the ability to run something), and is de-duplicated after.
pub const TOOL_ID_MIGRATIONS: [(&str, &str); 1] = [("run_cmd", "run_shell")];

/// Tools that self-evolution mode always keeps enabled.
///
/// The assistant must be able to edit its own skills (`file_actions`) and to
/// remember what it learned (`memory`). While the mode is on they cannot be
/// switched off — not from the Tools panel and not by hand-editing `config.json`.
pub const SELF_EVOLUTION_REQUIRED_TOOLS: [&str; 2] = ["file_actions", "memory"];

/// How many workspaces `AppConfig::workspace_history` keeps.
///
/// The Settings dropdown is a shortcut, not an archive: ten entries cover the
/// handful of projects one usually moves between without becoming a list
/// nobody scans.
pub const WORKSPACE_HISTORY_LIMIT: usize = 10;

/// Default number of tool calls of one round that run at the same time.
///
/// Four is enough to overlap the common batch (a handful of file reads, one
/// search, one build or MCP round trip) without turning a round into a fan-out
/// that saturates the machine or the provider's rate limit.
pub const DEFAULT_MAX_PARALLEL_TOOLS: u32 = 4;

/// Hard ceiling for `AppConfig::max_parallel_tools`.
pub const MAX_PARALLEL_TOOLS: u32 = 8;

fn default_max_parallel_tools() -> u32 {
    DEFAULT_MAX_PARALLEL_TOOLS
}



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
    let dir = app
        .state::<AppState>()
        .workspace_dir
        .lock()
        .unwrap()
        .clone();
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
            app.state::<AppState>()
                .logger
                .lock()
                .unwrap()
                .log("ERROR", &msg);
            crate::events::emit(&app, events::MARKDOWN_EDIT_ERROR, msg);
        }
    }
}

/// Restore a backup archive and log failures without interrupting the caller.
fn import_backup_archive(app: &AppHandle, backup_path: &Path) {
    if let Err(err) = backup::import_backup(app, backup_path) {
        app.state::<AppState>()
            .logger
            .lock()
            .unwrap()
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
/// It holds the PDF conversion cache (expires on its own) and the composer
/// pastes (24 h). Sub-agent deliverables live in `.data/deliver` instead.
pub(crate) fn app_open_workspace_tmp_dir(app: AppHandle) -> Result<(), String> {
    let workspace = app
        .state::<AppState>()
        .workspace_dir
        .lock()
        .unwrap()
        .clone();
    let dir = workspace::tmp_root(&workspace);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|e| e.to_string())
}

/// Open `<workspace>/.data/` — the root of every session's deliverables.
pub(crate) fn app_open_ws_data_dir(app: AppHandle) -> Result<(), String> {
    let workspace = app
        .state::<AppState>()
        .workspace_dir
        .lock()
        .unwrap()
        .clone();
    let dir = workspace::data_root(&workspace);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|e| e.to_string())
}

/// Open `<workspace>/.data/deliver/<session-id>` — one chat's deliverables.
///
/// The session id is validated by `workspace::session_deliver_root`, so the
/// command cannot be pointed at an arbitrary directory.
pub(crate) fn app_open_session_deliver_dir(app: AppHandle, session_id: String) -> Result<(), String> {
    let workspace = app
        .state::<AppState>()
        .workspace_dir
        .lock()
        .unwrap()
        .clone();
    let dir = workspace::session_deliver_root(&workspace, &session_id)?;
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
        state.logger.lock().unwrap().log(
            "WARN",
            &format!(
                "Failed to create workspace data directory '{}': {err}",
                workspace::data_root(workspace_dir).display()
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
    let retention_days = state.config.lock().unwrap().log_retention_days as i64;
    match db::prune_old_logs(&db, retention_days) {
        Ok(0) => {}
        Ok(removed) => state.logger.lock().unwrap().log(
            "INFO",
            &format!("Log retention: removed {removed} rows older than {retention_days} days"),
        ),
        Err(err) => state
            .logger
            .lock()
            .unwrap()
            .log("WARN", &format!("Log retention failed: {err}")),
    }
    // Same repair as at startup: a database written by an older build (or
    // edited by hand) can hold log rows of sessions that no longer exist.
    match db::prune_orphan_session_rows(&db, db::ORPHAN_ROW_MIN_AGE_MINUTES) {
        Ok(0) => {}
        Ok(removed) => state.logger.lock().unwrap().log(
            "INFO",
            &format!("Removed {removed} row(s) of deleted sessions from the log tables"),
        ),
        Err(err) => state
            .logger
            .lock()
            .unwrap()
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
        let mut current = state.config.lock().unwrap();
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
        previous_failure_limit != state.config.lock().unwrap().tool_failure_limit;
    if failure_limit_changed {
        state.tool_guard.reset_all();
        state
            .logger
            .lock()
            .unwrap()
            .log("INFO", "Tool failure guard reset (limit changed)");
    }

    fs::create_dir_all(&new_workspace_path).ok();
    // Note: `<workspace>/.data/skills` is NOT created eagerly. Skills are
    // discovered by scanning; a missing folder simply yields no workspace
    // skills until the Skills panel (or self-evolution) creates one.
    let previous_workspace_path = std::mem::replace(
        &mut *state.workspace_dir.lock().unwrap(),
        new_workspace_path.clone(),
    );

    // A silent maintenance pass belongs to the workspace (and to the mode) it
    // started in. A switch or turning self-evolution off cancels it, so it can
    // never keep writing into a workspace the user just left.
    if previous_workspace_path != new_workspace_path
        || !state.config.lock().unwrap().self_evolution_mode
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
            }
        });

        reopen_workspace_db(state, &new_workspace_path)?;

        // Timers resume a chat session that lives in this workspace's
        // database, so the registry moves with the workspace: the current set
        // is flushed back to the old file (it re-arms when that workspace is
        // opened again) and the new file's set is armed here.
        timer::rebase_workspace(app, workspace::timers_path(&new_workspace_path));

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

    let mut logger = state.logger.lock().unwrap();
    logger.set_output(logger_output);
    logger.log("INFO", "Configuration updated");

    Ok(())
}

// ─── App State ───────────────────────────────────────────────────────────────

/// One extra HTTP header sent with every upstream model request.
///
/// Header names are case-insensitive; the value is forwarded verbatim (after
/// validation in `llm_complete::apply_request_headers`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RequestHeader {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelSettings {
    #[serde(default)]
    pub temperature: Option<f64>,
    #[serde(default)]
    pub top_p: Option<f64>,
    #[serde(default)]
    pub reasoning_effort: String,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    #[serde(default)]
    pub max_complete_tokens: Option<u32>,
}

impl Default for ModelSettings {
    fn default() -> Self {
        Self {
            temperature: None,
            top_p: None,
            reasoning_effort: String::new(),
            max_tokens: None,
            max_complete_tokens: None,
        }
    }
}

/// The human-tone layer ("voice"): a short block of style rules appended to the
/// end of the system prompt, plus the transcript-side typing cadence.
///
/// It changes *how* the assistant says something, never *what* is true: the
/// block itself carries the exception for code, commands and risky operations.
/// Rendered from config only, so the system prompt stays byte-identical
/// between turns (prompt-cache friendly); `enabled = false` pushes nothing at
/// all, which keeps a turn byte-identical to a build without the feature.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceConfig {
    #[serde(default = "update::default_true")]
    pub enabled: bool,
    /// How much warmth the rules allow: `restrained`, `natural` (default) or
    /// `warm`. Stored as a string so an old config cannot fail to parse; an
    /// unknown value renders the `natural` tier.
    #[serde(default)]
    pub intensity: String,
    /// Current mood preset: `calm`, `warm`, `cheerful`, `low`, `focused`.
    /// Empty or unknown = no mood line at all.
    #[serde(default)]
    pub mood: String,
    /// Open the conversation unprompted once the chat has gone quiet — an
    /// unfinished plan, a long silence, a late hour. Read only while `enabled`
    /// is on; the timing rules (quiet hours, daily budget, decay after two
    /// ignored lines) live in `src/initiative.ts` because they are decisions
    /// about the screen, not about the prompt.
    #[serde(default = "update::default_true")]
    pub proactive: bool,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            intensity: "natural".into(),
            mood: String::new(),
            proactive: true,
        }
    }
}

impl VoiceConfig {
    /// The tier index the prompt renderer understands: `0` restrained,
    /// `1` natural, `2` warm.
    pub fn tier(&self) -> u8 {
        match self.intensity.trim().to_ascii_lowercase().as_str() {
            "restrained" => 0,
            "warm" => 2,
            _ => 1,
        }
    }

    /// Drop values this build does not implement, so a hand-edited config or a
    /// restored backup cannot render a tier / mood the prompt has no words for.
    fn normalize(&mut self) {
        let intensity = self.intensity.trim().to_ascii_lowercase();
        self.intensity = match intensity.as_str() {
            "restrained" | "natural" | "warm" => intensity,
            _ => "natural".into(),
        };
        let mood = self.mood.trim().to_ascii_lowercase();
        self.mood = match mood.as_str() {
            "calm" | "warm" | "cheerful" | "low" | "focused" => mood,
            _ => String::new(),
        };
    }
}

/// Injection checks (Settings → Security).
///
/// The probe itself (an endpoint that silently rewrites the prompt) is a
/// manual button; this struct only configures the passive per-request
/// accounting that runs while a conversation is live.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityConfig {
    /// Count the user-role characters of every request and compare the
    /// provider's reported prompt tokens against the local estimate. Off means
    /// the three accounting columns stay NULL and the report has no rows.
    #[serde(default = "update::default_true")]
    pub user_injection_check: bool,
    /// Tokens a round may exceed the local prompt estimate before the round is
    /// reported as carrying content this app never sent. Clamped where it is
    /// read, so a hand-edited `config.json` cannot make every round fail.
    #[serde(default = "default_user_injection_threshold")]
    pub user_injection_threshold: u32,
}

fn default_user_injection_threshold() -> u32 {
    // Above the noise of a different tokenizer: cl100k and a provider's own
    // vocabulary drift by a few percent on one round, and 128 tokens was too
    // tight once a Chinese round was compared across turns.
    256
}

impl Default for SecurityConfig {
    fn default() -> Self {
        Self {
            user_injection_check: true,
            user_injection_threshold: default_user_injection_threshold(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub api_base_url: String,
    pub api_key: String,
    pub model: String,
    #[serde(default)]
    pub model_catalog: Vec<String>,
    #[serde(default)]
    pub model_settings: ModelSettings,
    /// DS-Format (DeepSeek format): pass `reasoning_content` back on assistant
    /// messages as DeepSeek-family thinking models require. DeepSeek-family
    /// models always get it (see `ds_format_for`); the switch only forces it
    /// for other providers.
    #[serde(default)]
    pub ds_format: bool,
    /// Per-request correlation: the chat session id is forwarded under this
    /// name on every upstream request. Blank/absent → `x-conversation-id`.
    #[serde(default)]
    pub conversation_id_header: Option<String>,
    /// Extra HTTP headers attached to every upstream model request (chat,
    /// sub-agents, model listing) — e.g. gateway routing or auth headers.
    #[serde(default)]
    pub custom_headers: Vec<RequestHeader>,
    /// Per-model context window (tokens). Auto-filled from `/models` when the
    /// provider reports one; otherwise set manually in Settings as a fallback.
    #[serde(default)]
    pub model_context_lengths: HashMap<String, u32>,
    /// Per-model capabilities (tools / reasoning / vision / files …) learned
    /// from the public llm-metadata catalogue when the model list was
    /// refreshed. Keyed by the remote model id; `model_name` inside the value
    /// is the catalogue entry it was matched to. Informational only — never
    /// sent upstream.
    #[serde(default)]
    pub model_metadata: HashMap<String, model_metadata::ModelMetadata>,
    /// Per-model reasoning effort ("thinking depth") picked in the chat
    /// toolbar. Keyed by the model id the request is sent with; the value is
    /// forwarded as `reasoning_effort` and must be one of `minimal`, `low`,
    /// `medium`, `high`. Absent/empty = let the provider decide; falls back to
    /// `model_settings.reasoning_effort`.
    #[serde(default)]
    pub model_reasoning_effort: HashMap<String, String>,
    #[serde(default)]
    pub system_message: String,
    /// Human-tone layer ("voice", Settings → System). Appended to the END of
    /// the system prompt: it renders from config only, so the byte-identical
    /// prefix every turn needs survives, and instructions closest to the
    /// conversation carry the most weight.
    #[serde(default)]
    pub voice: VoiceConfig,
    #[serde(default)]
    pub selected_tools: Vec<String>,
    #[serde(default)]
    pub self_evolution_mode: bool,
    /// Plugin system: the built-in `plugin` tool plus one `plugin_<id>_<tool>`
    /// function per manifest-declared plugin tool. Off by default — plugins are
    /// workspace code the user opted into (`.data/plugins/<id>/`). While it is
    /// on, `effective_tools` keeps `plugin` selected, so a stale config cannot
    /// leave the system half-on.
    #[serde(default)]
    pub plugins_enabled: bool,
    /// Allow the model to run `run_shell` / `file_actions search`
    /// as background tasks (`run_in_background: true`). The turn stays open
    /// until a started task delivers its result or is cancelled.
    #[serde(default = "update::default_true")]
    pub background_tools: bool,
    /// Compress every image on its way into the upstream request (Settings →
    /// Advanced, on by default) — see [`image_compress`]. An attached photo or
    /// screenshot is downscaled to `image_compression_max_dimension` and
    /// re-encoded at `image_compression_quality` at the single streaming choke
    /// point, so the stored message keeps the original bytes and only the
    /// request payload is smaller. Off sends the base64 payload untouched.
    #[serde(default = "update::default_true")]
    pub image_compression_enabled: bool,
    /// JPEG quality used for the re-encode, 40–95 (clamped where it is read).
    /// 88 is the default: indistinguishable from the source at 100% zoom while
    /// the file is a fraction of it; below ~75 text in screenshots smears.
    #[serde(default = "image_compress::default_quality")]
    pub image_compression_quality: u8,
    /// Longest edge, in pixels, an image is downscaled to, 320–4096 (clamped
    /// where it is read). 1600 is what a vision encoder can still use; a larger
    /// value only pays for base64 that gets resampled away upstream.
    #[serde(default = "image_compress::default_max_dimension")]
    pub image_compression_max_dimension: u32,
    /// Draw figures — `mermaid` first as the cheap option, then `flow` /
    /// `svg` / `carve` / `html-fig`, plus the `webbrowse` / `webfile` cards
    /// (Settings → Advanced, on by default). Off injects no drawing block at
    /// all, so the model is not asked to draw and the rasterise-and-save path
    /// stays unused; the transcript still renders a `mermaid` fence the user
    /// pastes itself.
    #[serde(default = "update::default_true")]
    pub enhanced_figures: bool,
    /// Lock the model of a conversation once it has started (Settings →
    /// Advanced, off by default). A mid-session switch is the one model change
    /// the provider prefix cache cannot absorb — the new model starts with a
    /// cold prefill of the whole transcript (measured here: 11 switches cost
    /// 1.15M uncached tokens in 14 days). With this on the composer's picker
    /// greys out after the first request, so the model is changed in Settings
    /// (for new conversations) or by starting a new chat, and `chat_completion`
    /// refuses a turn that still arrives with another model. With it off a
    /// switch is honoured, but only together with a history compression, so the
    /// new model starts from a summary instead of the raw transcript
    /// (see `llm_complete::engine`).
    #[serde(default)]
    pub pin_model: bool,
    /// Prefix the newest user message with a ≤200-character, confidence-ranked
    /// hint of the memories matching it (Settings → Advanced, on by default).
    /// The hint is request-only: it never enters the stored history, and off
    /// means the model relies on `memory search` alone.
    #[serde(default = "update::default_true")]
    pub memory_hint: bool,
    /// Upper bound on model requests in one chat turn (`0` = unlimited; values
    /// above `turn_guard::MAX_MAIN_AGENT_ROUNDS` are clamped). A ReAct turn is
    /// driven by the model, so without a cap a tool loop could run forever;
    /// when the budget is spent the turn sends one last request *without*
    /// tools, so the assistant has to summarise what it already has.
    #[serde(default = "turn_guard::default_main_agent_max_rounds")]
    pub main_agent_max_rounds: u32,
    /// Upper bound on tool calls executed in one chat turn (`0` = unlimited).
    /// Calls beyond it are answered with a notice instead of running, which
    /// keeps every `tool_call_id` answered.
    #[serde(default = "turn_guard::default_main_agent_max_tool_calls")]
    pub main_agent_max_tool_calls: u32,
    /// Disable a tool for the rest of the session after this many consecutive
    /// failures (`0` = never disable). A successful call resets the count.
    #[serde(default = "turn_guard::default_tool_failure_limit")]
    pub tool_failure_limit: u32,
    /// Run independent tool calls of one assistant round at the same time
    /// (Settings → Run, on by default). Off means every round
    /// executes strictly in `tool_calls` order, exactly as before batching
    /// existed.
    #[serde(default = "update::default_true")]
    pub parallel_tools: bool,
    /// How many calls of one round may run at once (`parallel_tools` only).
    /// `1` is the same as turning the switch off; the value is clamped to
    /// `MAX_PARALLEL_TOOLS`.
    #[serde(default = "default_max_parallel_tools")]
    pub max_parallel_tools: u32,
    /// How many conversations may run a turn at the same time in one window
    /// (`0` = unlimited; values above `turn_registry::MAX_CONCURRENT_TURNS`
    /// are clamped). A new chat while a reply streams keeps the old turn
    /// running in the background; this limit bounds the parallel API / tool
    /// load. Settings → Advanced.
    #[serde(default = "turn::default_max_concurrent_turns")]
    pub max_concurrent_turns: u32,
    #[serde(default)]
    pub workspace_dir: Option<String>,
    /// Workspaces that were actually activated, newest first (capped at
    /// `WORKSPACE_HISTORY_LIMIT`). Recorded by `apply_config`, so every route
    /// that switches the workspace (Settings save, titlebar switch, backup
    /// restore) feeds the same list; the titlebar indicator offers it as a menu.
    #[serde(default)]
    pub workspace_history: Vec<String>,
    #[serde(default)]
    pub logger_output: LoggerOutput,
    #[serde(default)]
    pub auto_accept_confirm_kinds: Vec<String>,
    #[serde(default)]
    pub theme: Option<String>,
    /// Colour scheme layered on top of the light / dark theme
    /// (`default`, `cream`, `macaron`). Persisted like `theme`; the backend
    /// never interprets the value — the frontend turns it into `data-palette`.
    #[serde(default)]
    pub palette: Option<String>,
    /// Frosted-glass level (`off`, `subtle`, `standard`, `strong`). Persisted
    /// like `palette`; the backend never interprets the value — the frontend
    /// turns it into `data-glass`, which selects the `--glass-*` token block
    /// in App.css. Missing means `standard` (the design's own blur).
    #[serde(default)]
    pub glass_effect: Option<String>,
    /// Chat transcript background photo, as an app-data-relative path
    /// (`backgrounds/chat-background-<id>.<ext>`). `None` = the plain canvas.
    /// Persisted like `palette`; the backend only copies / reads / deletes the
    /// file (`background.rs`), the frontend turns its bytes into the
    /// `--chat-bg-photo` token.
    #[serde(default)]
    pub chat_background: Option<String>,
    /// UI language (`en`, `zh-CN`, `zh-TW`). Persisted so the frontend restores
    /// it on startup; the backend never interprets the value.
    #[serde(default)]
    pub language: Option<String>,
    /// Check the GitHub Releases API for a newer version when the app starts.
    #[serde(default = "update::default_true")]
    pub check_updates_on_startup: bool,
    /// Log retention window in days for the request / interaction log tables
    /// (`api_requests`, `interaction_log`). Older rows are dropped at startup
    /// and when the monitor compacts the database. `0` keeps logs forever.
    /// Chat history is never pruned.
    #[serde(default = "db::default_log_retention_days")]
    pub log_retention_days: u32,
    /// How long the *text* of a log row is kept, in days. Past this window the
    /// row stays — type, actor, tool name, duration, timestamp and the real
    /// size + fingerprint in `metadata` — and only `input_data` / `output_data`
    /// are dropped, so the Monitor's counts, token totals and tool ranking stay
    /// exact while the bytes go early. Must be shorter than
    /// `log_retention_days` to have any effect; `0` keeps the text for as long
    /// as the row lives.
    #[serde(default = "db::default_log_payload_retention_days")]
    pub log_payload_retention_days: u32,
    /// Per-payload budget (KiB) for one row of the log tables: the head and the
    /// tail of `input_data` / `output_data` are kept, the middle is cut and
    /// marked, and the payload's real size + fingerprint move into the row's
    /// metadata.
    ///
    #[serde(default = "db::default_log_payload_max_kb")]
    pub log_payload_max_kb: u32,
    /// Record API rounds, tool output and MCP traffic into `interaction_log`.
    ///
    /// Off by default: one row keeps the whole prompt of the round, which is what
    /// inflates `chat.db`, and only the interaction monitor reads it back. Session
    /// history and the `api_requests` row of each round (response text + usage) keep
    /// being written either way, so this switch narrows what is stored rather than
    /// blanking the turn's own data.
    #[serde(default = "db::default_log_interactions")]
    pub log_interactions: bool,
    /// Rewrite the database file (`VACUUM`) after a chat session is deleted,
    /// so the rows just removed hand their disk space back right away instead
    /// of at the next "Compact DB".
    ///
    /// Off by default: deleting rows never shrinks the file, but the rewrite
    /// takes seconds on a multi-gigabyte database and temporarily needs free
    /// disk space equal to its size.
    #[serde(default)]
    pub vacuum_after_session_delete: bool,
    /// Also consider releases flagged as pre-release in the update check.
    #[serde(default)]
    pub include_prerelease_updates: bool,
    /// Keep a single running instance: launching the app again focuses the
    /// window that is already open instead of starting a second process.
    ///
    /// The plugin that enforces this is registered before the Tauri builder
    /// exists (it must run first), so this value is read straight from
    /// `config.json` at process start and a change applies on the next launch.
    #[serde(default = "update::default_true")]
    pub single_instance: bool,
    /// Show a desktop notification card when a chat turn settles (done or
    /// failed) while the window is minimized or not focused, and play the two
    /// bundled sound cues alongside it (Settings → Run, "Allow
    /// notifications"). The card is the app's own `notify` window (see
    /// `notify.rs`), never an OS toast, so it follows the app's glass look.
    #[serde(default = "update::default_true")]
    pub notify_when_hidden: bool,
    /// Passive injection accounting (Settings → Security). Older configs carry
    /// no `security` object and get the defaults: on, 256 tokens.
    #[serde(default)]
    pub security: SecurityConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            api_base_url: "https://api.openai.com/v1".into(),
            api_key: String::new(),
            model: "gpt-4o-mini".into(),
            model_catalog: vec!["gpt-4o-mini".to_string()],
            model_settings: ModelSettings::default(),
            ds_format: false,
            conversation_id_header: None,
            custom_headers: vec![],
            model_context_lengths: HashMap::new(),
            model_metadata: HashMap::new(),
            model_reasoning_effort: HashMap::new(),
            system_message: String::new(),
            voice: VoiceConfig::default(),
            selected_tools: vec![],
            self_evolution_mode: false,
            plugins_enabled: false,
            background_tools: true,
            image_compression_enabled: true,
            image_compression_quality: image_compress::default_quality(),
            image_compression_max_dimension: image_compress::default_max_dimension(),
            enhanced_figures: true,
            pin_model: false,
            memory_hint: true,
            main_agent_max_rounds: turn_guard::DEFAULT_MAIN_AGENT_MAX_ROUNDS,
            main_agent_max_tool_calls: turn_guard::DEFAULT_MAIN_AGENT_MAX_TOOL_CALLS,
            tool_failure_limit: turn_guard::DEFAULT_TOOL_FAILURE_LIMIT,
            parallel_tools: true,
            max_parallel_tools: DEFAULT_MAX_PARALLEL_TOOLS,
            max_concurrent_turns: turn::DEFAULT_MAX_CONCURRENT_TURNS,
            workspace_dir: None,
            workspace_history: vec![],
            logger_output: LoggerOutput::default(),
            auto_accept_confirm_kinds: vec![],
            theme: None,
            palette: None,
            glass_effect: None,
            chat_background: None,
            language: None,
            check_updates_on_startup: true,
            include_prerelease_updates: false,
            log_retention_days: db::default_log_retention_days(),
            log_payload_retention_days: db::default_log_payload_retention_days(),
            log_payload_max_kb: db::default_log_payload_max_kb(),
            log_interactions: db::default_log_interactions(),
            vacuum_after_session_delete: false,
            single_instance: true,
            notify_when_hidden: true,
            security: SecurityConfig::default(),
        }
    }
}

impl AppConfig {
    /// Drop tool ids that were removed from the tool set.
    ///
    /// Called on every config write, on startup and whenever the config is
    /// handed to the UI, so a hand-edited or stale `config.json` cannot keep a
    /// retired tool selected.
    fn strip_retired_tools(&mut self) {
        self.migrate_tool_ids();
        self.selected_tools
            .retain(|tool| !RETIRED_TOOL_IDS.contains(&tool.as_str()));
    }

    /// Follow a tool id that moved into another tool, then de-duplicate.
    ///
    /// `run_cmd` was merged into `run_shell`. Dropping the old id outright
    /// would take execution away from a selection that only ever carried
    /// `run_cmd`, so the id is rewritten to its new home instead.
    fn migrate_tool_ids(&mut self) {
        for tool in self.selected_tools.iter_mut() {
            if let Some((_, to)) = TOOL_ID_MIGRATIONS.iter().find(|(from, _)| *from == tool.as_str())
            {
                *tool = (*to).to_string();
            }
        }
        let mut seen: Vec<String> = Vec::with_capacity(self.selected_tools.len());
        self.selected_tools.retain(|tool| {
            if seen.contains(tool) {
                return false;
            }
            seen.push(tool.clone());
            true
        });
    }

    /// Force the self-evolution tools into the persisted selection.
    ///
    /// Called on every config write and on startup, so the invariant holds
    /// even when the config was edited outside the app.
    fn enforce_self_evolution_tools(&mut self) {
        if !self.self_evolution_mode {
            return;
        }
        for required in SELF_EVOLUTION_REQUIRED_TOOLS {
            if !self.selected_tools.iter().any(|tool| tool == required) {
                self.selected_tools.push(required.to_string());
            }
        }
    }

    /// Clamp the turn guards to their hard ceilings.
    ///
    /// Called on every config write (and on startup), so neither a hand-edited
    /// `config.json` nor an imported backup can set a number the loops would
    /// still have to iterate towards.
    fn normalize_turn_limits(&mut self) {
        self.main_agent_max_rounds = self
            .main_agent_max_rounds
            .min(turn_guard::MAX_MAIN_AGENT_ROUNDS);
        self.main_agent_max_tool_calls = self
            .main_agent_max_tool_calls
            .min(turn_guard::MAX_MAIN_AGENT_TOOL_CALLS);
        self.tool_failure_limit = self.tool_failure_limit.min(turn_guard::MAX_TOOL_FAILURE_LIMIT);
        self.max_parallel_tools = self.max_parallel_tools.clamp(1, MAX_PARALLEL_TOOLS);
        self.max_concurrent_turns = self
            .max_concurrent_turns
            .min(turn::MAX_CONCURRENT_TURNS);
    }

    /// Clamp the image-compression knobs to the range the UI exposes.
    ///
    /// The reader clamps too (`image_compress::Settings::normalized`), so a
    /// hand-edited `config.json` is harmless either way; this keeps the value
    /// the Settings panel shows identical to the one the requests use.
    fn normalize_image_compression(&mut self) {
        self.image_compression_quality = self
            .image_compression_quality
            .clamp(image_compress::MIN_QUALITY, image_compress::MAX_QUALITY);
        self.image_compression_max_dimension = self.image_compression_max_dimension.clamp(
            image_compress::MIN_MAX_DIMENSION,
            image_compress::MAX_MAX_DIMENSION,
        );
    }

    /// Drop a palette this build no longer ships.
    ///
    /// `sakura` was removed from the design system; an old `config.json` or a
    /// backup restored from an earlier version still carries it. Mapping it to
    /// `None` (the default scheme) means the UI never paints an attribute no
    /// token block defines, and the next save writes the cleaned value back.
    fn normalize_removed_palette(&mut self) {
        if self.palette.as_deref() == Some("sakura") {
            self.palette = None;
        }
    }

    /// Record `path` as the most recent workspace.
    ///
    /// Called on every config write and once at startup (for the workspace we
    /// just opened), so the list holds the workspaces that were really active
    /// rather than the ones somebody typed in a form.
    /// Windows paths compare case-insensitively, so entries are deduplicated
    /// on the lowercased form while keeping the caller's spelling.
    ///
    /// Returns whether the list changed, so a caller that persists afterwards
    /// can skip a pointless write.
    ///
    /// `pub(crate)` because the multi-instance exit path (`instance.rs`) merges
    /// a shadow window's history back into this list.
    pub(crate) fn remember_workspace(&mut self, path: &str) -> bool {
        let path = path.trim();
        if path.is_empty() {
            return false;
        }
        let key = path.to_lowercase();
        let already_newest = self
            .workspace_history
            .first()
            .map(|entry| entry.trim().to_lowercase() == key)
            .unwrap_or(false);
        if already_newest {
            return false;
        }
        self.workspace_history
            .retain(|entry| entry.trim().to_lowercase() != key);
        self.workspace_history.insert(0, path.to_string());
        self.workspace_history.truncate(WORKSPACE_HISTORY_LIMIT);
        true
    }

    /// The tool ids actually offered to the model.
    ///
    /// Self-evolution mode forces `file_actions` and `memory` on here, so a
    /// hand-edited config or a stale in-memory selection can never take them
    /// away from the assistant.
    pub fn effective_tools(&self) -> Vec<String> {
        let mut tools: Vec<String> = Vec::with_capacity(self.selected_tools.len() + 2);
        for tool in &self.selected_tools {
            // A moved id follows its new tool (`run_cmd` → `run_shell`).
            let tool = TOOL_ID_MIGRATIONS
                .iter()
                .find(|(from, _)| *from == tool.as_str())
                .map(|(_, to)| *to)
                .unwrap_or(tool.as_str());
            // … and an id with no successor is simply dropped.
            if RETIRED_TOOL_IDS.contains(&tool) {
                continue;
            }
            if !tools.iter().any(|existing| existing == tool) {
                tools.push(tool.to_string());
            }
        }
        if self.self_evolution_mode {
            for required in SELF_EVOLUTION_REQUIRED_TOOLS {
                if !tools.iter().any(|existing| existing == required) {
                    tools.push(required.to_string());
                }
            }
        }
        // The plugin system is one switch: the owning tool must be in the
        // payload whenever the mode is on, exactly like the self-evolution
        // tools, or the per-plugin functions would be advertised next to a
        // `plugin` control tool that cannot be called.
        if self.plugins_enabled && !tools.iter().any(|existing| existing == "plugin") {
            tools.push("plugin".to_string());
        }
        tools
    }

    /// Effective DS-Format state for a request against `model`.
    ///
    /// The manual switch covers every provider, but DeepSeek-family models
    /// always get the normalization: their thinking mode rejects assistant
    /// messages that do not carry `reasoning_content`, so asking the user to
    /// flip a switch per model is a needless failure mode. The catalogue
    /// vendor is checked as well, for gateways that expose a DeepSeek model
    /// under a renamed id.
    pub fn ds_format_for(&self, model: &str) -> bool {
        self.ds_format
            || llm_complete::is_deepseek_model(model)
            || self
                .model_metadata
                .get(model)
                .map(|meta| meta.vendor.to_ascii_lowercase().contains("deepseek"))
                .unwrap_or(false)
    }
}

/// A pending approval: what the UI shows and how the answer travels back.
/// The payload stays until the wait ends, so a webview reload can restore the
/// gate (`get_pending_confirm`) instead of leaving the turn blocked on an
/// invisible dialog until the timeout.
pub struct ConfirmPending {
    pub request_id: String,
    /// The conversation whose turn is blocked. The gate is routed by it, and a
    /// stale answer can only ever consume its own request.
    pub session_id: String,
    pub payload: serde_json::Value,
    pub tx: tokio::sync::oneshot::Sender<ToolConfirmation>,
}

/// Serialized user decisions: tool confirmation, the `todos ask` form and
/// external-agent approval. Every slot holds one sender, so a second request
/// queues on the gate instead of overwriting the pending dialog.
///
/// The gates are keyed by conversation and shared by all three kinds. They used
/// to be app-wide, which meant a background turn's approval queued behind the
/// dialog the user was looking at; its timeout then read as "the user said no",
/// and nothing on screen ever said so. They were also one lock per *kind*, so a
/// question form and an approval card could be open in the same conversation at
/// once — the transcript renders one gate per conversation, so one of the two
/// was invisible until its ceiling. A conversation asks one thing at a time,
/// whatever the kind; two conversations never wait for each other.
pub struct ConfirmState {
    /// One-shot channel sender used to relay the user's confirm/deny response
    /// back to a waiting `execute_tool` call, keyed by conversation. Stores the
    /// request_id alongside the sender so a stale confirmation can never
    /// approve the wrong command.
    pub sender: Mutex<std::collections::HashMap<String, ConfirmPending>>,
    /// The gate lock of each conversation (see [`ConfirmState::gate`]).
    gates: tokio::sync::Mutex<std::collections::HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Pending `todos ask` form: the payload the UI shows (kept so a webview
    /// reload can restore the panel via `get_pending_todo_ask`) plus the
    /// one-shot sender that carries the user's answers back to the blocked
    /// tool call. Addressed by `request_id`, keyed by conversation.
    pub todo_ask: Mutex<std::collections::HashMap<String, TodoAskPending>>,
    /// External-agent ids (`cli` / `cloud`) the user already approved in this
    /// app run. Each such agent asks once, then runs without prompting until
    /// restart — unless its `require_approval` switch is off.
    pub external_confirmed: Mutex<std::collections::HashSet<String>>,
}

impl ConfirmState {
    /// The single gate of one conversation: an approval card, a `todos ask`
    /// form and an external-agent approval all queue here.
    ///
    /// The queue *is* the point — the transcript shows one gate per
    /// conversation, so two open at once would hide one of them. Another
    /// conversation never waits for it.
    pub async fn gate(&self, session_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        per_conversation(&self.gates, session_id).await
    }
}

impl Default for ConfirmState {
    fn default() -> Self {
        Self {
            sender: Mutex::new(std::collections::HashMap::new()),
            gates: tokio::sync::Mutex::new(std::collections::HashMap::new()),
            todo_ask: Mutex::new(std::collections::HashMap::new()),
            external_confirmed: Mutex::new(std::collections::HashSet::new()),
        }
    }
}

/// Get (or create) the gate lock of one conversation, pruning the ones nothing
/// holds any more.
async fn per_conversation(
    map: &tokio::sync::Mutex<std::collections::HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    session_id: &str,
) -> Arc<tokio::sync::Mutex<()>> {
    let mut map = map.lock().await;
    // A lock only the map references belongs to a conversation with no dialog
    // open: dropping it keeps the map from growing with every chat this run
    // ever ran a tool in.
    if map.len() > 32 {
        map.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    Arc::clone(map.entry(session_id.to_string()).or_default())
}

pub struct AppState {
    pub config: Mutex<AppConfig>,
    pub config_path: PathBuf,
    /// Which window this is — primary (owns the shared config) or a shadow
    /// running on a private copy (see `instance.rs`).
    pub instance: instance::Instance,
    pub workspace_dir: Mutex<PathBuf>,
    pub mcp_servers_path: PathBuf,
    pub agents_config_path: PathBuf,
    pub db: Mutex<Connection>,
    pub logger: Mutex<AppLogger>,
    /// The running [`turn::LlmTurn`] bases, keyed by session id. Several
    /// conversations can run a turn at once (new chat while a reply streams);
    /// a new turn in the SAME session supersedes the old one — its flag is set
    /// permanently, so a superseded turn keeps polling its own dead flag and
    /// can never be resurrected. Stop pressed while idle cannot leak into the
    /// next turn either: the next turn installs its own flag.
    pub turns: turn::TurnRegistry,
    /// Cancellation slot of the silent evolution-maintenance turn (the
    /// empty-state "nap face"). `Some(flag)` while a pass is running; a new
    /// pass is refused until it clears. Separate from the chat turn registry
    /// on purpose: the maintenance turn must never share a cancel flag or the
    /// `chat-*` event stream with a real chat turn.
    pub evolution_maintenance: Mutex<Option<Arc<AtomicBool>>>,
    /// Monotonic id for the injection window of every chat turn.
    pub turn_seq: AtomicU64,
    /// Everything that blocks on a user decision: tool confirmation, the
    /// `todos ask` form and external-agent approval. Grouped because they share
    /// one rule — at most one dialog at a time — and must not be scattered
    /// across the rest of the application state.
    pub confirm: ConfirmState,
    /// Per-server diagnostic log buffer (in-memory ring buffer, last
    /// `MAX_MCP_LOG_ENTRIES` entries per server). Populated by mcp.rs at
    /// every save / test / tool call so the UI can show what happened.
    pub mcp_logs: std::sync::Arc<
        Mutex<std::collections::HashMap<String, std::collections::VecDeque<mcp::McpLogEntry>>>,
    >,
    /// Server IDs whose current test has been cancelled by the user.
    pub mcp_cancelled_tests: std::sync::Arc<Mutex<std::collections::HashSet<String>>>,
    /// Live stdio MCP child processes, keyed by server id. Held as a Tokio
    /// mutex so async tasks can lock across await points.
    pub mcp_children: std::sync::Arc<
        tokio::sync::Mutex<std::collections::HashMap<String, mcp::StdioProcessHandle>>,
    >,
    /// Monotonic revision of the MCP registry (`mcp_servers.json`).
    ///
    /// Bumped by every entry change (`save_mcp_server`, `delete_mcp_server`,
    /// `mcp::upsert_server` / `remove_server`). `chat_completion` captures it
    /// when it assembles the tool payload and rebuilds that payload at the next
    /// request boundary when it changed — that is what makes a server created
    /// and enabled by the `mcp_self` tool usable inside the *same* turn.
    pub mcp_revision: AtomicU64,
    /// Long-lived background children started by `run_shell run_type="serve"`.
    /// Killed on demand by the tool and automatically at app exit.
    pub serve_processes: tools::serve::ServeRegistry,
    /// Plugin system: the message bus, the per-plugin instance pools and the
    /// per-plugin log / event rings. Workspace-scoped: a switch stops every
    /// instance and the next call re-spawns it rooted in the new tree.
    pub plugins: plugins::PluginHost,
    /// Cross-conversation file race protection for `file_actions`: per-path
    /// write locks plus stale-write detection (another conversation modified
    /// a file after this session last read it → the write is refused with a
    /// re-read instruction). In-memory, cleared on restart.
    pub file_locks: tools::file_locks::FileLockRegistry,
    /// Shared cross-session activity feed: which conversation holds which
    /// path right now, what was touched recently, and a bounded ring of write
    /// events. The `file_actions` guard feeds it, the `session_activity` tool
    /// and the History panel read it. In-memory, cleared on restart.
    pub session_activity: std::sync::Arc<tools::session_activity::SessionActivityRegistry>,
    /// Turn-scoped background tool tasks (`run_in_background: true`). Their
    /// finished results are injected into the conversation at the next request
    /// boundary; the whole session is torn down when the turn ends.
    pub background_tasks: tools::background::BackgroundRegistry,
    /// Session-scoped memories: session_id -> key -> JSON entry.
    pub session_memories: Mutex<
        std::collections::HashMap<String, std::collections::HashMap<String, serde_json::Value>>,
    >,
    /// Tools disabled for the rest of a chat session after repeated failures
    /// (Settings → Advanced). Shared by the main agent, its helper and every
    /// sub-agent of the session; in-memory only, cleared when the limit is
    /// reconfigured or the app exits.
    pub tool_guard: turn_guard::ToolFailureGuard,
    /// Where the launch-time database pass stands (see `db::startup_maintenance`).
    /// The boot veil waits on it: `get_startup_maintenance_state` reads this,
    /// the `startup-maintenance` event follows it, and because the pass claims
    /// `checking` synchronously in `setup`, a webview that loads mid-pass is
    /// never told "idle". In-memory only — it describes *this* launch.
    pub startup_maintenance: Mutex<db::MaintenanceState>,
}

impl AppState {
    /// Hidden workspace state root (`<workspace>/.data`).
    pub fn data_dir(&self) -> PathBuf {
        workspace::data_root(&self.workspace_dir.lock().unwrap())
    }

    /// Active workspace SQLite database (`<workspace>/.data/chat.db`).
    pub fn db_path(&self) -> PathBuf {
        workspace::db_path(&self.workspace_dir.lock().unwrap())
    }

    /// Active workspace skill status file (`<workspace>/.data/skills.status`).
    pub fn skills_status_path(&self) -> PathBuf {
        workspace::skills_status_path(&self.workspace_dir.lock().unwrap())
    }

    /// Current MCP registry revision (see `AppState::mcp_revision`).
    pub fn mcp_revision(&self) -> u64 {
        self.mcp_revision.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Mark the MCP registry as changed, so an in-flight turn rebuilds its MCP
    /// tool segment at the next request boundary.
    pub fn bump_mcp_revision(&self) -> u64 {
        self.mcp_revision
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1
    }

    /// Construct and publish the [`turn::LlmTurn`] base for a new chat turn:
    /// mints the monotonic window id, freezes the configuration into the base
    /// and enforces the concurrency limit (a superseding turn of the same
    /// session does not count as a new slot). The injection inbox is owned by
    /// the base, so a previous turn's undelivered items can never be drained
    /// by this one.
    ///
    /// The refusal is typed ([`turn::StartRefused`]): an admission refusal is
    /// transient and the caller retries, which wire text alone could not say.
    pub fn begin_turn(
        &self,
        app: AppHandle,
        session_id: &str,
        turn_id: &str,
        model: &str,
        config: AppConfig,
    ) -> Result<Arc<turn::LlmTurn>, turn::StartRefused> {
        let window_id = self
            .turn_seq
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let max_concurrent = config.max_concurrent_turns;
        let base = self.turns.begin(
            app,
            session_id,
            window_id,
            turn_id,
            model,
            config,
            max_concurrent,
        )?;
        self.note_open_turn(session_id, turn_id, model);
        Ok(base)
    }

    /// Record a published turn in the on-disk ledger (`db::open_turns`).
    ///
    /// Best effort by design: the ledger exists so a *later* launch can tell
    /// that the turn never ended, so a failed write costs that record and
    /// nothing else — never the turn the user just started.
    fn note_open_turn(&self, session_id: &str, turn_id: &str, model: &str) {
        // No id, nothing to key on: an old client that never minted one simply
        // goes unrecorded, exactly as before this ledger existed.
        if turn_id.is_empty() {
            return;
        }
        // The guard is dropped before anything logs: the logger and the database
        // are independent locks and this module never nests them.
        let failed = match self.db.lock() {
            Ok(db) => db::open_turn(
                &db,
                turn_id,
                session_id,
                model,
                std::process::id(),
                util::now_ms(),
            )
            .err(),
            // A poisoned connection is the caller's problem to report; the
            // ledger simply does not learn about this turn.
            Err(_) => return,
        };
        if let Some(err) = failed {
            if let Ok(logger) = self.logger.lock() {
                logger.log(
                    "WARN",
                    &format!(
                        "could not record the open turn: session_id={session_id}, error={err}"
                    ),
                );
            }
        }
    }

    /// Forget a turn's ledger row (`db::open_turns`), warning if it cannot.
    ///
    /// Called from the one place a turn is unpublished, so the row and the
    /// registry entry disappear together on every exit path.
    pub(crate) fn close_open_turn(&self, turn_id: &str) {
        if turn_id.is_empty() {
            return;
        }
        let failed = match self.db.lock() {
            Ok(db) => db::close_turn(&db, turn_id).err().map(|err| err.to_string()),
            Err(_) => Some("database lock poisoned".to_string()),
        };
        if let Some(err) = failed {
            if let Ok(logger) = self.logger.lock() {
                logger.log(
                    "WARN",
                    &format!("could not close the open turn: turn_id={turn_id}, error={err}"),
                );
            }
        }
    }

    /// Hand a reserved session back after a failure before the turn started.
    ///
    /// The registry entry and its ledger row go together: a turn that never ran
    /// must not look, to the next launch, like one that was interrupted.
    pub fn release_turn(&self, session_id: &str, turn_id: &str) {
        if self.turns.release(session_id, turn_id) {
            self.close_open_turn(turn_id);
        }
    }

    /// [`Self::begin_turn`] for a caller that must not supersede the user's
    /// turn: the session's existing turn is refused (`session_busy`) instead of
    /// stopped. The IPC bridge uses this so a plugin cannot take a conversation
    /// away from the person typing in it.
    pub fn begin_turn_exclusive(
        &self,
        app: AppHandle,
        session_id: &str,
        turn_id: &str,
        model: &str,
        config: AppConfig,
    ) -> Result<Arc<turn::LlmTurn>, turn::StartRefused> {
        let window_id = self
            .turn_seq
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let max_concurrent = config.max_concurrent_turns;
        let base = self.turns.begin_exclusive(
            app,
            session_id,
            window_id,
            turn_id,
            model,
            config,
            max_concurrent,
        )?;
        self.note_open_turn(session_id, turn_id, model);
        Ok(base)
    }

    /// [`Self::begin_turn`] for the caller that reserved this session with
    /// [`Self::begin_turn_exclusive`]: it replaces **that** reservation, and a
    /// session somebody else took in the meantime is refused (`session_busy`)
    /// instead of stopped.
    ///
    /// The reservation never locked the session — a `begin_turn` from the window
    /// supersedes it legitimately — so "still ours" is decided under the
    /// registry lock inside `adopt`, not by the order of two calls here.
    pub fn adopt_turn(
        &self,
        app: AppHandle,
        session_id: &str,
        turn_id: &str,
        model: &str,
        config: AppConfig,
    ) -> Result<Arc<turn::LlmTurn>, turn::StartRefused> {
        let window_id = self
            .turn_seq
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let max_concurrent = config.max_concurrent_turns;
        let base = self.turns.adopt(
            app,
            session_id,
            window_id,
            turn_id,
            model,
            config,
            max_concurrent,
        )?;
        self.note_open_turn(session_id, turn_id, model);
        Ok(base)
    }
}

/// The answer to an approval gate.
#[derive(Clone, Debug, Default)]
pub struct ToolConfirmation {
    pub confirmed: bool,
    /// The gate closed with **nobody answering**: the prompt hit its ceiling, or
    /// the turn was stopped while it was open. Not a refusal, and it must never
    /// be reported as one — "the user said no" puts a decision in the user's
    /// mouth that they never made, and a goal that reads it ends for no visible
    /// reason. Every caller says which of the two happened.
    pub unanswered: bool,
    pub username: Option<String>,
    pub password: Option<String>,
}

/// A pending `todos ask` form: what the UI shows and how the answers travel
/// back to the blocked tool call. `tx` is consumed by the first reply; the
/// payload stays until the wait ends so a webview reload can restore the
/// panel (`get_pending_todo_ask`).
pub struct TodoAskPending {
    pub request_id: String,
    pub payload: serde_json::Value,
    pub tx: Option<tokio::sync::oneshot::Sender<todos::TodoAskReply>>,
}

// ─── Config commands ──────────────────────────────────────────────────────────

pub(crate) fn get_config(state: State<'_, AppState>) -> AppConfig {
    let mut config = state.config.lock().unwrap().clone();
    // Retired tool ids are dropped on the way out too, so the UI never renders
    // a switch for a tool that no longer exists.
    config.strip_retired_tools();
    // The UI must see the enforced selection, so the two self-evolution tools
    // always show as enabled while the mode is on.
    config.enforce_self_evolution_tools();
    // A value written by an older build must not reach the UI either.
    config.normalize_removed_palette();
    config.voice.normalize();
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

    let mut config = state.config.lock().unwrap().clone();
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
) -> Result<Vec<RemoteModel>, String> {
    // The settings panel must be able to list the models of an endpoint it has
    // not saved yet, so the caller may override the connection fields. `None`
    // keeps the saved configuration, and nothing here is ever written back.
    let mut config = state.config.lock().unwrap().clone();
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
    let url = format!("{base_url}/models");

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

    let mut models_out: Vec<RemoteModel> = models
        .iter()
        .filter_map(|m| {
            let id = m.get("id").and_then(|id| id.as_str())?.to_string();
            Some(RemoteModel {
                id,
                context_length: extract_context_length(m),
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

/// Best-effort extraction of a context window from a `/models` entry.
///
/// There is no universal OpenAI-compatible field for this, but several
/// providers expose it under well-known names:
/// - OpenRouter: `context_length` or nested `top_provider.context_length`
/// - Groq: `context_window`
/// - vLLM / SGLang / LM Studio: `max_model_len`
fn extract_context_length(model: &serde_json::Value) -> Option<u64> {
    const KEYS: [&str; 4] = [
        "context_length",
        "context_window",
        "max_model_len",
        "max_context_length",
    ];
    let parse = |v: &serde_json::Value| -> Option<u64> {
        let n = v.as_u64().or_else(|| v.as_str()?.parse().ok())?;
        (n > 0).then_some(n)
    };
    for key in KEYS {
        if let Some(v) = model.get(key).and_then(parse) {
            return Some(v);
        }
    }
    model
        .get("top_provider")
        .and_then(|tp| tp.get("context_length"))
        .and_then(parse)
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
    state: State<'_, AppState>,
    request_id: String,
    confirmed: bool,
    username: Option<String>,
    password: Option<String>,
) {
    let mut slots = state.confirm.sender.lock().unwrap();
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
    slots.values().map(|pending| pending.payload.clone()).collect()
}

/// The frontend's answer to a pending `todos ask` form. `answers` carries one
/// `{ id, value }` pair per question on submit; `None` dismisses the form
/// (the tool then tells the model the user skipped it). `request_id` must
/// match the pending request, so a stale panel cannot answer a newer form.
pub(crate) fn todo_ask_reply(
    state: State<'_, AppState>,
    request_id: String,
    answers: Option<Vec<todos::TodoAskAnswer>>,
) {
    let mut slots = state.confirm.todo_ask.lock().unwrap();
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
    slots.values().map(|pending| pending.payload.clone()).collect()
}

pub(crate) fn get_workspace_dir(state: State<'_, AppState>) -> String {
    state
        .workspace_dir
        .lock()
        .unwrap()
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

    let mut config = state.config.lock().unwrap().clone();
    config.workspace_dir = workspace_dir
        .map(|dir| dir.trim().to_string())
        .filter(|dir| !dir.is_empty());
    apply_config(&app, &state, config)?;
    Ok(state
        .workspace_dir
        .lock()
        .unwrap()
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
    let current = state.workspace_dir.lock().unwrap().to_string_lossy().to_string();
    let config = state.config.lock().unwrap();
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
    let current = state
        .workspace_dir
        .lock()
        .unwrap()
        .to_string_lossy()
        .to_string();
    if same_workspace_path(target, &current) {
        return Err(
            "The workspace in use cannot be removed — switch to another one first.".to_string(),
        );
    }

    let mut config = state.config.lock().unwrap().clone();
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

/// `dirs::data_dir()/<identifier>` — the path `app.path().app_data_dir()`
/// resolves to (Tauri's `PathResolver::app_data_dir` uses `dirs::data_dir()`,
/// *not* the local variant; on Windows that is `%APPDATA%`, i.e. Roaming).
///
/// Needed *before* Tauri exists: the single-instance plugin and the primary
/// lock are both decided at process start, long before `setup` runs. If this
/// ever disagrees with Tauri, `setup` re-claims under the real directory — a
/// mismatch here would otherwise read (and seed) a default config in a
/// directory the app does not use.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn app_data_dir_before_tauri(identifier: &str) -> Option<PathBuf> {
    dirs::data_dir().map(|dir| dir.join(identifier))
}

/// Just the one field the plugin wiring needs, so a config that is missing,
/// half-written, or from an older version falls back to the default instead of
/// failing to parse.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[derive(Deserialize)]
struct SingleInstanceProbe {
    #[serde(default = "update::default_true")]
    single_instance: bool,
}

/// The persisted `single_instance` switch, readable *before* Tauri exists.
///
/// The plugin decides at registration time whether a second process is
/// terminated, so the flag cannot come from `AppState` (managed in `setup`,
/// after the builder). `dirs::data_dir()/identifier` is the same path
/// `app.path().app_data_dir()` resolves to.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[allow(dead_code)] // release-only: debug builds never register the plugin
fn persisted_single_instance(identifier: &str) -> bool {
    let Some(data_dir) = app_data_dir_before_tauri(identifier) else {
        return true;
    };
    fs::read_to_string(data_dir.join("config.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<SingleInstanceProbe>(&raw).ok())
        .map(|probe| probe.single_instance)
        .unwrap_or(true)
}

/// Bring the window of the already-running instance back to the front.
///
/// Only setters are sent, with no state probe (`unminimize` runs
/// unconditionally): on Windows the plugin invokes this callback on the main
/// thread from a `WM_COPYDATA` handler, where Tauri dispatches window messages
/// inline. Windows lets `set_focus` succeed because the second instance hands
/// over the foreground right (`AllowSetForegroundWindow`) before the plugin
/// exits it.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[allow(dead_code)] // release-only: debug builds never register the plugin
fn focus_main_window(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    let _ = app.show();
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

// ─── Window backdrop (frosted glass) ─────────────────────────────────────────

/// Paint the window-level backdrop for one frosted-glass level and report what
/// ended up in effect.
///
/// A webview can blur only its own pixels, so the desktop seen *through* the
/// window can only be blurred by the compositor: Mica on Windows 11, Acrylic
/// on Windows 10 (where the Mica call fails) and an `NSVisualEffectView` sheet
/// on macOS. The returned kind is what the frontend writes to
/// `<html data-vibrancy>`; `None` means no backdrop is in effect and the app
/// keeps its opaque canvas — which is also the only safe answer on a platform
/// without a supported backdrop, because a transparent window with nothing
/// behind it would show the raw, unblurred desktop.
///
/// The backdrop itself stays nearly colourless: the density of each level
/// lives in `--c-window` (`src/App.css`), so every backend lands on the same
/// contrast and the level can be changed without touching the native side.
#[cfg(target_os = "windows")]
fn apply_window_backdrop(
    window: &tauri::WebviewWindow,
    level: &str,
    dark: bool,
) -> Option<&'static str> {
    use window_vibrancy::{apply_acrylic, apply_mica, clear_acrylic, clear_mica};

    if level == "off" {
        // Clear both, so switching the switch off never leaves the previous
        // backdrop behind on a host that only supports one of them.
        let _ = clear_mica(window);
        let _ = clear_acrylic(window);
        return None;
    }

    // Acrylic before Mica, deliberately. Mica only samples the wallpaper, so
    // against a plain background the frame reads as a flat pane — the glass
    // this app sells is "what is behind the window is blurred", and that is
    // DWMSBT_TRANSIENTWINDOW (Acrylic), the same backdrop the Windows 11
    // flyouts use. `apply_mica` still runs first for its side effect: it is
    // the only call that sets DWMWA_USE_IMMERSIVE_DARK_MODE, which makes the
    // Acrylic tint follow the *app* theme instead of the system one, and the
    // Acrylic call then replaces the Mica backdrop it left behind.
    let mica = apply_mica(window, Some(dark)).is_ok();
    // The colour only reaches the legacy Windows 10 v1809+ path; the Windows
    // 11 system backdrop is tinted by the OS, so this stays a light wash.
    let tint: (u8, u8, u8, u8) = if dark {
        (18, 18, 18, 120)
    } else {
        (250, 250, 250, 120)
    };
    if apply_acrylic(window, Some(tint)).is_ok() {
        return Some("acrylic");
    }
    if mica {
        return Some("mica");
    }
    None
}

/// The desktop toast's corner radius — `--r-toast: 8px` in `src/App.css`.
///
/// The card is the one window the app asks DWM to round (`round_window` in
/// `notify.rs`, `DWMWCP_ROUND`), and 8px is the OS's own radius there, so the
/// card's painted corner, its backdrop and its window silhouette share one
/// corner. The main frame is not in this class — see `FRAME_CORNER_RADIUS`.
#[cfg(target_os = "macos")]
pub(crate) const WINDOW_CORNER_RADIUS: f64 = 8.0;

/// The main frame's corner radius — `--r-window: 4px` in `src/App.css`.
///
/// A frameless window has no OS-drawn corner (Windows leaves it square; DWM
/// rounds only the toast above), so the frame's silhouette is painted by the
/// webview: `<html data-window="frame">` clips the whole window with
/// `clip-path: inset(0 round var(--r-window))`
/// (`docs/agents/interface-design.md` → *Radii*). macOS is the one platform
/// where a *native* surface carries a corner too — the vibrancy sheet sits
/// behind the webview — so the sheet is told the same value; otherwise 4px of
/// its arc would show outside the painted corner.
#[cfg(target_os = "macos")]
pub(crate) const FRAME_CORNER_RADIUS: f64 = 4.0;

/// macOS twin of the Windows backdrop above: AppKit's `NSVisualEffectView`.
///
/// The frame is transparent on macOS only because `macos-private-api` is on
/// (`tauri` feature in `Cargo.toml` + `app.macOSPrivateApi` in
/// `tauri.conf.json`, which compiles wry's private `drawsBackground` KVC off);
/// this sheet is what the `--c-window` tint then sits on.
#[cfg(target_os = "macos")]
fn apply_window_backdrop(
    window: &tauri::WebviewWindow,
    level: &str,
    dark: bool,
) -> Option<&'static str> {
    use window_vibrancy::{
        apply_vibrancy, clear_vibrancy, NSVisualEffectMaterial, NSVisualEffectState,
    };

    // The material takes its tone from the *app appearance*, not from this
    // app's own light/dark switch (a CSS decision), so a forced dark theme over
    // a light system would sit on a light-tinted blur. Pinning the appearance is
    // the macOS counterpart of what `apply_mica` does in the Windows branch
    // (`DWMWA_USE_IMMERSIVE_DARK_MODE`). Theme is app-wide on macOS.
    //
    // Pinned only for an explicit `light` / `dark` choice. Under `auto` — the
    // default, and what a config with no `theme` means — the appearance has to
    // stay unset: the webview's `prefers-color-scheme` inherits from it, and the
    // OS-follow listener in `App.tsx` reads that query, so a pinned appearance
    // would freeze the app at the value it was pinned with.
    let explicit = matches!(
        window
            .app_handle()
            .try_state::<crate::AppState>()
            .and_then(|state| state.config.lock().unwrap().theme.clone())
            .as_deref(),
        Some("dark") | Some("light")
    );
    let _ = window.set_theme(if explicit {
        Some(if dark {
            tauri::Theme::Dark
        } else {
            tauri::Theme::Light
        })
    } else {
        None
    });

    // `apply_vibrancy` inserts one more sheet per call and the level is re-applied
    // on every live preview and theme change, so clear first: the call is O(1)
    // and returns `Ok(false)` when nothing was there.
    let _ = clear_vibrancy(window);
    if level == "off" {
        // Same intent as the Windows branch: "off" leaves no previous backdrop
        // behind.
        return None;
    }

    // `UnderWindowBackground` blurs what is *behind the window* — the desktop
    // and any window under it — which is the promise the frame's glass makes
    // (`WindowBackground` reads as a lighter window fill and `HudWindow` forces
    // its own dark tone). The state follows the window, so an inactive app
    // greys out the way the system's own glass does; the density per level
    // stays in `--c-window`, exactly as on Windows.
    apply_vibrancy(
        window,
        NSVisualEffectMaterial::UnderWindowBackground,
        Some(NSVisualEffectState::FollowsWindowActiveState),
        // A frameless macOS window is not rounded by the OS, so the sheet
        // carries the radius and the silhouette matches the painted frame
        // (`--r-window`, clipped on `<html>` in `src/App.css`).
        Some(FRAME_CORNER_RADIUS),
    )
    .ok()
    .map(|()| "vibrancy")
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn apply_window_backdrop(
    _window: &tauri::WebviewWindow,
    _level: &str,
    _dark: bool,
) -> Option<&'static str> {
    // No window backdrop on Linux: the config promises a glass level, not a
    // platform feature — the blur behind a window belongs to the WM (KWin and
    // Hyprland ship one, GNOME/Mutter ships none) and a transparent window with
    // no backdrop would show the desktop unblurred behind the chrome.
    None
}

/// Re-apply the window backdrop for a frosted-glass level (`off`, `subtle`,
/// `standard`, `strong`) and the theme it should match.
///
/// Returns the kind now in effect (`mica` / `acrylic` / `vibrancy`) or `None`;
/// the frontend writes that to `<html data-vibrancy>`, which is the only switch
/// that turns the translucent window tokens on. Called on startup (see `setup`)
/// and from Settings → Appearance, including the live preview.
pub(crate) fn set_window_vibrancy(
    window: tauri::WebviewWindow,
    level: String,
    dark: bool,
) -> Option<String> {
    // The notification card follows the same glass level / theme tint; the
    // fire-and-forget result only feeds the card's own attribute handling.
    notify::apply_notify_backdrop(window.app_handle());
    apply_window_backdrop(&window, &level, dark).map(str::to_string)
}

/// Create the one visible window.
///
/// Mirrors what `tauri.conf.json` used to declare under `app.windows` — that
/// array is empty now, so Tauri creates nothing itself and a failure comes back
/// as a `Result` we can report instead of `panic!("Failed to setup app: {e}")`,
/// whose message a `windows_subsystem = "windows"` build has nowhere to print.
fn create_main_window(app: &mut tauri::App) -> Result<tauri::WebviewWindow, tauri::Error> {
    tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("index.html".into()))
        .title("Rabbit Chat Studio")
        .inner_size(1000.0, 720.0)
        .min_inner_size(800.0, 500.0)
        .decorations(false)
        .shadow(true)
        // Transparent on all three desktops, so the frame's glass has a native
        // backdrop to show through (`apply_window_backdrop`). On macOS the call
        // only exists because the `macos-private-api` feature is on; without it
        // this line is a compile error there, not a fallback.
        .transparent(true)
        .build()
}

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
                    .set_file_name("rabbit-chat-studio.backup.zip")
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
            let data_dir = app
                .path()
                .app_data_dir()
                .expect("failed to get app data dir");
            fs::create_dir_all(&data_dir).ok();

            // Only macOS gets a native menu bar: there it lands in the
            // system-wide bar, which is how a Mac app exposes these commands.
            // On GTK/Win32 `set_menu` instead draws a bar *inside* the window,
            // stacked above our decorations-less custom titlebar — so those
            // platforms rely on the titlebar's `⋯` menu, which carries the
            // very same entries (see `TitleBar.tsx`).
            #[cfg(target_os = "macos")]
            {
                let open_app_data_dir_item = MenuItem::with_id(
                    app,
                    OPEN_APP_DATA_DIR_MENU_ID,
                    "Open App Data Directory",
                    true,
                    None::<&str>,
                )
                .expect("failed to create menu item");
                let open_workspace_dir_item = MenuItem::with_id(
                    app,
                    OPEN_WORKSPACE_DIR_MENU_ID,
                    "Open Workspace Directory",
                    true,
                    None::<&str>,
                )
                .expect("failed to create workspace menu item");
                let save_backup_item = MenuItem::with_id(
                    app,
                    SAVE_BACKUP_MENU_ID,
                    "Save Backup...",
                    true,
                    None::<&str>,
                )
                .expect("failed to create menu item");
                let restore_backup_item = MenuItem::with_id(
                    app,
                    RESTORE_BACKUP_MENU_ID,
                    "Restore Backup...",
                    true,
                    None::<&str>,
                )
                .expect("failed to create menu item");
                let markdown_edit_item = MenuItem::with_id(
                    app,
                    MARKDOWN_EDIT_MENU_ID,
                    "Markdown Edit...",
                    true,
                    None::<&str>,
                )
                .expect("failed to create tools menu item");
                let file_menu = Submenu::with_items(
                    app,
                    "File",
                    true,
                    &[
                        &save_backup_item,
                        &restore_backup_item,
                        &open_app_data_dir_item,
                        &open_workspace_dir_item,
                    ],
                )
                .expect("failed to create app menu");
                let tools_menu = Submenu::with_items(app, "Tools", true, &[&markdown_edit_item])
                    .expect("failed to create tools menu");

                // Standard Edit menu for copy/paste/select-all keyboard shortcuts
                let edit_menu = Submenu::with_items(
                    app,
                    "Edit",
                    true,
                    &[
                        &PredefinedMenuItem::undo(app, None::<&str>)
                            .expect("failed to create undo menu item"),
                        &PredefinedMenuItem::redo(app, None::<&str>)
                            .expect("failed to create redo menu item"),
                        &PredefinedMenuItem::separator(app).expect("failed to create separator"),
                        &PredefinedMenuItem::cut(app, None::<&str>)
                            .expect("failed to create cut menu item"),
                        &PredefinedMenuItem::copy(app, None::<&str>)
                            .expect("failed to create copy menu item"),
                        &PredefinedMenuItem::paste(app, None::<&str>)
                            .expect("failed to create paste menu item"),
                        &PredefinedMenuItem::select_all(app, None::<&str>)
                            .expect("failed to create select all menu item"),
                    ],
                )
                .expect("failed to create edit menu");

                let issue_item = MenuItem::with_id(
                    app,
                    OPEN_ISSUE_MENU_ID,
                    "Report an Issue...",
                    true,
                    None::<&str>,
                )
                .expect("failed to create issue menu item");
                let help_menu =
                    Submenu::with_items(app, "Help", true, &[&issue_item])
                        .expect("failed to create help menu");
                let menu = Menu::with_items(app, &[&file_menu, &edit_menu, &tools_menu, &help_menu])
                    .expect("failed to create app menu");
                app.set_menu(menu).expect("failed to set app menu");
            }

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
            let config = if config_path.exists() {
                fs::read_to_string(&config_path)
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_default()
            } else {
                AppConfig::default()
            };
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
            let mut config_dirty = removed_palette;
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
                mcp_children: std::sync::Arc::new(tokio::sync::Mutex::new(Default::default())),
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
                session_memories: Mutex::new(Default::default()),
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
                    let config = state.config.lock().unwrap();
                    (
                        config
                            .glass_effect
                            .clone()
                            .unwrap_or_else(|| "standard".to_string()),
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
            // Release only (see `webview_menu`); `tauri dev` keeps it, because
            // Inspect is the only way into a running page.
            if let Some(win) = app.get_webview_window("main") {
                webview_menu::disable_default_context_menu(&win);
            }

            // Warmup: auto-start all enabled stdio MCP servers
            {
                // Servers the assistant built live in the workspace roster
                // (`.data/mcp.conf`); fold any leftover ones out of the
                // app-data file before the merged roster is read.
                let managed = app.try_state::<AppState>();
                if let Some(state) = managed.as_deref() {
                    match mcp::migrate_self_built_servers(state) {
                        Ok(0) => {}
                        Ok(moved) => state.logger.lock().unwrap().log(
                            "INFO",
                            &format!(
                                "Moved {moved} self-built MCP server(s) into <workspace>/.data/mcp.conf"
                            ),
                        ),
                        Err(err) => state.logger.lock().unwrap().log(
                            "WARN",
                            &format!("Could not move self-built MCP servers into the workspace: {err}"),
                        ),
                    }
                }
                let servers = match managed.as_deref() {
                    Some(state) => mcp::load_effective_servers(state),
                    None => mcp::load_servers(&mcp_servers_path),
                };
                let enabled_stdio: Vec<_> = servers
                    .iter()
                    .filter(|s| s.enabled && matches!(s.transport, mcp::McpTransport::Stdio))
                    .cloned()
                    .collect();
                if !enabled_stdio.is_empty() {
                    let app_handle = app.handle().clone();
                    tauri::async_runtime::spawn(async move {
                        if let Some(state) = app_handle.try_state::<AppState>() {
                            for server in enabled_stdio {
                                let _ = mcp::start_stdio_process(&state, &server).await;
                            }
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
                state.logger.lock().unwrap().log(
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
                            state
                                .logger
                                .lock()
                                .unwrap()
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
                                state
                                    .logger
                                    .lock()
                                    .unwrap()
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
                        if let Some(notify) = window
                            .app_handle()
                            .get_webview_window(notify::NOTIFY_WINDOW)
                        {
                            let _ = notify.hide();
                        }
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
            ipc::plugins_config::open_plugin_manager,
        ipc::plugins_config::plugin_window_report,
        ipc::plugins_config::get_plugin_manager_state,
        ipc::plugins_config::get_plugin_config,
        ipc::plugins_config::save_plugin_config,
        ipc::plugins_config::reset_plugin_config,
            // App shell: folders, backups, PDF export, window/instance actions.
            ipc::app::app_open_data_dir,
            ipc::app::app_open_workspace_dir,
            ipc::app::app_open_workspace_tmp_dir,
            ipc::app::app_open_ws_data_dir,
            ipc::app::app_open_session_deliver_dir,
            ipc::app::app_open_issue_page,
            ipc::app::app_open_agents_dir,
            ipc::app::app_open_markdown,
            ipc::app::app_export_backup,
            ipc::app::app_import_backup,
            ipc::app::app_export_pdf,
            ipc::app::save_markdown_file,
            ipc::app::set_window_vibrancy,
            ipc::app::get_instance_info,
            ipc::app::is_debug_build,
            // Chat background photo (app-data `backgrounds/`).
            ipc::app::set_chat_background,
            ipc::app::use_default_chat_background,
            ipc::app::clear_chat_background,
            ipc::app::read_chat_background,
            // Notification card.
            ipc::notify::show_notify_card,
            ipc::notify::hide_notify_card,
            ipc::notify::focus_main_from_notify,
            ipc::notify::refresh_notify_backdrop,
            // Configuration and model catalogue.
            ipc::config::get_config,
            ipc::config::save_config,
            ipc::config::read_soul,
            ipc::config::save_soul,
            ipc::config::set_model_context_length,
            ipc::config::fetch_models,
            ipc::config::fetch_model_metadata,
            // Injection checks (Settings → Security).
            ipc::security::run_injection_probe,
            ipc::security::get_user_injection_report,
            // Chat turn: start/stop, injection, confirmations, todos, background.
            ipc::chat::chat_completion,
            ipc::chat::get_session_model,
            ipc::chat::stop_chat_completion,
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
            // History / monitor database.
            ipc::history::save_history,
            ipc::history::list_history_sessions,
            ipc::history::load_session_messages,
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
            // Skills and experience packages.
            ipc::skills::list_skills,
            ipc::skills::save_skill,
            ipc::skills::delete_skill,
            ipc::skills::filter_existing_skills,
            ipc::skills::get_skills_status,
            ipc::skills::save_skills_status,
            ipc::experiences::list_experiences,
            ipc::experiences::delete_experience,
            // MCP servers.
            ipc::mcp::list_mcp_servers,
            ipc::mcp::save_mcp_server,
            ipc::mcp::delete_mcp_server,
            ipc::mcp::test_mcp_server,
            ipc::mcp::get_mcp_logs,
            ipc::mcp::clear_mcp_logs,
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
            ipc::agents::list_deliverables,
            ipc::agents::list_mission_bus_messages,
            ipc::agents::probe_agent_cli,
            ipc::agents::probe_agent_cloud,
            // Tool-side panels: timers, serve processes, evolution memory.
            ipc::tools::list_timers,
            ipc::tools::cancel_timer,
            ipc::tools::get_sleep_lock_state,
            ipc::tools::list_serve_processes,
            ipc::tools::stop_serve_process,
            ipc::tools::list_evolution_memory,
            ipc::tools::read_evolution_entry,
            ipc::tools::list_archived_skills,
            // Workspace files, PDF mentions and workspace switching.
            ipc::workspace::list_workspace_files,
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
                                state.logger.lock().unwrap().log(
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
                            state.logger.lock().unwrap().log(
                                "WARN",
                                &format!("Log purge failed: {e}"),
                            );
                        }
                    }
                    if let Some(warning) = state.instance.shutdown() {
                        state
                            .logger
                            .lock()
                            .unwrap()
                            .log("WARN", &format!("Multi-instance: {warning}"));
                    }
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The single-instance switch is read from `config.json` before Tauri
    /// starts, so the probe must tolerate a config that predates the field.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    #[test]
    fn single_instance_probe_defaults_on_and_reads_the_switch() {
        let legacy: SingleInstanceProbe = serde_json::from_str(r#"{"model":"gpt-4o-mini"}"#)
            .expect("a partial config still parses");
        assert!(legacy.single_instance, "a missing field means enabled");

        let off: SingleInstanceProbe =
            serde_json::from_str(r#"{"single_instance":false}"#).expect("the switch parses");
        assert!(!off.single_instance);
    }

    /// The voice layer is on by default, so an existing config.json (which has
    /// no `voice` key at all) keeps working and simply gains the block.
    #[test]
    fn voice_defaults_on_for_a_config_that_predates_it() {
        let legacy: AppConfig = serde_json::from_str(
            r#"{"api_base_url":"http://localhost/v1","api_key":"","model":"m"}"#,
        )
        .expect("a config without `voice` still parses");
        assert!(legacy.voice.enabled);
        assert_eq!(legacy.voice.intensity, "natural");
        assert_eq!(legacy.voice.tier(), 1);

        // A partial `voice` object fills only what it names.
        let partial: AppConfig = serde_json::from_str(
            r#"{"api_base_url":"http://localhost/v1","api_key":"","model":"m",
                "voice":{"intensity":"warm"}}"#,
        )
        .expect("a partial voice block parses");
        assert!(partial.voice.enabled);
        assert_eq!(partial.voice.tier(), 2);
    }

    /// Values this build has no words for are dropped instead of rendered:
    /// a hand-edited config cannot ask the prompt for a tier or mood that does
    /// not exist.
    #[test]
    fn voice_normalize_rejects_unknown_tier_and_mood() {
        let mut voice = VoiceConfig {
            enabled: true,
            intensity: "  WARM ".into(),
            mood: "grumpy".into(),
            proactive: true,
        };
        voice.normalize();
        assert_eq!(voice.intensity, "warm");
        assert_eq!(voice.tier(), 2);
        assert_eq!(voice.mood, "", "an unknown mood renders no mood line");

        voice.intensity = "loud".into();
        voice.mood = "Cheerful".into();
        voice.normalize();
        assert_eq!(voice.intensity, "natural");
        assert_eq!(voice.mood, "cheerful");
    }

    /// Self-evolution mode owns `file_actions` and `memory`: the assistant
    /// must be able to edit its own skills and to remember what it learned.
    #[test]
    fn self_evolution_forces_the_file_and_memory_tools() {
        let mut config = AppConfig::default();
        config.selected_tools = vec!["run_cmd".to_string()];
        config.self_evolution_mode = true;

        config.enforce_self_evolution_tools();
        assert!(config.selected_tools.contains(&"file_actions".to_string()));
        assert!(config.selected_tools.contains(&"memory".to_string()));
        assert!(config.selected_tools.contains(&"run_cmd".to_string()));

        // Enforcing twice must not duplicate the entries.
        config.enforce_self_evolution_tools();
        assert_eq!(
            config
                .selected_tools
                .iter()
                .filter(|tool| *tool == "file_actions")
                .count(),
            1
        );
    }

    /// A hand-edited config that drops the tools cannot take them away from
    /// the model while the mode is on.
    #[test]
    fn retired_tools_are_dropped_and_moved_ids_follow_their_tool() {
        let mut config = AppConfig::default();
        config.selected_tools = vec![
            "run_cmd".to_string(),
            "run_shell".to_string(),
            "knowledge_graph".to_string(),
            "memory".to_string(),
        ];

        config.strip_retired_tools();
        // `run_cmd` follows its merge into `run_shell` and collapses into the
        // entry that was already there; `knowledge_graph` is simply dropped.
        assert_eq!(
            config.selected_tools,
            vec!["run_shell".to_string(), "memory".to_string()]
        );

        // `effective_tools` is the last line of defence for a stale in-memory
        // selection that never went through `strip_retired_tools`.
        config.selected_tools.push("knowledge_graph".to_string());
        config.selected_tools.push("run_cmd".to_string());
        let tools = config.effective_tools();
        assert!(!tools.contains(&"knowledge_graph".to_string()));
        assert!(!tools.contains(&"run_cmd".to_string()));
        assert_eq!(
            tools.iter().filter(|tool| *tool == "run_shell").count(),
            1,
            "the moved id must not duplicate the tool: {tools:?}"
        );
    }
    /// A `config.json` written by an older version still parses: the removed
    /// knowledge graph settings are ignored instead of failing deserialization.
    #[test]
    fn legacy_graph_settings_are_ignored() {
        let config: AppConfig = serde_json::from_str(
            r#"{
                "api_base_url": "https://api.openai.com/v1",
                "api_key": "sk-test",
                "model": "gpt-4o-mini",
                "selected_tools": ["run_cmd", "knowledge_graph"],
                "kg_engine": "neo4j",
                "neo4j_uri": "bolt://db:7687",
                "neo4j_user": "neo4j",
                "neo4j_password": "secret"
            }"#,
        )
        .expect("a legacy config still parses");

        assert_eq!(
            config.selected_tools,
            vec!["run_cmd".to_string(), "knowledge_graph".to_string()]
        );
    }

    #[test]
    fn effective_tools_keeps_the_required_tools_even_if_the_config_lacks_them() {
        let mut config = AppConfig::default();
        config.selected_tools = vec!["run_shell".to_string()];
        config.self_evolution_mode = true;

        let tools = config.effective_tools();
        assert!(tools.contains(&"file_actions".to_string()));
        assert!(tools.contains(&"memory".to_string()));
        assert!(tools.contains(&"run_shell".to_string()));

        // With the mode off the selection is untouched.
        config.self_evolution_mode = false;
        let tools = config.effective_tools();
        assert!(!tools.contains(&"file_actions".to_string()));
        assert!(!tools.contains(&"memory".to_string()));
    }

    /// DeepSeek-family models get DS-Format without the manual switch; the
    /// catalogue vendor is the fallback for renamed gateway ids.
    #[test]
    fn ds_format_is_automatic_for_deepseek_models() {
        let mut config = AppConfig::default();

        assert!(!config.ds_format_for("gpt-4o-mini"));
        assert!(config.ds_format_for("deepseek-chat"));
        assert!(config.ds_format_for("deepseek-ai/DeepSeek-V3.1"));

        config.ds_format = true;
        assert!(config.ds_format_for("gpt-4o-mini"));

        config.ds_format = false;
        config.model_metadata.insert(
            "renamed-v3".to_string(),
            serde_json::from_value(serde_json::json!({
                "model_name": "DeepSeek-V3",
                "vendor": "DeepSeek",
            }))
            .unwrap(),
        );
        assert!(config.ds_format_for("renamed-v3"));
    }

    /// Duplicates in the persisted selection are collapsed.
    #[test]
    fn effective_tools_deduplicates_the_selection() {
        let mut config = AppConfig::default();
        config.selected_tools = vec![
            "memory".to_string(),
            "run_cmd".to_string(),
            "memory".to_string(),
        ];

        let tools = config.effective_tools();
        assert_eq!(tools.iter().filter(|tool| *tool == "memory").count(), 1);
        assert_eq!(tools.len(), 2);
    }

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
        assert_eq!(config.tool_failure_limit, turn_guard::MAX_TOOL_FAILURE_LIMIT);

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
        assert!(same_workspace_path("D:\\projects\\alpha", "d:/projects/alpha"));
        // A trailing separator is not a different workspace.
        assert!(same_workspace_path("/home/leonard/acme/", "/home/leonard/acme"));
        assert!(same_workspace_path("  /home/leonard/acme  ", "/home/leonard/acme"));
        assert!(!same_workspace_path("/home/leonard/acme", "/home/leonard/acme2"));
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
        assert_eq!(
            history,
            vec!["D:\\projects\\beta", "/home/leonard/acme"]
        );

        // Already gone: no change, reported as such.
        assert!(!forget_workspace_entry(&mut history, "D:\\projects\\alpha"));
        assert_eq!(history.len(), 2);

        // A trailing separator / different case still matches the same row.
        assert!(forget_workspace_entry(&mut history, "/home/leonard/acme/"));
        assert_eq!(history, vec!["D:\\projects\\beta"]);
    }

    /// A gate belongs to one conversation, and every kind of question shares it.
    ///
    /// The first half is what refused a background turn's tool: approvals were
    /// one app-wide queue, so a card in another chat waited behind the dialog
    /// the user was looking at and its timeout read as "the user said no". The
    /// second half is what hid a question form behind an approval card of the
    /// same chat — the transcript renders one gate per conversation, so two
    /// waiting at once means one of them is invisible until it expires.
    #[tokio::test]
    async fn a_gate_belongs_to_one_conversation() {
        let confirm = ConfirmState::default();

        let a = confirm.gate("chat-a").await;
        assert!(
            Arc::ptr_eq(&a, &confirm.gate("chat-a").await),
            "one conversation keeps one gate, or its own prompts would not queue"
        );
        let b = confirm.gate("chat-b").await;
        assert!(!Arc::ptr_eq(&a, &b), "two conversations must not share a gate");

        // Holding chat A's gate leaves chat B free to ask…
        let held = Arc::clone(&a).lock_owned().await;
        assert!(
            b.try_lock().is_ok(),
            "another conversation must not wait for the open gate"
        );

        // …while a second prompt of chat A still queues, as it must: one
        // conversation shows one question at a time.
        assert!(
            a.try_lock().is_err(),
            "the same conversation queues on its own gate"
        );
        drop(held);
        assert!(a.try_lock().is_ok(), "the answer releases the gate");
    }
}
