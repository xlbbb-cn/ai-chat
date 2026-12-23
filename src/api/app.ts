import {
  invoke,
} from "@tauri-apps/api/core";
import {
  listen,
  UnlistenFn,
} from "@tauri-apps/api/event";
import type {
  BackupConfig,
  StartupMaintenanceState,
  UpdateInfo,
  UpdateDownloadProgress,
  NotifyGate,
  NotifyAction,
} from "../types";

/** Fetch the newest published GitHub release and compare it with this build. */
export async function checkUpdate(
  includePrerelease?: boolean,
): Promise<UpdateInfo> {
  return invoke("check_update", { includePrerelease });
}

/**
 * Download a release asset; resolves with the path it was saved to.
 *
 * `preferMirror` routes the transfer through the `gh-proxy.com` mirror (the
 * Simplified-Chinese interface does this, see `UpdatePanel`); the backend falls
 * back to the direct URL when the mirror is down.
 */
export async function downloadUpdate(
  assetName: string,
  downloadUrl: string,
  preferMirror?: boolean,
): Promise<string> {
  return invoke("download_update", { assetName, downloadUrl, preferMirror });
}

/** Open the downloaded installer with the OS default handler. */
export async function openUpdateFile(path: string): Promise<void> {
  return invoke("open_update_file", { path });
}

/** Reveal the downloaded installer in the file manager. */
export async function revealUpdateFile(path: string): Promise<void> {
  return invoke("reveal_update_file", { path });
}

/** Open the release page in the default browser. */
export async function openReleasePage(url: string): Promise<void> {
  return invoke("open_release_page", { url });
}

/** Version of the running app bundle. */
export async function getAppVersion(): Promise<string> {
  return invoke("get_app_version");
}

/** Subscribe to update download progress events. */
export async function onUpdateDownloadProgress(
  cb: (progress: UpdateDownloadProgress) => void,
): Promise<UnlistenFn> {
  return listen<UpdateDownloadProgress>("update-download-progress", (e) =>
    cb(e.payload),
  );
}

/**
 * Where the launch-time database pass stands.
 *
 * Subscribe first, then read this: the pass starts in `setup` and can already
 * be running by the time the webview exists, so the event alone would miss the
 * phase it is in. A rejection here means `AppState` is not managed yet — retry
 * once, and treat `idle` as the safe reading (the event still arrives when the
 * pass starts).
 */
export async function getStartupMaintenanceState(): Promise<StartupMaintenanceState> {
  return invoke("get_startup_maintenance_state");
}

/** Follow the launch pass: `checking` → `compacting` → `done` / `deferred`. */
export async function onStartupMaintenance(
  cb: (state: StartupMaintenanceState) => void,
): Promise<UnlistenFn> {
  return listen<StartupMaintenanceState>("startup-maintenance", (e) =>
    cb(e.payload),
  );
}

// ─── Delay timers ────────────────────────────────────────────────────────────

/**
 * Raise the desktop notification card (`notify.rs`): the pre-created `notify`
 * window shows the title / body at the screen's bottom-right. Never awaited
 * by the turn that raised it — a notification failure must not fail the turn.
 *
 * `sessionId` names the conversation the card is about: clicking the card
 * brings it to the front, so a reply that settled in a conversation the user
 * had already left does not drop them onto whatever was open before. Omitted
 * (a card raised by a plugin, which has no conversation) the click only
 * restores the window.
 *
 * `gate` names the blocked wait the card can answer in place and `actions`
 * are its buttons (`notifyGate.ts` decides which asks qualify; a failed turn
 * passes its own Retry). Both omitted, the card is the plain click-to-open
 * toast. The card joins the stack — up to three, bottom-right, oldest on top.
 */
export async function showNotifyCard(
  title: string,
  body: string,
  kind: string,
  sessionId?: string,
  gate?: NotifyGate,
  actions?: NotifyAction[],
): Promise<void> {
  await invoke("show_notify_card", {
    title,
    body,
    kind,
    sessionId: sessionId ?? null,
    gate: gate ?? null,
    actions: actions && actions.length > 0 ? actions : null,
  });
}

/**
 * Take one card off the stack: its own timer ran out, it was answered, or the
 * gate it spoke for closed. The window shrinks to what is left.
 */
export async function dismissNotifyCard(cardId: number): Promise<void> {
  await invoke("dismiss_notify_card", { cardId });
}

/**
 * A card's turn action (the failed turn's Retry): the backend brings the main
 * window back and hands the conversation to the webview, which runs the same
 * retry its own failed-message button does.
 */
export async function notifyTurnAction(
  sessionId: string | null,
  action: string,
): Promise<void> {
  await invoke("notify_turn_action", { sessionId, action });
}

/**
 * A fired timer's alarm card: put the same prompt back on the clock ten
 * minutes out. The timer has already resumed its conversation, so this is a
 * second nudge, not a delay of the first.
 */
export async function snoozeTimer(timerId: string): Promise<void> {
  await invoke("snooze_timer", { timerId });
}

/**
 * A click on the card: the backend has already brought the main window back,
 * and this hands over the conversation the card named. The frame opens it
 * exactly like the history list does — from the stored rows, or by
 * re-attaching a turn that is still running.
 */
export async function onNotifyOpenSession(
  cb: (sessionId: string) => void,
): Promise<UnlistenFn> {
  return listen<{ session_id: string }>("notify-open-session", (e) =>
    cb(e.payload.session_id),
  );
}

/**
 * A plugin's `ui.*` verb (`plugins/bridge/ui.rs`): the bridge has already
 * checked the arguments; the window only acts. One listener for all three
 * verbs, because they are one event with a discriminant.
 */
export type PluginUiCommand =
  | { verb: "open_session"; plugin: string; session_id: string }
  | { verb: "open_panel"; plugin: string; panel: string }
  | { verb: "toast"; plugin: string; text: string; tone: "info" | "warning" };

export async function onPluginUi(
  cb: (cmd: PluginUiCommand) => void,
): Promise<UnlistenFn> {
  return listen<PluginUiCommand>("plugin-ui", (e) => {
    const p = e.payload;
    // The bridge emits well-formed payloads; the guard is for a payload that
    // reached this window from anywhere else.
    if (p && typeof p.verb === "string" && typeof p.plugin === "string") cb(p);
  });
}

/** Open the app data directory in the OS file manager. */
export async function openAppDataDir(): Promise<void> {
  return invoke("app_open_data_dir");
}

/** Open the active workspace directory in the OS file manager. */
export async function openWorkspaceDir(): Promise<void> {
  return invoke("app_open_workspace_dir");
}

/** Open `<workspace>/.data/tmp` — the composer/PDF scratch area. */
export async function openWorkspaceTmpDir(): Promise<void> {
  return invoke("app_open_workspace_tmp_dir");
}

/** Open `<workspace>/.data/deliver` — the root of all session deliverables. */
export async function openDeliverablesDir(): Promise<void> {
  return invoke("app_open_ws_data_dir");
}

/** Open `<workspace>/.data/deliver/<session-id>` — this chat's deliverables. */
export async function openSessionDeliverDir(sessionId: string): Promise<void> {
  return invoke("app_open_session_deliver_dir", { sessionId });
}

/** Open `<app_data>/agents` (the `llm` agent definition folder). */
export async function openAgentsDir(): Promise<void> {
  return invoke("app_open_agents_dir");
}

/** Open the GitHub new-issue page in the system browser. */
export async function openIssuePage(): Promise<void> {
  return invoke("app_open_issue_page");
}

/**
 * Read a user-picked Markdown file and hand it to the built-in editor
 * (`markdown-edit-open` / `markdown-edit-error` events).
 */
export async function openMarkdownFile(path: string): Promise<void> {
  return invoke("app_open_markdown", { path });
}

export async function saveMarkdownFile(
  path: string,
  content: string,
): Promise<void> {
  return invoke("save_markdown_file", { path, content });
}

/** Export the backup archive to a path the caller picked. */
export async function exportBackupTo(path: string): Promise<void> {
  return invoke("app_export_backup", { path });
}

/** Restore a backup archive from a path the caller picked. */
export async function importBackupFrom(path: string): Promise<void> {
  return invoke("app_import_backup", { path });
}

/** One archive on the configured backup target (`backup_list`). */
export interface BackupFileInfo {
  key: string;
  size: number;
  /** RFC 3339 modification time, when the backend reports one. */
  modified?: string | null;
}

/**
 * "Back up now" against the configured target (Settings → Backup). Returns as
 * soon as the export starts; progress and the outcome arrive as
 * `backup-export-*` events.
 */
export async function backupRunNow(): Promise<void> {
  return invoke("backup_run_now");
}

/** The archives on the configured target, newest first. */
export async function backupList(): Promise<BackupFileInfo[]> {
  return invoke("backup_list");
}

/** Download one archive from the configured target and restore it. */
export async function backupRestoreRemote(key: string): Promise<void> {
  return invoke("backup_restore_remote", { key });
}

/**
 * Reachability + credentials check for the target. `backup` is the settings
 * form's current (possibly unsaved) target; omit it to test the saved one.
 */
export async function backupTestConnection(backup?: BackupConfig): Promise<void> {
  return invoke("backup_test_connection", { backup });
}

/** The automatic backup scheduler's memory (`backup_auto_status`). */
export interface AutoBackupStatus {
  /** Unix seconds of the last automatic attempt, or null when it never ran. */
  last_attempt_unix?: number | null;
  last_ok: boolean;
  last_error?: string | null;
}

/** When the last automatic backup ran and how it went. */
export async function backupAutoStatus(): Promise<AutoBackupStatus> {
  return invoke("backup_auto_status");
}

/**
 * Write a standalone HTML document to `outPath` as a PDF.
 *
 * Printing happens in Rust with a headless Chromium: the webview can lay the
 * document out but cannot write a PDF file. Rejects with `NO_PDF_ENGINE` when
 * no browser is installed.
 */
export async function exportPdf(
  html: string,
  outPath: string,
): Promise<string> {
  return invoke("app_export_pdf", { html, outPath });
}

// ─── App menu (custom titlebar) ──────────────────────────────────────────────

export async function getInteraction(
  id: number,
): Promise<InteractionLogDetail> {
  return invoke("get_interaction", { id });
}

export async function listInteractions(
  sessionId: string,
): Promise<InteractionLogRecord[]> {
  return invoke("list_interactions", { sessionId });
}

export interface InteractionLogRecord {
  id: number;
  session_id: string;
  interaction_type: string;
  timestamp: string;
  actor: string;
  action_name: string;
  error_message: string;
  duration_ms: number;
  input_preview: string;
  output_preview: string;
  /** Metadata JSON (`"{}"` when absent); `llm_api` rows carry the cache-hit metrics. */
  metadata: string;
}

export interface InteractionLogDetail {
  id: number;
  session_id: string;
  interaction_type: string;
  timestamp: string;
  actor: string;
  action_name: string;
  input_data: string;
  output_data: string;
  error_message: string;
  duration_ms: number;
  metadata: string;
}

/**
 * One tool's traffic inside a session (Monitor → session report ranking).
 * Mirrors `ToolUsageStat` in `src-tauri/src/db.rs`.
 */
export interface ToolUsageStat {
  name: string;
  calls: number;
  /** Calls that ended in a `tool_error` / `mcp_call` row. */
  failures: number;
  duration_ms: number;
}

/**
 * Aggregated analysis of one chat session, rendered in the Monitor panel's
 * bottom strip. Mirrors `SessionStats` in `src-tauri/src/db.rs`.
 */
export interface SessionStats {
  requests: number;
  failed_requests: number;
  prompt_tokens: number;
  completion_tokens: number;
  /** Prompt tokens served from the provider cache — the report's "hit" amount. */
  hit_tokens: number;
  /** Prompt tokens processed from scratch (`prompt_tokens - hit_tokens`). */
  miss_tokens: number;
  /** Requests that reported cache metrics at all (`0` hit ≠ no feedback). */
  cache_reported_requests: number;
  cache_hit_requests: number;
  /** Prompt tokens of the newest successful request — the context in use. */
  context_tokens: number;
  /** Context window of the model behind it (`0` = unknown). */
  context_window: number;
  tool_calls: number;
  tool_failures: number;
  llm_errors: number;
  /** Interaction rows recorded for the session, all types. */
  interactions: number;
  total_request_ms: number;
  total_tool_ms: number;
  /** Rounds that streamed a thinking phase before answering. */
  reasoning_requests: number;
  /** Summed thinking phase of those rounds (ms). */
  reasoning_ms_total: number;
  /** Rounds that reported a first-token latency, and its total (ms). */
  first_token_requests: number;
  first_token_ms_total: number;
  tools: ToolUsageStat[];
}

/** Session analysis report: token usage, cache hit/miss, context and tools. */
export async function getSessionStats(
  sessionId: string,
): Promise<SessionStats> {
  return invoke("get_session_stats", { sessionId });
}
