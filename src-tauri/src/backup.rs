//! Backup: export / import of the application state.
//!
//! An exported backup is a zip archive laid out as:
//!
//! ```text
//! config.json             AppConfig
//! mcp_servers.json        MCP servers created by hand (the MCP panel)
//! sub_agents.json         sub-agent runtime config + orchestration
//! agents/...              `llm` agent definitions (md, app-wide)
//! backgrounds/...         chat background photo (app-wide)
//! workspace/memory/...    workspace-scoped memory notes
//! workspace/skills/...    workspace skills (the one skills root)
//! workspace/scripts/...   run_shell script library
//! workspace/mcp/...       self-built MCP servers (evolution mode)
//! workspace/plugins/...   workspace plugins (`.data/plugins`, whole directory)
//! workspace/mcp.conf      roster of those servers (merged with mcp_servers.json)
//! workspace/skills.status workspace skill enablement + metadata
//! workspace/soul.md       the personality definition (Settings → System)
//! chat.db                 SQLite snapshot (VACUUM INTO)
//! ```
//!
//! Every `workspace/...` entry is read from (and restored into) the hidden
//! `<workspace>/.data` directory of the *active* workspace, so a backup is
//! portable across machines and workspaces. The zip layout is flat: the
//! `workspace/` prefix stands for `<workspace>/.data/`. Import applies
//! `config.json` first (which may switch the active workspace) and then
//! restores the workspace-scoped folders into the newly active workspace.
//!
//! Not in the archive: todo lists (`workspace/todos/`), the `/tmp` scratch tree
//! (composer pastes, PDF cache and the sub-agent exchange area under
//! `workspace/tmp/`) and transcript image payloads (`workspace/attachments/`).
//! They stay where they are; a restore of an older archive that still carries
//! those entries ignores them.
//!
//! Import replaces the workspace database too (see `restore_chat_db`). The
//! archive's `chat.db` is written to a staging file and opened there first, so
//! a truncated archive — or one from a version this build cannot bring up to
//! the current schema — fails before anything live is touched. The database it
//! replaces is kept beside it as `chat.before-restore-<stamp>.db`: a restore
//! swaps the whole history and there is no other way back.

use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{AppHandle, Manager};
use uuid::Uuid;
use zip::{write::FileOptions, ZipArchive, ZipWriter};

use crate::storage::StorageBackend;
use crate::{agents, apply_config, experience, mcp, AppConfig, AppState};

/// Workspace-scoped state directories that are part of a backup, as
/// `(zip name, path under <workspace>/.data)`.
///
/// Todo lists (`todos`), the `/tmp` scratch tree (`tmp` — composer pastes, the
/// PDF cache and the sub-agent exchange area in `tmp/agents`) and transcript
/// image payloads (`attachments`) are deliberately not backed up.
fn workspace_backup_dirs(workspace_dir: &Path) -> [(&'static str, PathBuf); 5] {
    [
        ("memory", crate::workspace::memory_root(workspace_dir)),
        ("skills", crate::workspace::skills_root(workspace_dir)),
        ("scripts", crate::workspace::scripts_root(workspace_dir)),
        ("mcp", crate::workspace::mcp_root(workspace_dir)),
        // Plugins are workspace-scoped state like the rest: the whole
        // directory, its state files included (`.link-token`, the bridge state
        // json), so a restore brings the plugin links back with the plugins.
        ("plugins", crate::plugins::plugins_dir(workspace_dir)),
    ]
}

// ─── Zip helpers ─────────────────────────────────────────────────────────────

fn zip_options() -> FileOptions {
    FileOptions::default().compression_method(zip::CompressionMethod::Deflated)
}

/// Write a text entry into the archive.
fn write_text_entry(
    zip: &mut ZipWriter<fs::File>,
    name: &str,
    contents: &str,
) -> Result<(), String> {
    zip.start_file(name, zip_options())
        .map_err(|e| e.to_string())?;
    zip.write_all(contents.as_bytes())
        .map_err(|e| e.to_string())
}

/// Append `path` (file, or directory recursively) to `zip` as
/// `<zip_prefix>/<path relative to base_dir>`.
fn add_path_to_zip(
    zip: &mut ZipWriter<fs::File>,
    base_dir: &Path,
    path: &Path,
    zip_prefix: &str,
) -> Result<(), String> {
    if path.is_dir() {
        for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            add_path_to_zip(zip, base_dir, &entry.path(), zip_prefix)?;
        }
        return Ok(());
    }

    if path.is_file() {
        let relative_path = path.strip_prefix(base_dir).map_err(|e| e.to_string())?;
        let entry_name = format!(
            "{zip_prefix}/{}",
            relative_path.to_string_lossy().replace('\\', "/")
        );
        zip.start_file(entry_name, zip_options())
            .map_err(|e| e.to_string())?;

        let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
        std::io::copy(&mut file, zip).map_err(|e| e.to_string())?;
    }

    Ok(())
}

/// Append an app-data tree to the archive, skipping backups and hidden entries
/// exactly like `agents::files::scan` does. `prefix` is the folder name inside
/// the zip (`agents/`, `experiences/`).
fn add_tree_to_zip(
    zip: &mut ZipWriter<fs::File>,
    prefix: &str,
    base_dir: &Path,
    dir: &Path,
) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name.contains(".bak.") {
            continue;
        }
        if path.is_dir() {
            add_tree_to_zip(zip, prefix, base_dir, &path)?;
        } else if path.is_file() {
            let relative = path.strip_prefix(base_dir).map_err(|e| e.to_string())?;
            let entry_name = format!("{prefix}{}", relative.to_string_lossy().replace('\\', "/"));
            zip.start_file(entry_name, zip_options())
                .map_err(|e| e.to_string())?;
            let mut file = fs::File::open(&path).map_err(|e| e.to_string())?;
            std::io::copy(&mut file, zip).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Resolve `relative` inside `root`, rejecting absolute paths, drive prefixes
/// and `..` components (zip-slip protection). Returns `None` when nothing is
/// left to resolve.
fn safe_join(root: &Path, relative: &str) -> Option<PathBuf> {
    let mut target = root.to_path_buf();
    let mut has_component = false;
    for component in Path::new(relative).components() {
        match component {
            Component::Normal(part) => {
                target.push(part);
                has_component = true;
            }
            Component::CurDir => {}
            Component::Prefix(_) | Component::RootDir | Component::ParentDir => return None,
        }
    }
    has_component.then_some(target)
}

// ─── Export ──────────────────────────────────────────────────────────────────

fn emit_backup_export_status(app: &AppHandle, status: &str) {
    crate::events::emit(&app, crate::events::BACKUP_EXPORT_STATUS, status.to_string());
}

fn escape_sql_string(value: &str) -> String {
    value.replace('\'', "''")
}

/// Snapshot the SQLite database with `VACUUM INTO` so the archive contains a
/// consistent copy while the app keeps its connection open.
fn backup_chat_db(state: &AppState) -> Result<PathBuf, String> {
    let backup_path = state
        .db_path()
        .with_file_name(format!("chat-export-{}.db", Uuid::new_v4()));
    let escaped_path = escape_sql_string(&backup_path.to_string_lossy());

    let db = crate::db::lock_db(&state);
    db.execute_batch(&format!("VACUUM INTO '{}';", escaped_path))
        .map_err(|e| e.to_string())?;

    Ok(backup_path)
}

/// Build the whole backup archive into `out`.
///
/// The archive is always built into a staging file first and delivered by a
/// [`crate::storage::StorageBackend`] afterwards, so the zip layout has exactly
/// one producer and the delivery (local rename, WebDAV upload) has exactly one
/// implementation.
fn build_archive(app: &AppHandle, out: &Path) -> Result<(), String> {
    let state = app.state::<AppState>();
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let file = fs::File::create(out).map_err(|e| e.to_string())?;
    let mut zip = ZipWriter::new(file);

    emit_backup_export_status(app, "Writing config.json");
    let config_json = serde_json::to_string_pretty(&crate::util::lock_recover(&state.config).clone())
        .map_err(|e| e.to_string())?;
    write_text_entry(&mut zip, "config.json", &config_json)?;

    emit_backup_export_status(app, "Writing mcp_servers.json");
    let mcp_json = serde_json::json!({ "servers": mcp::load_servers(&state.mcp_servers_path) });
    let mcp_json = serde_json::to_string_pretty(&mcp_json).map_err(|e| e.to_string())?;
    write_text_entry(&mut zip, "mcp_servers.json", &mcp_json)?;

    emit_backup_export_status(app, "Writing sub_agents.json");
    let sub_agents_json = if state.agents_config_path.exists() {
        fs::read_to_string(&state.agents_config_path).map_err(|e| e.to_string())?
    } else {
        serde_json::to_string_pretty(&agents::AgentsConfig::default()).map_err(|e| e.to_string())?
    };
    write_text_entry(&mut zip, "sub_agents.json", &sub_agents_json)?;

    // `llm` agent definitions live next to `sub_agents.json` in `agents/`.
    // Backups and hidden entries are skipped: the scanner ignores them too, so
    // copying them would only create duplicate definitions on restore.
    let agents_dir = agents::files::agents_root(&state.agents_config_path);
    if agents_dir.is_dir() {
        emit_backup_export_status(app, "Packing agents directory");
        zip.add_directory("agents/", zip_options())
            .map_err(|e| e.to_string())?;
        add_tree_to_zip(&mut zip, "agents/", &agents_dir, &agents_dir)?;
    }

    // Experience packages are app-wide state as well (`<app_data>/experiences`),
    // and they hold the only copy of a packed tool: without them a restore loses
    // every capability the model distilled. `.run`/`.archive` never travel (the
    // hidden-entry rule above), and neither does `.trust.json` — a package must
    // be re-confirmed on a machine it was restored onto.
    if let Some(app_data) = state.config_path.parent() {
        let experiences_dir = experience::root_for(app_data);
        if experiences_dir.is_dir() {
            emit_backup_export_status(app, "Packing experience packages");
            zip.add_directory("experiences/", zip_options())
                .map_err(|e| e.to_string())?;
            add_tree_to_zip(&mut zip, "experiences/", &experiences_dir, &experiences_dir)?;
        }
    }

    // The chat background photo lives next to the config
    // (`<app_data>/backgrounds`) and the config only stores its relative path,
    // so a backup without the folder would restore a setting pointing at
    // nothing.
    if let Ok(app_data) = app.path().app_data_dir() {
        let backgrounds_dir = app_data.join(crate::background::BACKGROUND_DIR);
        if backgrounds_dir.is_dir() {
            emit_backup_export_status(app, "Packing background photo");
            zip.add_directory("backgrounds/", zip_options())
                .map_err(|e| e.to_string())?;
            add_tree_to_zip(&mut zip, "backgrounds/", &backgrounds_dir, &backgrounds_dir)?;
        }
    }

    // Workspace-scoped state lives in the hidden `<workspace>/.data`
    // directory, so it is packed as `workspace/<name>/...`.
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    for (dir_name, dir_path) in workspace_backup_dirs(&workspace_dir) {
        if !dir_path.is_dir() {
            continue;
        }
        emit_backup_export_status(app, &format!("Packing workspace/{dir_name} directory"));
        let zip_prefix = format!("workspace/{dir_name}");
        zip.add_directory(format!("{zip_prefix}/"), zip_options())
            .map_err(|e| e.to_string())?;
        add_path_to_zip(&mut zip, &dir_path, &dir_path, &zip_prefix)?;
    }

    let status_path = crate::workspace::skills_status_path(&workspace_dir);
    if status_path.is_file() {
        emit_backup_export_status(app, "Packing workspace/skills.status");
        let result = (|| -> Result<(), String> {
            zip.start_file("workspace/skills.status", zip_options())
                .map_err(|e| e.to_string())?;
            let mut status_file = fs::File::open(&status_path).map_err(|e| e.to_string())?;
            std::io::copy(&mut status_file, &mut zip).map_err(|e| e.to_string())?;
            Ok(())
        })();
        result?;
    }

    // The assistant's own MCP roster travels with the workspace it belongs to
    // (the panel-owned servers stay in `mcp_servers.json` above).
    let mcp_conf_path = crate::workspace::mcp_conf_path(&workspace_dir);
    if mcp_conf_path.is_file() {
        emit_backup_export_status(app, "Packing workspace/mcp.conf");
        let result = (|| -> Result<(), String> {
            zip.start_file("workspace/mcp.conf", zip_options())
                .map_err(|e| e.to_string())?;
            let mut conf_file = fs::File::open(&mcp_conf_path).map_err(|e| e.to_string())?;
            std::io::copy(&mut conf_file, &mut zip).map_err(|e| e.to_string())?;
            Ok(())
        })();
        result?;
    }

    // The user's own definition of the persona is workspace state too: a
    // backup that restored the style rules but not the character would lose
    // the longest piece of prose in the workspace.
    let soul_path = crate::workspace::soul_path(&workspace_dir);
    if soul_path.is_file() {
        emit_backup_export_status(app, "Packing workspace/soul.md");
        let result = (|| -> Result<(), String> {
            zip.start_file("workspace/soul.md", zip_options())
                .map_err(|e| e.to_string())?;
            let mut soul_file = fs::File::open(&soul_path).map_err(|e| e.to_string())?;
            std::io::copy(&mut soul_file, &mut zip).map_err(|e| e.to_string())?;
            Ok(())
        })();
        result?;
    }

    emit_backup_export_status(app, "Exporting chat.db (sending disabled during export)");
    let chat_db_backup = backup_chat_db(&state)?;
    let db_result = (|| -> Result<(), String> {
        zip.start_file("chat.db", zip_options())
            .map_err(|e| e.to_string())?;
        let mut db_file = fs::File::open(&chat_db_backup).map_err(|e| e.to_string())?;
        std::io::copy(&mut db_file, &mut zip).map_err(|e| e.to_string())?;
        Ok(())
    })();
    let _ = fs::remove_file(&chat_db_backup);
    db_result?;

    zip.finish().map_err(|e| e.to_string())?;
    Ok(())
}

// ─── Delivery targets ────────────────────────────────────────────────────────

/// Prefix and suffix of the archives this app writes. Every archive also
/// carries a workspace tag between them
/// (`rabbit-chat-studio-<tag>-<stamp>.backup.zip`), so two workspaces sharing
/// one target never list or prune each other's archives; pruning only ever
/// deletes keys matching the current workspace's prefix and the suffix, so
/// another file that happens to live on the target is never touched.
const BACKUP_PREFIX: &str = "rabbit-chat-studio-";
const BACKUP_SUFFIX: &str = ".backup.zip";

/// Longest workspace slug allowed inside an archive name.
const WORKSPACE_SLUG_MAX: usize = 40;

/// Staging file for one export: `<app-data>/tmp/backup-<uuid>.zip`.
fn staging_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("tmp");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join(format!("backup-{}.zip", Uuid::new_v4())))
}

/// The archive-safe spelling of the workspace directory name: letters, digits
/// (any script), `.`, `-` and `_` survive (ASCII lowercased); every other
/// character collapses to one `-`; the result is trimmed and capped at
/// [`WORKSPACE_SLUG_MAX`], and an empty name falls back to `workspace`.
fn workspace_slug(workspace_dir: &Path) -> String {
    let name = workspace_dir
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut slug = String::new();
    for ch in name.chars() {
        if ch.is_alphanumeric() || matches!(ch, '.' | '-' | '_') {
            slug.push(ch);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let capped: String = slug.chars().take(WORKSPACE_SLUG_MAX).collect();
    let trimmed = capped.trim_matches('-');
    if trimmed.is_empty() {
        "workspace".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Six hex digits of FNV-1a over the normalised workspace path. It tells two
/// workspaces with the same directory name apart (`E:\ai-chat` vs
/// `D:\ai-chat`) on a shared target; the path is lowercased, `\` → `/` and
/// trailing separators dropped first, so the same workspace hashes the same
/// however the path is spelled.
fn workspace_path_digest(workspace_dir: &Path) -> String {
    let normalised = workspace_dir
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    let normalised = normalised.trim_end_matches('/');
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in normalised.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")[..6].to_string()
}

/// `<slug>-<digest>`: the part of the archive name that says which workspace
/// the archive belongs to.
fn workspace_tag(workspace_dir: &Path) -> String {
    format!(
        "{}-{}",
        workspace_slug(workspace_dir),
        workspace_path_digest(workspace_dir)
    )
}

/// The key prefix every archive of one workspace shares
/// (`rabbit-chat-studio-<tag>-`). Listing and pruning are scoped to it.
fn workspace_backup_prefix(workspace_dir: &Path) -> String {
    format!("{BACKUP_PREFIX}{}-", workspace_tag(workspace_dir))
}

/// The archive name for one export: `<prefix><timestamp>.backup.zip`. The
/// timestamp sorts lexicographically, so "newest first" is a plain string sort
/// on the key.
fn backup_file_name(prefix: &str) -> String {
    format!(
        "{prefix}{}{BACKUP_SUFFIX}",
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    )
}

/// The default file name the titlebar menu's save dialog offers:
/// `rabbit-chat-studio-<tag>.backup.zip` (no timestamp — the user picks the
/// place, and may rename it).
pub(crate) fn default_export_file_name(app: &AppHandle) -> String {
    format!(
        "{BACKUP_PREFIX}{}{BACKUP_SUFFIX}",
        workspace_tag(&current_workspace_dir(app))
    )
}

/// The live workspace directory (`AppState.workspace_dir`), cloned.
fn current_workspace_dir(app: &AppHandle) -> PathBuf {
    let state = app.state::<AppState>();
    let dir = crate::util::lock_recover(&state.workspace_dir).clone();
    dir
}

/// The backup settings currently saved.
fn backup_config(app: &AppHandle) -> crate::BackupConfig {
    let state = app.state::<AppState>();
    let backup = crate::util::lock_recover(&state.config).backup.clone();
    backup
}

/// The storage backend the saved settings select.
fn storage_for_config(app: &AppHandle) -> Result<Box<dyn crate::storage::StorageBackend>, String> {
    let cfg = backup_config(app);
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    crate::storage::storage_from_config(&cfg, &app_data)
}

/// Export to one path the user picked (titlebar menu → "Export backup…").
///
/// Same archive as every other target; the parent directory is the local
/// storage root and the picked file name the key, so the delivery goes through
/// the same atomic `.part` + rename as the configured local target.
fn export_backup(app: &AppHandle, backup_path: &Path) -> Result<(), String> {
    let parent = backup_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let name = backup_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "Backup path has no file name".to_string())?
        .to_string();
    let staging = staging_path(app)?;
    if let Err(err) = build_archive(app, &staging) {
        let _ = fs::remove_file(&staging);
        return Err(err);
    }
    let storage = crate::storage::local::LocalStorage::new(parent);
    let delivered = tauri::async_runtime::block_on(storage.put_file(&name, &staging));
    let _ = fs::remove_file(&staging);
    let entry = delivered.map_err(|e| e.message())?;
    crate::util::lock_recover(&app.state::<AppState>().logger).log(
        "INFO",
        &format!(
            "Backup saved to {} ({} bytes)",
            backup_path.display(),
            entry.size
        ),
    );
    Ok(())
}

/// Build one archive and deliver it to `storage` under `key`, then prune the
/// target down to the newest `keep` archives. `announce` drives the export
/// progress events; the automatic scheduler passes `false` so a scheduled run
/// stays out of the composer's export overlay.
async fn deliver_backup(
    app: &AppHandle,
    storage: &dyn crate::storage::StorageBackend,
    key: String,
    keep: Option<u32>,
    announce: bool,
) -> Result<crate::storage::StorageEntry, String> {
    let staging = staging_path(app)?;
    let app_for_build = app.clone();
    let staging_for_build = staging.clone();
    let built = tauri::async_runtime::spawn_blocking(move || {
        build_archive(&app_for_build, &staging_for_build)
    })
    .await
    .map_err(|e| format!("Backup export task failed: {e}"))?;
    if let Err(err) = built {
        let _ = fs::remove_file(&staging);
        return Err(err);
    }
    if announce {
        emit_backup_export_status(
            app,
            &format!(
                "Delivering backup archive ({})",
                storage.kind().as_str()
            ),
        );
    }
    let delivered = storage.put_file(&key, &staging).await;
    let _ = fs::remove_file(&staging);
    let entry = delivered.map_err(|e| e.message())?;
    if let Some(keep) = keep {
        // Prune only this workspace's archives: another workspace sharing the
        // target keeps its own prefix and is never touched.
        let prefix = workspace_backup_prefix(&current_workspace_dir(app));
        prune_backups(storage, &prefix, keep as usize).await;
    }
    Ok(entry)
}

/// The keys [`prune_backups`] would delete: the oldest archives of `prefix`
/// beyond `keep`. Keys of another workspace (or of the old un-tagged naming
/// scheme) do not start with `prefix` and are never candidates.
fn prune_candidates(
    keys: impl IntoIterator<Item = String>,
    prefix: &str,
    keep: usize,
) -> Vec<String> {
    if keep == 0 {
        return Vec::new();
    }
    let mut own: Vec<String> = keys
        .into_iter()
        .filter(|key| key.starts_with(prefix) && key.ends_with(BACKUP_SUFFIX))
        .collect();
    own.sort();
    if own.len() <= keep {
        return Vec::new();
    }
    own[..own.len() - keep].to_vec()
}

/// Delete the oldest archives of `prefix` beyond `keep` (best effort: the
/// backup itself is already delivered, so a failed prune is only logged).
async fn prune_backups(storage: &dyn crate::storage::StorageBackend, prefix: &str, keep: usize) {
    if keep == 0 {
        return;
    }
    let entries = match storage.list(prefix).await {
        Ok(entries) => entries,
        Err(err) => {
            eprintln!("[backup] prune list failed: {}", err.message());
            return;
        }
    };
    let doomed = prune_candidates(entries.into_iter().map(|entry| entry.key), prefix, keep);
    for key in doomed {
        if let Err(err) = storage.delete(&key).await {
            eprintln!("[backup] prune delete '{key}' failed: {}", err.message());
        }
    }
}

/// Run the export on a background thread and report progress through the
/// `backup-export-*` events.
pub(crate) fn spawn_backup_export(app: AppHandle, backup_path: PathBuf) {
    std::thread::spawn(move || {
        crate::events::emit(&app, crate::events::BACKUP_EXPORT_START, ());
        emit_backup_export_status(&app, "Preparing backup export...");

        match export_backup(&app, &backup_path) {
            Ok(()) => {
                crate::events::emit(&app, crate::events::BACKUP_EXPORT_DONE, ());
            }
            Err(err) => {
                crate::events::emit(&app, crate::events::BACKUP_EXPORT_ERROR, err);
            }
        }
    });
}

/// "Back up now" against the configured target (Settings → Backup), on a
/// background task, reporting through the same `backup-export-*` events.
pub(crate) fn spawn_backup_to_target(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        crate::events::emit(&app, crate::events::BACKUP_EXPORT_START, ());
        emit_backup_export_status(&app, "Preparing backup export...");
        // One backup at a time: a scheduled run that is already in flight gets
        // this manual one refused instead of two archives racing the target.
        let Some(_guard) = try_begin_backup() else {
            crate::events::emit(
                &app,
                crate::events::BACKUP_EXPORT_ERROR,
                "A backup is already running".to_string(),
            );
            return;
        };
        match backup_to_target(&app, true).await {
            Ok(entry) => {
                crate::util::lock_recover(&app.state::<AppState>().logger).log(
                    "INFO",
                    &format!("Backup delivered to {} ({} bytes)", entry.key, entry.size),
                );
                crate::events::emit(&app, crate::events::BACKUP_EXPORT_DONE, ());
            }
            Err(err) => {
                crate::events::emit(&app, crate::events::BACKUP_EXPORT_ERROR, err);
            }
        }
    });
}

async fn backup_to_target(
    app: &AppHandle,
    announce: bool,
) -> Result<crate::storage::StorageEntry, String> {
    let cfg = backup_config(app);
    let storage = storage_for_config(app)?;
    let prefix = workspace_backup_prefix(&current_workspace_dir(app));
    deliver_backup(app, storage.as_ref(), backup_file_name(&prefix), cfg.keep, announce).await
}

// ─── Automatic backup ────────────────────────────────────────────────────────

/// Set while a manual or automatic backup is running, so a scheduled run never
/// starts on top of a manual "Back up now" (or the other way round).
static BACKUP_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

/// Releases [`BACKUP_IN_FLIGHT`] when the backup task ends (success or not).
struct BackupInFlight;

impl Drop for BackupInFlight {
    fn drop(&mut self) {
        BACKUP_IN_FLIGHT.store(false, Ordering::SeqCst);
    }
}

fn try_begin_backup() -> Option<BackupInFlight> {
    if BACKUP_IN_FLIGHT.swap(true, Ordering::SeqCst) {
        None
    } else {
        Some(BackupInFlight)
    }
}

/// What the scheduler remembers between runs: when the last automatic attempt
/// happened and how it went. Its own file in the app data directory, so a
/// background backup never rewrites `config.json`.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct AutoBackupState {
    last_attempt_unix: u64,
    last_ok: bool,
    last_error: Option<String>,
}

/// The scheduler's memory as the settings panel reads it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AutoBackupStatus {
    /// Unix seconds of the last automatic attempt (`None` = never ran).
    pub last_attempt_unix: Option<u64>,
    pub last_ok: bool,
    pub last_error: Option<String>,
}

/// Is an automatic backup due? `auto_hours` of `None` / `0` switches the
/// schedule off; a target that has never been attempted is due at once.
pub(crate) fn auto_backup_due(
    now_unix: u64,
    last_attempt_unix: u64,
    auto_hours: Option<u32>,
) -> bool {
    let Some(hours) = auto_hours.filter(|hours| *hours > 0) else {
        return false;
    };
    last_attempt_unix == 0 || now_unix.saturating_sub(last_attempt_unix) >= u64::from(hours) * 3600
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

fn auto_state_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("backup-auto.json"))
}

fn read_auto_state(app: &AppHandle) -> AutoBackupState {
    let Ok(path) = auto_state_path(app) else {
        return AutoBackupState::default();
    };
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn write_auto_state(app: &AppHandle, state: &AutoBackupState) {
    let Ok(path) = auto_state_path(app) else {
        return;
    };
    let Ok(raw) = serde_json::to_string_pretty(state) else {
        return;
    };
    if let Err(err) = fs::write(&path, raw) {
        eprintln!("[backup] cannot write auto backup state: {err}");
    }
}

/// The scheduler's memory for the settings panel (`backup_auto_status`).
pub(crate) fn auto_backup_status(app: &AppHandle) -> AutoBackupStatus {
    let state = read_auto_state(app);
    AutoBackupStatus {
        last_attempt_unix: (state.last_attempt_unix > 0).then_some(state.last_attempt_unix),
        last_ok: state.last_ok,
        last_error: state.last_error,
    }
}

/// Start the automatic backup loop: one tick a minute; a run when
/// `backup.auto_hours` says one is due. Only the primary instance starts it —
/// a shadow window runs on a private config copy and would back up twice.
pub(crate) fn spawn_auto_backup_scheduler(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(60));
        loop {
            ticker.tick().await;
            if let Err(err) = auto_backup_tick(&app).await {
                if let Some(state) = app.try_state::<AppState>() {
                    crate::util::lock_recover(&state.logger)
                        .log("WARN", &format!("Auto backup tick failed: {err}"));
                }
            }
        }
    });
}

async fn auto_backup_tick(app: &AppHandle) -> Result<(), String> {
    let cfg = backup_config(app);
    let now = unix_now();
    let state = read_auto_state(app);
    if !auto_backup_due(now, state.last_attempt_unix, cfg.auto_hours) {
        return Ok(());
    }
    // A manual "Back up now" is already running: leave it to the next tick.
    let Some(_guard) = try_begin_backup() else {
        return Ok(());
    };
    let outcome = backup_to_target(app, false).await;
    let next = AutoBackupState {
        last_attempt_unix: now,
        last_ok: outcome.is_ok(),
        last_error: outcome.as_ref().err().cloned(),
    };
    write_auto_state(app, &next);
    match &outcome {
        Ok(entry) => {
            if let Some(state) = app.try_state::<AppState>() {
                crate::util::lock_recover(&state.logger).log(
                    "INFO",
                    &format!(
                        "Automatic backup delivered to {} ({} bytes)",
                        entry.key, entry.size
                    ),
                );
            }
        }
        Err(err) => {
            if let Some(state) = app.try_state::<AppState>() {
                crate::util::lock_recover(&state.logger)
                    .log("WARN", &format!("Automatic backup failed: {err}"));
            }
        }
    }
    // The settings panel refreshes its list and status on this; the payload is
    // the outcome.
    crate::events::emit(
        app,
        crate::events::BACKUP_AUTO_DONE,
        serde_json::json!({
            "ok": outcome.is_ok(),
            "key": outcome.as_ref().ok().map(|entry| entry.key.clone()),
            "error": outcome.as_ref().err().cloned(),
        }),
    );
    Ok(())
}

/// One archive on the configured target, as the settings panel lists it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct BackupFileInfo {
    pub key: String,
    pub size: u64,
    /// RFC 3339 timestamp of the last modification, when the backend reports one.
    pub modified: Option<String>,
}

/// List the backups on the configured target, newest first.
pub(crate) async fn list_backups(app: AppHandle) -> Result<Vec<BackupFileInfo>, String> {
    let storage = storage_for_config(&app)?;
    // Only this workspace's archives: another workspace sharing the target
    // keeps its own prefix and is never listed here.
    let prefix = workspace_backup_prefix(&current_workspace_dir(&app));
    let entries = storage.list(&prefix).await.map_err(|e| e.message())?;
    let mut files: Vec<BackupFileInfo> = entries
        .into_iter()
        .filter(|entry| entry.key.starts_with(&prefix) && entry.key.ends_with(BACKUP_SUFFIX))
        .map(|entry| BackupFileInfo {
            key: entry.key,
            size: entry.size,
            modified: entry
                .modified
                .map(|time| chrono::DateTime::<chrono::Utc>::from(time).to_rfc3339()),
        })
        .collect();
    // The timestamp is part of the name, so newest first is a string sort.
    files.sort_by(|a, b| b.key.cmp(&a.key));
    Ok(files)
}

/// Download one archive from the configured target and restore it through the
/// same import path a local file takes.
pub(crate) async fn restore_backup(app: AppHandle, key: String) -> Result<(), String> {
    let storage = storage_for_config(&app)?;
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("tmp");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join(format!("restore-{}.zip", Uuid::new_v4()));
    emit_backup_export_status(&app, "Downloading backup archive");
    if let Err(err) = storage.get_file(&key, &dest).await {
        let _ = fs::remove_file(&dest);
        return Err(err.message());
    }
    let app_for_import = app.clone();
    let dest_for_import = dest.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        import_backup(&app_for_import, &dest_for_import)
    })
    .await
    .map_err(|e| format!("Backup import task failed: {e}"))?;
    let _ = fs::remove_file(&dest);
    result
}

/// The settings panel's "Test connection": reachability + credentials + the
/// target directory (created when missing).
///
/// `override_config` is the form's unsaved target, so the button tests what the
/// user is looking at instead of what was last saved.
pub(crate) async fn test_backup_target(
    app: AppHandle,
    override_config: Option<crate::BackupConfig>,
) -> Result<(), String> {
    let cfg = match override_config {
        Some(cfg) => cfg,
        None => backup_config(&app),
    };
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let storage = crate::storage::storage_from_config(&cfg, &app_data)?;
    storage.probe().await.map_err(|e| e.message())
}

// ─── Import ──────────────────────────────────────────────────────────────────

/// Restore the workspace-scoped folders (`memory`, `skills`, `scripts`, `mcp`,
/// `plugins`) and the skill status file from the archive into
/// `<workspace>/.data`.
///
/// Folders present in the archive replace their on-disk counterpart; folders
/// that are absent from the archive are left untouched. Entry paths are
/// sanitized so a crafted archive cannot write outside the workspace.
fn restore_workspace_dirs(
    state: &AppState,
    archive: &mut ZipArchive<fs::File>,
) -> Result<(), String> {
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();

    for (dir_name, target_root) in workspace_backup_dirs(&workspace_dir) {
        let zip_prefix = format!("workspace/{dir_name}/");
        let entry_names: Vec<String> = (0..archive.len())
            .filter_map(|index| {
                archive
                    .by_index(index)
                    .ok()
                    .map(|entry| entry.name().to_string())
            })
            .filter(|name| name.starts_with(&zip_prefix))
            .collect();
        if entry_names.is_empty() {
            continue;
        }

        if target_root.exists() {
            fs::remove_dir_all(&target_root).map_err(|e| e.to_string())?;
        }
        fs::create_dir_all(&target_root).map_err(|e| e.to_string())?;

        for name in entry_names {
            let relative = &name[zip_prefix.len()..];
            let Some(target_path) = safe_join(&target_root, relative) else {
                continue;
            };
            if relative.ends_with('/') {
                fs::create_dir_all(&target_path).map_err(|e| e.to_string())?;
                continue;
            }
            if let Some(parent) = target_path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut entry = archive.by_name(&name).map_err(|e| e.to_string())?;
            let mut out = fs::File::create(&target_path).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
        }

        crate::util::lock_recover(&state.logger).log(
            "INFO",
            &format!("Restored workspace/{dir_name} from backup archive"),
        );
    }

    // Skill enablement lives next to the skills it describes.
    if let Ok(mut status_entry) = archive.by_name("workspace/skills.status") {
        let status_path = crate::workspace::skills_status_path(&workspace_dir);
        if let Some(parent) = status_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut contents = Vec::new();
        status_entry
            .read_to_end(&mut contents)
            .map_err(|e| e.to_string())?;
        fs::write(&status_path, contents).map_err(|e| e.to_string())?;
        crate::util::lock_recover(&state.logger).log(
            "INFO",
            "Restored workspace/skills.status from backup archive",
        );
    }

    // Assistant-built MCP roster, next to the `workspace/mcp/` scripts restored
    // above. Parsing first means a corrupt archive entry cannot make the next
    // chat fail: an unreadable roster simply resolves to "no self-built
    // servers".
    if let Ok(mut conf_entry) = archive.by_name("workspace/mcp.conf") {
        let mut contents = Vec::new();
        conf_entry
            .read_to_end(&mut contents)
            .map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&contents).to_string();
        if crate::mcp::validate_workspace_roster(&text) {
            let conf_path = crate::workspace::mcp_conf_path(&workspace_dir);
            if let Some(parent) = conf_path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::write(&conf_path, text).map_err(|e| e.to_string())?;
            state.bump_mcp_revision();
            crate::util::lock_recover(&state.logger).log(
                "INFO",
                "Restored workspace/mcp.conf from backup archive",
            );
        } else {
            crate::util::lock_recover(&state.logger)
                .log("WARN", "Ignored an unreadable workspace/mcp.conf in the backup archive");
        }
    }

    // Personality definition: plain text, written through the same helper the
    // Settings panel uses, so a blank entry deletes the file instead of leaving
    // an empty one (an empty block and no block must stay one state).
    if let Ok(mut soul_entry) = archive.by_name("workspace/soul.md") {
        let mut contents = Vec::new();
        soul_entry
            .read_to_end(&mut contents)
            .map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&contents).to_string();
        crate::workspace::write_soul(&workspace_dir, &text)?;
        crate::util::lock_recover(&state.logger).log(
            "INFO",
            "Restored workspace/soul.md from backup archive",
        );
    }

    Ok(())
}

/// Restore `agents/**/*.md` from the archive into `<app_data>/agents`.
///
/// The tree is merged (same-named files are overwritten, everything else is
/// kept) because agents are app-wide state, not a workspace snapshot. Entry
/// paths are sanitized with `safe_join`; backups are skipped because the
/// scanner ignores them.
fn restore_agent_files(
    state: &AppState,
    archive: &mut ZipArchive<fs::File>,
) -> Result<(), String> {
    let root = agents::files::agents_root(&state.agents_config_path);
    let entry_names: Vec<String> = (0..archive.len())
        .filter_map(|index| {
            archive
                .by_index(index)
                .ok()
                .map(|entry| entry.name().to_string())
        })
        .filter(|name| name.starts_with("agents/"))
        .collect();
    if entry_names.is_empty() {
        return Ok(());
    }

    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    for name in entry_names {
        let relative = &name["agents/".len()..];
        if relative.is_empty() || relative.contains(".bak.") {
            continue;
        }
        let Some(target_path) = safe_join(&root, relative) else {
            continue;
        };
        if relative.ends_with('/') {
            fs::create_dir_all(&target_path).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = target_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut entry = archive.by_name(&name).map_err(|e| e.to_string())?;
        let mut out = fs::File::create(&target_path).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
    }

    crate::util::lock_recover(&state.logger)
        .log("INFO", "Restored agents/ from backup archive");
    Ok(())
}

/// Restore `<app_data>/experiences/**` from the archive.
///
/// Merged file by file into the live store: the archive is the user's explicit
/// choice, so a same-named package is overwritten. Hidden segments and backups
/// are skipped, which also keeps a restored `.run` directory or a retired
/// `.archive` package from coming back.
fn restore_experience_files(
    state: &AppState,
    archive: &mut ZipArchive<fs::File>,
) -> Result<(), String> {
    let Some(app_data) = state.config_path.parent() else {
        return Ok(());
    };
    let root = experience::root_for(app_data);
    let entry_names: Vec<String> = (0..archive.len())
        .filter_map(|index| {
            archive
                .by_index(index)
                .ok()
                .map(|entry| entry.name().to_string())
        })
        .filter(|name| name.starts_with("experiences/"))
        .collect();
    if entry_names.is_empty() {
        return Ok(());
    }

    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    for name in entry_names {
        let relative = &name["experiences/".len()..];
        if relative.is_empty()
            || relative.contains(".bak.")
            || relative.split('/').any(|segment| segment.starts_with('.'))
        {
            continue;
        }
        let Some(target_path) = safe_join(&root, relative) else {
            continue;
        };
        if relative.ends_with('/') {
            fs::create_dir_all(&target_path).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = target_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut entry = archive.by_name(&name).map_err(|e| e.to_string())?;
        let mut out = fs::File::create(&target_path).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
    }

    crate::util::lock_recover(&state.logger)
        .log("INFO", "Restored experiences/ from backup archive");
    Ok(())
}

/// Restore `<app_data>/backgrounds/**` from the archive.
///
/// The folder is replaced rather than merged: the config in the same archive
/// names exactly one photo, and leaving the previous machine's files behind
/// would only accumulate orphans. An archive without the folder (one exported
/// before chat backgrounds existed) leaves the live files alone; the config's
/// path then simply resolves to nothing and the Settings row offers a re-pick.
fn restore_backgrounds(
    app: &AppHandle,
    state: &AppState,
    archive: &mut ZipArchive<fs::File>,
) -> Result<(), String> {
    let Ok(app_data) = app.path().app_data_dir() else {
        return Ok(());
    };
    let root = app_data.join(crate::background::BACKGROUND_DIR);
    let entry_names: Vec<String> = (0..archive.len())
        .filter_map(|index| {
            archive
                .by_index(index)
                .ok()
                .map(|entry| entry.name().to_string())
        })
        .filter(|name| name.starts_with("backgrounds/"))
        .collect();
    if entry_names.is_empty() {
        return Ok(());
    }

    if root.exists() {
        fs::remove_dir_all(&root).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;

    for name in entry_names {
        let relative = &name["backgrounds/".len()..];
        if relative.is_empty() || relative.contains(".bak.") {
            continue;
        }
        let Some(target_path) = safe_join(&root, relative) else {
            continue;
        };
        if relative.ends_with('/') {
            fs::create_dir_all(&target_path).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = target_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut entry = archive.by_name(&name).map_err(|e| e.to_string())?;
        let mut out = fs::File::create(&target_path).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
    }

    crate::util::lock_recover(&state.logger)
        .log("INFO", "Restored backgrounds/ from backup archive");
    Ok(())
}

/// `<path>-wal` / `<path>-shm` … next to `path` (`Path::with_extension` would
/// rewrite the `.db` instead of appending).
fn db_sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// Write the archive's `chat.db` beside the live one and bring it up to the
/// current schema, returning the staged file.
///
/// Opening it here — on a file nobody else has open — is what keeps a bad
/// archive harmless: `db::open_db` migrates a database written by an older
/// version in place, and rejects one that is truncated or not a database at
/// all, before it can replace anything.
fn stage_restored_db(db_path: &Path, entry: &mut dyn Read) -> Result<PathBuf, String> {
    if let Some(parent) = db_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let staged = db_path.with_file_name(format!("chat-restore-{}.db", Uuid::new_v4()));
    let write = (|| -> std::io::Result<()> {
        let mut out = fs::File::create(&staged)?;
        std::io::copy(entry, &mut out)?;
        out.sync_all()
    })();
    if let Err(err) = write {
        let _ = fs::remove_file(&staged);
        return Err(format!("无法写入临时的 chat.db：{err}"));
    }

    let opened = crate::db::open_db(&staged).map(|_| ());
    // Whatever the outcome, the staging file must not leave sidecars behind for
    // the next launch to trip over.
    for suffix in ["-wal", "-shm", "-journal"] {
        let _ = fs::remove_file(db_sidecar(&staged, suffix));
    }
    match opened {
        Ok(()) => Ok(staged),
        Err(err) => {
            let _ = fs::remove_file(&staged);
            Err(format!("备份里的 chat.db 无法打开：{err}"))
        }
    }
}

/// Consistent copy of a live database. `VACUUM INTO` reads through the open
/// connection, so the copy is whole even though the app never stops writing.
fn snapshot_db_file(db: &rusqlite::Connection, target: &Path) -> Result<(), String> {
    let _ = fs::remove_file(target);
    db.execute_batch(&format!(
        "VACUUM INTO '{}';",
        escape_sql_string(&target.to_string_lossy())
    ))
    .map_err(|e| e.to_string())
}

/// Move a staged database onto `db_path`, taking the sidecars of the file it
/// replaces with it.
fn swap_db_file(db_path: &Path, staged: &Path) -> Result<(), String> {
    let _ = fs::remove_file(db_path);
    for suffix in ["-wal", "-shm", "-journal"] {
        let _ = fs::remove_file(db_sidecar(db_path, suffix));
    }
    fs::rename(staged, db_path).map_err(|e| e.to_string())
}

/// Replace the active workspace's database with the archive's copy.
fn restore_chat_db(state: &AppState, archive: &mut ZipArchive<fs::File>) -> Result<(), String> {
    let Ok(mut entry) = archive.by_name("chat.db") else {
        // Archives from before the database was part of the export, and
        // hand-made ones: not an error, the rest of the restore still applies.
        crate::util::lock_recover(&state.logger).log(
            "WARN",
            "Backup archive carries no chat.db; the history was left as it is",
        );
        return Ok(());
    };
    let db_path = state.db_path();
    let staged = stage_restored_db(&db_path, &mut entry)?;

    // Keep the database that is about to disappear.
    let previous = db_path.with_file_name(format!(
        "chat.before-restore-{}.db",
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    ));
    let snapshot = {
        let db = crate::db::lock_db(state);
        snapshot_db_file(&db, &previous)
    };
    if let Err(err) = snapshot {
        let _ = fs::remove_file(&staged);
        return Err(format!("无法保存当前的 chat.db：{err}"));
    }

    // Let go of the file before replacing it: an open connection would keep the
    // old `-wal` alive, and Windows refuses the rename while it is held.
    {
        let mut guard = crate::db::lock_db(state);
        *guard = crate::db::open_memory_db().map_err(|e| e.to_string())?;
    }
    if let Err(err) = swap_db_file(&db_path, &staged) {
        let _ = fs::remove_file(&staged);
        // The rename is the only destructive step; put the saved copy back so
        // the app keeps a database at the path it expects.
        if !db_path.exists() {
            let _ = fs::copy(&previous, &db_path);
        }
        if let Ok(db) = crate::db::open_db(&db_path) {
            *crate::db::lock_db(state) = db;
        }
        return Err(format!("无法替换 chat.db：{err}"));
    }

    // Reopen the path the app uses from now on. If even this fails, the saved
    // copy goes back: a workspace with a database it can open beats an archive
    // that cannot be read where it landed.
    match crate::db::open_db(&db_path) {
        Ok(db) => {
            *crate::db::lock_db(state) = db;
            crate::util::lock_recover(&state.logger).log(
                "INFO",
                &format!(
                    "Restored chat.db from backup archive (previous database kept at {})",
                    previous.display()
                ),
            );
            Ok(())
        }
        Err(err) => {
            let _ = fs::rename(&previous, &db_path);
            for suffix in ["-wal", "-shm", "-journal"] {
                let _ = fs::remove_file(db_sidecar(&db_path, suffix));
            }
            if let Ok(db) = crate::db::open_db(&db_path) {
                *crate::db::lock_db(state) = db;
            }
            Err(format!("恢复后的 chat.db 无法重新打开：{err}"))
        }
    }
}
pub(crate) fn import_backup(app: &AppHandle, backup_path: &Path) -> Result<(), String> {
    let state = app.state::<AppState>();
    let file = fs::File::open(backup_path).map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|e| e.to_string())?;

    let config: AppConfig = {
        let mut config_file = archive
            .by_name("config.json")
            .map_err(|_| "missing config.json in backup archive".to_string())?;
        let mut config_json = String::new();
        config_file
            .read_to_string(&mut config_json)
            .map_err(|e| e.to_string())?;
        serde_json::from_str(&config_json).map_err(|e| e.to_string())?
    };

    apply_config(app, &state, config)?;

    if let Ok(mut agents_file) = archive.by_name("sub_agents.json") {
        let mut sub_agents_json = String::new();
        agents_file
            .read_to_string(&mut sub_agents_json)
            .map_err(|e| e.to_string())?;
        fs::write(&state.agents_config_path, sub_agents_json).map_err(|e| e.to_string())?;
    }

    // Agent definitions travel in `agents/`; merge them before the next load
    // so inline prompts from old archives can still be migrated.
    restore_agent_files(&state, &mut archive)?;
    restore_experience_files(&state, &mut archive)?;
    restore_backgrounds(app, &state, &mut archive)?;

    // MCP roster: the archive's `mcp_servers.json` replaces the local one.
    // Parsing first keeps a hand-edited/corrupt entry from bricking the next
    // startup, and the live stdio children are retired so the restored roster
    // (including the `.data/mcp` scripts restored below) takes effect on the
    // next tool call instead of keeping the old processes alive.
    if let Ok(mut mcp_file) = archive.by_name("mcp_servers.json") {
        let mut mcp_json = String::new();
        mcp_file
            .read_to_string(&mut mcp_json)
            .map_err(|e| e.to_string())?;
        if let Ok(parsed) = serde_json::from_str::<mcp::McpServersFile>(&mcp_json) {
            let json = serde_json::to_string_pretty(&parsed).map_err(|e| e.to_string())?;
            fs::write(&state.mcp_servers_path, json).map_err(|e| e.to_string())?;
            state.bump_mcp_revision();
            let app_handle = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Some(state) = app_handle.try_state::<AppState>() {
                    mcp::stop_all_stdio_processes(&state).await;
                }
            });
        } else {
            crate::util::lock_recover(&state.logger).log(
                "WARN",
                "Ignored mcp_servers.json from backup archive: not a valid servers file",
            );
        }
    }

    restore_workspace_dirs(&state, &mut archive)?;
    restore_chat_db(&state, &mut archive)?;

    // Both rosters may have just changed (app-data `mcp_servers.json` above and
    // the workspace's `mcp.conf` inside the restore). Retire the live stdio
    // children so the restored set — not the old processes with their old code
    // — answers the next tool call.
    {
        let app_handle = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Some(state) = app_handle.try_state::<AppState>() {
                mcp::stop_all_stdio_processes(&state).await;
            }
        });
    }

    // Fold legacy inline prompts into `agents/custom/` and discover any
    // definitions that are new to this machine.
    let _ = agents::load_configured_agents(&state.agents_config_path);

    crate::events::emit(&app, crate::events::BACKUP_RESTORED, ());
    crate::util::lock_recover(&state.logger).log(
        "INFO",
        &format!("Backup restored from {}", backup_path.display()),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_join_keeps_nested_paths_inside_root() {
        let root = Path::new("/workspace/memory");
        assert_eq!(
            safe_join(root, "repo/note.md"),
            Some(root.join("repo").join("note.md"))
        );
        assert_eq!(
            safe_join(root, "./repo/./note.md"),
            Some(root.join("repo").join("note.md"))
        );
    }

    #[test]
    fn safe_join_rejects_traversal_and_absolute_paths() {
        let root = Path::new("/workspace/todos");
        assert_eq!(safe_join(root, "../outside.md"), None);
        assert_eq!(safe_join(root, "a/../../outside.md"), None);
        assert_eq!(safe_join(root, "/etc/passwd"), None);
        assert_eq!(safe_join(root, ""), None);
        assert_eq!(safe_join(root, "./"), None);
    }

    /// The automatic schedule: off without an interval, due at once when it
    /// never ran, then due again exactly when the interval has elapsed.
    #[test]
    fn auto_backup_due_follows_the_interval() {
        // Off: no interval, or an explicit zero.
        assert!(!auto_backup_due(1_000, 0, None));
        assert!(!auto_backup_due(1_000, 0, Some(0)));

        // Never attempted: due immediately.
        assert!(auto_backup_due(1_000, 0, Some(6)));

        // Attempted one hour ago with a 6-hour interval: not due yet.
        let now = 10_000_000;
        let six_hours = 6 * 3600;
        assert!(!auto_backup_due(now, now - 3600, Some(6)));
        assert!(!auto_backup_due(now, now - (six_hours - 1), Some(6)));

        // Exactly the interval, and beyond it: due.
        assert!(auto_backup_due(now, now - six_hours, Some(6)));
        assert!(auto_backup_due(now, now - six_hours - 60, Some(6)));

        // A clock that jumped backwards must not make it due (saturating_sub).
        assert!(!auto_backup_due(1_000, 9_999, Some(1)));
    }

    /// The workspace part of an archive name: a readable slug plus a path
    /// digest that keeps same-named workspaces apart.
    #[test]
    fn workspace_tag_is_readable_and_path_specific() {
        assert_eq!(workspace_slug(Path::new("/work/ai-chat")), "ai-chat");
        assert_eq!(workspace_slug(Path::new("/work/我的项目")), "我的项目");
        assert_eq!(workspace_slug(Path::new("/work/My Project!")), "my-project");
        assert_eq!(workspace_slug(Path::new("/work/a  b__c.d")), "a-b__c.d");
        // No usable characters, or no directory name at all: the fallback.
        assert_eq!(workspace_slug(Path::new("/work/!!!")), "workspace");
        assert_eq!(workspace_slug(Path::new("/")), "workspace");
        // Long names are capped.
        let long = "x".repeat(80);
        assert_eq!(
            workspace_slug(Path::new(&format!("/work/{long}"))).chars().count(),
            WORKSPACE_SLUG_MAX
        );

        // Same folder name, different path: different tag.
        assert_ne!(
            workspace_tag(Path::new("E:/ai-chat")),
            workspace_tag(Path::new("D:/ai-chat"))
        );
        // Same path spelled differently (case, trailing slash): same tag.
        assert_eq!(
            workspace_tag(Path::new("E:/ai-chat")),
            workspace_tag(Path::new("e:/AI-CHAT/"))
        );
        // The digest itself ignores the separator spelling.
        assert_eq!(
            workspace_path_digest(Path::new("E:\\ai-chat")),
            workspace_path_digest(Path::new("e:/AI-CHAT/"))
        );
        assert_eq!(workspace_path_digest(Path::new("E:/ai-chat")).len(), 6);

        // The prefix carries the tag and keeps the app prefix + separator.
        let prefix = workspace_backup_prefix(Path::new("E:/ai-chat"));
        assert!(prefix.starts_with("rabbit-chat-studio-ai-chat-"));
        assert!(prefix.ends_with('-'));
    }

    /// The archive name is `<workspace prefix><timestamp>.backup.zip`.
    #[test]
    fn backup_file_name_carries_the_workspace_prefix() {
        let prefix = workspace_backup_prefix(Path::new("E:/ai-chat"));
        let name = backup_file_name(&prefix);
        assert!(name.starts_with(&prefix));
        assert!(name.ends_with(BACKUP_SUFFIX));
        // prefix + YYYYMMDD-HHMMSS (15 chars) + suffix
        assert_eq!(name.len(), prefix.len() + 15 + BACKUP_SUFFIX.len());
        let stamp = &name[prefix.len()..name.len() - BACKUP_SUFFIX.len()];
        assert!(
            stamp.chars().enumerate().all(|(index, ch)| {
                if index == 8 {
                    ch == '-'
                } else {
                    ch.is_ascii_digit()
                }
            }),
            "unexpected stamp: {stamp}"
        );
    }

    /// Pruning only ever considers the current workspace's prefix: another
    /// workspace's archives (and old un-tagged names) are left alone.
    #[test]
    fn prune_candidates_only_touches_the_current_workspace() {
        let mine = workspace_backup_prefix(Path::new("E:/ai-chat"));
        let other = workspace_backup_prefix(Path::new("D:/ai-chat"));
        let keys = vec![
            format!("{mine}20261220-100000{BACKUP_SUFFIX}"),
            format!("{mine}20261221-100000{BACKUP_SUFFIX}"),
            format!("{mine}20261222-100000{BACKUP_SUFFIX}"),
            format!("{other}20261201-100000{BACKUP_SUFFIX}"),
            format!("rabbit-chat-studio-20261201-100000{BACKUP_SUFFIX}"),
            "rabbit-chat-studio-notes.txt".to_string(),
        ];
        let doomed = prune_candidates(keys.clone(), &mine, 2);
        assert_eq!(
            doomed,
            vec![format!("{mine}20261220-100000{BACKUP_SUFFIX}")]
        );
        // Keeping everything, or keeping zero, never deletes.
        assert!(prune_candidates(keys.clone(), &mine, 3).is_empty());
        assert!(prune_candidates(keys, &mine, 0).is_empty());
    }

    /// The archive carries the curated workspace state — memory, skills,
    /// scripts, MCP servers and plugins — and each entry sits under
    /// `<workspace>/.data`. Todo lists, deliverables and image attachments are
    /// deliberately not backed up.
    #[test]
    fn workspace_backup_dirs_covers_plugins_under_data_root() {
        let workspace = Path::new("E:/ai-chat");
        let dirs = workspace_backup_dirs(workspace);
        let names: Vec<&str> = dirs.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, vec!["memory", "skills", "scripts", "mcp", "plugins"]);
        for excluded in ["todos", "deliver", "attachments"] {
            assert!(
                !names.contains(&excluded),
                "{excluded} must not be backed up"
            );
        }
        let data_root = crate::workspace::data_root(workspace);
        for (name, path) in &dirs {
            assert_eq!(path, &data_root.join(*name), "unexpected path for {name}");
        }
        assert_eq!(
            crate::plugins::plugins_dir(workspace),
            data_root.join("plugins")
        );
    }

    /// A database at `path` holding one history row with `text`.
    fn seed_db(path: &Path, text: &str) {
        let db = crate::db::open_db(path).expect("open seeded database");
        db.execute(
            "INSERT INTO history (session_id, role, content) VALUES ('s1', 'user', ?1)",
            rusqlite::params![text],
        )
        .expect("insert history row");
    }

    fn history_texts(path: &Path) -> Vec<String> {
        let db = rusqlite::Connection::open(path).expect("open database for reading");
        let mut statement = db
            .prepare("SELECT content FROM history ORDER BY id")
            .expect("prepare history query");
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .expect("query history");
        rows.map(|row| row.expect("history row")).collect()
    }

    fn scratch_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rabbit-backup-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create scratch dir");
        dir
    }

    #[test]
    fn a_restored_database_replaces_the_live_one_and_keeps_a_copy() {
        let dir = scratch_dir();
        let db_path = dir.join("chat.db");
        seed_db(&db_path, "old conversation");

        // The archive's copy: a database written by another machine.
        let archived = dir.join("archive.db");
        seed_db(&archived, "restored conversation");

        let previous = dir.join("previous.db");
        {
            let live = crate::db::open_db(&db_path).expect("open live database");
            snapshot_db_file(&live, &previous).expect("snapshot live database");
        }
        // A stale WAL beside the file being replaced must not survive the swap.
        fs::write(db_sidecar(&db_path, "-wal"), b"stale").expect("write stale wal");

        let mut entry = fs::File::open(&archived).expect("open archive entry");
        let staged = stage_restored_db(&db_path, &mut entry).expect("stage the restored database");
        swap_db_file(&db_path, &staged).expect("swap the database");

        assert_eq!(history_texts(&db_path), vec!["restored conversation"]);
        assert_eq!(history_texts(&previous), vec!["old conversation"]);
        assert!(!db_sidecar(&db_path, "-wal").exists());
        assert!(!db_sidecar(&db_path, "-shm").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_database_this_build_cannot_open_is_refused_and_dropped() {
        let dir = scratch_dir();
        let db_path = dir.join("chat.db");
        let mut entry = std::io::Cursor::new(b"definitely not sqlite".to_vec());

        assert!(stage_restored_db(&db_path, &mut entry).is_err());

        // Nothing may be left behind for the next launch to trip over.
        let leftovers: Vec<String> = fs::read_dir(&dir)
            .expect("read scratch dir")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        assert!(leftovers.is_empty(), "left behind: {leftovers:?}");
        let _ = fs::remove_dir_all(&dir);
    }
}
