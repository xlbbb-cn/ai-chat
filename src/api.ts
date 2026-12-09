import { Channel, invoke } from "@tauri-apps/api/core";
import { listen, UnlistenFn } from "@tauri-apps/api/event";
import { compactAttachmentsForDb } from "./attachments";
import { isPacingEnabled, TokenPacer } from "./pacing";
import type {
  AppConfig,
  Attachment,
  ArchivedSkill,
  ChatBackground,
  EvolutionMemoryEntry,
  InstanceInfo,
  Message,
  MessageContent,
  ModelMetadata,
  InjectionProbe,
  UserInjectionReport,
  Skill,
  McpServer,
  McpLogEntry,
  SubAgent,
  AgentMention,
  AgentOrchestration,
  AgentTaskEvent,
  AgentMissionSnapshot,
  AgentBusMessage,
  DeliverableBatch,
  CliProbe,
  CloudProbe,
  KeyValue,
  SkillsStatus,
  ServeProcessInfo,
  SavedFigure,
  SleepLockState,
  TimerEntry,
  BackgroundTaskState,
  EvolutionMaintenanceState,
  StartupMaintenanceState,
  GlassEffect,
  TodoListSummary,
  TodoAskAnswer,
  TodoAskRequest,
  ConfirmRequest,
  ToolCallOutcome,
  TurnUsageMeta,
  UpdateInfo,
  UpdateDownloadProgress,
  WorkspaceFileEntry,
  WorkspaceFileRange,
  WorkspaceHistoryEntry,
  RequestHeader,
  PluginView,
  PluginManagerState,
  PluginExportReport,
  PluginImportReport,
  PluginConfigView,
  PluginIpcPolicy,
  PluginLogEntry,
  PluginBusRecord,
} from "./types";

export async function getConfig(): Promise<AppConfig> {
  return invoke("get_config");
}

/**
 * Copy the photo the user picked into `<app_data>/backgrounds/` and make it the
 * chat transcript background.
 *
 * The choice is persisted immediately (the background row is a preference, not
 * a staged Settings field), and the previous photo is deleted once the new path
 * is stored. Returns the app-data-relative path plus a `data:` URL for the
 * preview.
 */
export async function setChatBackground(
  sourcePath: string,
): Promise<ChatBackground> {
  return invoke("set_chat_background", { sourcePath });
}

/**
 * Use the wallpaper bundled with the app. The bytes are embedded in the
 * backend, so this needs no file picker and works on a fresh install.
 */
export async function useDefaultChatBackground(): Promise<ChatBackground> {
  return invoke("use_default_chat_background");
}

/** Remove the stored background photo: config field first, then the file. */
export async function clearChatBackground(): Promise<void> {
  return invoke("clear_chat_background");
}

/**
 * The stored background as a `data:` URL, or `null` when none is configured or
 * the file has gone missing (for example a backup restored without its folder).
 */
export async function readChatBackground(): Promise<string | null> {
  return invoke("read_chat_background");
}

/**
 * Which window the backend is: the primary that owns the shared config, or a
 * shadow running on a temporary copy for this window only.
 */
export async function getInstanceInfo(): Promise<InstanceInfo> {
  return invoke("get_instance_info");
}

/**
 * Whether the running binary is a debug build (`debug_assertions`). The backend
 * logger writes nothing in a release build, so Settings → Debug hides the
 * log-output switch there (`is_debug_build` in `src-tauri/src/logger.rs`).
 */
export async function isDebugBuild(): Promise<boolean> {
  return invoke("is_debug_build");
}

export async function confirmCommand(
  requestId: string,
  confirmed: boolean,
  opts?: { username?: string; password?: string },
): Promise<void> {
  return invoke("confirm_command", {
    requestId,
    confirmed,
    username: opts?.username,
    password: opts?.password,
  });
}

export async function getWorkspaceDir(): Promise<string> {
  return invoke("get_workspace_dir");
}

/**
 * Switch the workspace in place — the titlebar workspace indicator.
 *
 * Unlike the Settings form (which stages `workspace_dir` until "Save Changes"),
 * this applies immediately and touches only that one field. `null` restores the
 * default (app-data) workspace. Returns the resolved path, and the backend
 * emits `workspace-changed`, so the rest of the UI reloads on its own. Refused
 * while a turn is streaming.
 */
export async function setWorkspaceDir(
  workspaceDir: string | null,
): Promise<string> {
  return invoke("set_workspace_dir", { workspaceDir });
}

/** The workspaces the titlebar switcher offers, newest first. */
export async function getWorkspaceHistory(): Promise<WorkspaceHistoryEntry[]> {
  return invoke("workspace_history_entries");
}

/**
 * Remove one workspace from the titlebar switcher's list. List-only: the
 * folder, its `.data` state and its chat database are untouched, and picking
 * the folder again re-adds it. The active workspace cannot be removed.
 */
export async function forgetWorkspace(workspacePath: string): Promise<void> {
  return invoke("forget_workspace", { workspacePath });
}

/**
 * Files the composer's `@` mention popup can offer (hidden files and
 * `.gitignore`d entries are already filtered out by the backend).
 */
export async function listWorkspaceFiles(): Promise<WorkspaceFileEntry[]> {
  return invoke("list_workspace_files");
}

/**
 * Read a workspace text file, optionally sliced to a 1-based line range:
 * `startLine`/`endLine` both set → that range, `endLine` omitted → to EOF.
 */
export async function readWorkspaceFileRange(
  path: string,
  opts?: { startLine?: number; endLine?: number },
): Promise<WorkspaceFileRange> {
  return invoke("read_workspace_file_range", {
    path,
    startLine: opts?.startLine ?? null,
    endLine: opts?.endLine ?? null,
  });
}

/** Base64 payload of an image/binary workspace file (attached whole). */
export async function readWorkspaceFileBytes(path: string): Promise<string> {
  return invoke("read_workspace_file_bytes", { path });
}

/**
 * Store one file pasted into the composer (`Ctrl+V`, or a drop of file bytes)
 * under `<workspace>/.data/tmp/` and return its workspace-relative path.
 *
 * The path is what the composer inserts as an `@.data/tmp/…` mention, so the
 * file is attached by the normal mention pipeline when the turn is sent — no
 * separate attachment channel, and nothing typed by the user is turned into
 * HTML.
 */
export async function savePastedFile(
  name: string,
  dataBase64: string,
): Promise<string> {
  return invoke("save_pasted_file", { name, dataBase64 });
}

/**
 * Copy files dropped onto the composer (real OS paths, from Tauri's native
 * drag-drop event) into `<workspace>/.data/tmp/`.
 *
 * `imported` holds the workspace-relative paths of the copies that were made
 * (the composer turns them into `@.data/tmp/…` mentions) and `problems` holds one
 * line per refused path — a folder, an oversized file, an unreadable one — so a
 * partial drop still attaches what arrived.
 */
export interface ImportedWorkspacePaths {
  imported: string[];
  problems: string[];
}

export async function importWorkspacePaths(
  paths: string[],
): Promise<ImportedWorkspacePaths> {
  return invoke("import_workspace_paths", { paths });
}

/**
 * Write one rendered figure into `<workspace>/figures/`.
 *
 * `pngBase64` is the rasterised image without the `data:` prefix (the backend
 * rejects anything that is not a PNG), and `id` is the file-name stem: the
 * model's `#name` when it gave one, else `fig-<n>`.
 */
export async function saveFigure(request: {
  id: string;
  pngBase64: string;
}): Promise<SavedFigure> {
  return invoke("save_figure", {
    id: request.id,
    pngBase64: request.pngBase64,
  });
}

/** Open `<workspace>/figures` in the OS file manager. */
export async function openFiguresDir(): Promise<void> {
  return invoke("app_open_figures_dir");
}

/**
 * Open one `webbrowse` destination in the user's browser.
 *
 * The backend re-validates: only `http(s)`, no credentials, no whitespace. A
 * card that reaches this call has already been checked in `linkTarget.ts`; this
 * is the copy that decides, because the model wrote the URL.
 */
export async function openWebTarget(url: string): Promise<void> {
  return invoke("open_web_target", { url });
}

/**
 * Open (or reveal) one workspace file from a `webfile` card.
 *
 * `open` hands the file to the OS default handler, and is refused for anything
 * that would *run* (`.exe`, `.bat`, `.ps1`, …); `reveal` selects it in the file
 * manager instead, which is what a refused file falls back to.
 */
export async function openWorkspaceTarget(
  path: string,
  mode: "open" | "reveal",
): Promise<void> {
  return invoke("open_workspace_target", { path, mode });
}

/**
 * Which of a batch of reply paths resolve to an existing workspace file.
 *
 * The reply's path chips are rendered before anyone clicks them; this is the
 * batch check that keeps a chip from promising a file the sandbox cannot
 * locate. A `false` renders as plain text, so a citation that went stale (or
 * was never a path at all) reads as prose instead of a dead link.
 */
export async function statWorkspacePaths(paths: string[]): Promise<boolean[]> {
  return invoke("stat_workspace_paths", { paths });
}

/**
 * Read one workspace image as a complete `data:` URL, for a local `![](path)`
 * in a reply.
 *
 * The backend re-validates: the path resolves inside the workspace (absolute
 * and `..`-climbing spellings included), the extension is an image type, and
 * the file fits under the size cap. A refusal falls back to the alt text, so a
 * reply never shows a broken glyph.
 */
export async function readWorkspaceImage(path: string): Promise<string> {
  return invoke("read_workspace_image", { path });
}

/**
 * Write one dynamic figure into `<workspace>/figures/<id>.html`.
 *
 * A `<html-fig>` is the one figure kind with no single frame to rasterise, so
 * the file is the figure itself: a standalone document (tokens baked, CSP in
 * place) that opens — and animates — in any browser.
 */
export async function saveFigureHtml(request: {
  id: string;
  html: string;
}): Promise<SavedFigure> {
  return invoke("save_figure_html", { id: request.id, html: request.html });
}

/**
 * Markdown of one PDF mention (`@paper.pdf#2`).
 *
 * The page range is converted in-process by the `pdf2md-rs` library and cached
 * under `<workspace>/.data/tmp/pdf/`; `markdown` is what goes into the prompt
 * and `path` is where the full conversion stayed on disk.
 */
export interface PdfMentionResult {
  markdown: string;
  /** Workspace-relative path of the cached Markdown. */
  path: string;
  /** 1-based first converted page. */
  start_page: number;
  /** 1-based last converted page (clamped to the document). */
  end_page: number;
  total_pages: number;
  /** The page range or the prompt budget dropped content. */
  truncated: boolean;
}

/** One progress tick of a PDF mention conversion, streamed while it runs. */
export interface PdfMentionProgress {
  /**
   * Pipeline stage: `reading`, `extracting`, `analysing`, `parsing`,
   * `cleaning`, `rendering` or `done`.
   */
  stage: string;
  /** Page being worked on; 0 outside the per-page stages. */
  page: number;
  /** Pages in the requested range; 0 outside the per-page stages. */
  total: number;
  /** Overall completion, 0–100, as the library computes it. */
  percent: number;
}

/**
 * Render the page range of a workspace PDF (`#2`, `#2-5`, `#2-`) to Markdown.
 *
 * Omitted bounds mean "no range in the mention": the backend then converts a
 * bounded preview (60 pages) instead of a whole book; `endPage` omitted *with*
 * a `startPage` means "to the last page".
 *
 * `onProgress` receives the conversion's ticks (`page 12 of 30`, then the
 * finishing stages) over a Tauri channel while the command runs on a blocking
 * thread — the composer has nothing else to show during that wait.
 */
export async function convertPdfMention(
  path: string,
  opts?: { startPage?: number; endPage?: number },
  onProgress?: (update: PdfMentionProgress) => void,
): Promise<PdfMentionResult> {
  const progress = new Channel<PdfMentionProgress>();
  progress.onmessage = (update) => onProgress?.(update);
  return invoke("convert_pdf_mention", {
    path,
    startPage: opts?.startPage ?? null,
    endPage: opts?.endPage ?? null,
    onProgress: progress,
  });
}

/**
 * One converted document (`docx`, `odt`, `pptx`, `xlsx`).
 *
 * Same shape as {@link PdfMentionResult} with a *unit* instead of a page: what
 * `#N` counts depends on the container — a paragraph in Word/ODT, a slide in a
 * deck, a sheet in a workbook — and `unit` carries the word so the composer can
 * label the number the user actually typed.
 */
export interface DocumentMentionResult {
  markdown: string;
  /** Workspace-relative path of the cached Markdown. */
  path: string;
  /** Container that was read: `docx`, `odt`, `pptx` or `xlsx`. */
  format: string;
  /**
   * What `start_unit`/`end_unit` count. A built-in converter answers
   * `paragraph` / `slide` / `sheet`; a parser plugin answers whatever its
   * manifest declared, so this is not a closed union.
   */
  unit: string;
  /** 1-based first converted unit. */
  start_unit: number;
  /** 1-based last converted unit (clamped to the document). */
  end_unit: number;
  total_units: number;
  /** The unit range or the prompt budget dropped content. */
  truncated: boolean;
}

/**
 * Lift one range of a workspace document out as Markdown (`#2`, `#2-5`, `#2-`).
 *
 * Omitting both bounds converts the whole document; the backend cuts it at the
 * prompt budget and names the cache file in a provenance comment, exactly like
 * a PDF mention. `onProgress` streams the same tick shape as
 * {@link convertPdfMention} — one progress line serves both in the composer.
 */
export async function convertDocumentMention(
  path: string,
  opts?: { startUnit?: number; endUnit?: number },
  onProgress?: (update: PdfMentionProgress) => void,
): Promise<DocumentMentionResult> {
  const progress = new Channel<PdfMentionProgress>();
  progress.onmessage = (update) => onProgress?.(update);
  return invoke("convert_document_mention", {
    path,
    startUnit: opts?.startUnit ?? null,
    endUnit: opts?.endUnit ?? null,
    onProgress: progress,
  });
}

/**
 * One extension the backend can turn into Markdown, and what `#N` counts there.
 *
 * The list is the backend registry (`doc_mentions.rs`): the four built-ins plus
 * every `converters` entry an enabled parser plugin declared. The composer keeps
 * a copy (`src/attachments.ts`, because the `@` popup cannot await) and re-reads
 * it at startup and on return from the plugin manager window.
 */
export interface ConvertibleExtension {
  /** Extension, lowercase, no dot. */
  extension: string;
  /** What `#N` counts: `paragraph`, `slide`, `sheet`, or a plugin's own word. */
  unit: string;
}

/**
 * Which `@file` extensions the backend can convert right now.
 *
 * Cheap enough to re-read whenever the plugin set may have changed: it loads the
 * plugin manifests and reads declared converters, nothing is started.
 */
export async function convertibleExtensions(): Promise<ConvertibleExtension[]> {
  return invoke("convertible_extensions");
}

export async function saveConfig(config: AppConfig): Promise<void> {
  return invoke("save_config", { config });
}

/**
 * The active workspace's personality definition
 * (`<workspace>/.data/soul.md`). A workspace that never set one reads as the
 * empty string.
 */
export async function readSoul(): Promise<string> {
  return invoke("read_soul");
}

/** Write the personality definition; blank content deletes the file. */
export async function saveSoul(content: string): Promise<void> {
  return invoke("save_soul", { content });
}

/**
 * Store (or clear with `null`) the context window for one model id.
 *
 * Shared per model: every sub-agent that runs the model uses the same value.
 * Clearing it falls back to the built-in default (128K for sub-agents).
 */
export async function setModelContextLength(
  model: string,
  contextLength: number | null,
): Promise<void> {
  return invoke("set_model_context_length", { model, contextLength });
}

/**
 * Apply the window-level backdrop behind a frosted-glass level.
 *
 * The desktop seen through the window is blurred by the compositor, not by CSS:
 * Mica on Windows 11, Acrylic on Windows 10, an `NSVisualEffectView` sheet
 * behind the frame on macOS. Returns the kind now in effect, or `null` when the
 * platform has no backdrop — the caller writes it to `<html data-vibrancy>`,
 * which is the only switch that turns the translucent window tokens on
 * (`src/App.css`). A `null` answer therefore keeps the app on its opaque canvas
 * rather than over a raw, unblurred desktop.
 */
export async function setWindowVibrancy(
  level: GlassEffect,
  dark: boolean,
): Promise<WindowVibrancy | null> {
  return invoke("set_window_vibrancy", { level, dark });
}

/** Native backdrop actually applied to the window. */
export type WindowVibrancy = "mica" | "acrylic" | "vibrancy";

/**
 * One entry of the remote `/models` listing.
 * `context_length` is only present when the provider reports a context
 * window (OpenRouter, Groq, vLLM, LM Studio…); OpenAI's own endpoint
 * does not — set it manually in Settings in that case.
 */
export interface RemoteModel {
  id: string;
  context_length?: number;
}

/**
 * Ask an endpoint for its `/models` listing.
 *
 * The settings panel passes the values currently in its form, so an API key can
 * be tried before it is saved; omitting them falls back to the saved config.
 * Nothing is written back either way.
 */
export async function fetchModels(endpoint?: {
  apiBaseUrl?: string;
  apiKey?: string;
  customHeaders?: RequestHeader[];
}): Promise<RemoteModel[]> {
  return invoke("fetch_models", {
    apiBaseUrl: endpoint?.apiBaseUrl ?? null,
    apiKey: endpoint?.apiKey ?? null,
    customHeaders: endpoint?.customHeaders ?? null,
  });
}

/**
 * Model capability catalogue (tools / reasoning / vision / files, context
 * windows, max output …) merged from three public feeds: `models.dev`,
 * OpenRouter and `basellm/llm-metadata` (in that priority order). Entries are
 * returned unfiltered — match them
 * against the remote model ids with `matchModelMetadata` from
 * `utils/modelMetadata`.
 *
 * The backend persists the merged catalogue in `<app_data>/model_metadata.json`
 * and re-downloads it weekly, serving the file (even a stale one) when the
 * network is down; pass `force` to bypass both caches.
 */
export async function fetchModelMetadata(
  force = false,
): Promise<ModelMetadata[]> {
  return invoke("fetch_model_metadata", { force });
}

/**
 * Probe an endpoint for a hidden system prompt / tool list.
 *
 * Sends one `hello` request with no system message and no tools, `max_tokens:
 * 1`, and reads the reported `prompt_tokens`. When the count deviates (or
 * `includeDump` is set) a second request asks the model to repeat, verbatim,
 * the instructions it received and to name every tool it can call — both
 * requests declare zero tools, so a non-empty list is injected.
 *
 * The settings panel passes the values currently in its form, so unsaved
 * fields can be checked; omitting them falls back to the saved config.
 */
export async function runInjectionProbe(endpoint?: {
  apiBaseUrl?: string;
  apiKey?: string;
  model?: string;
  customHeaders?: RequestHeader[];
  includeDump?: boolean;
}): Promise<InjectionProbe> {
  return invoke("run_injection_probe", {
    apiBaseUrl: endpoint?.apiBaseUrl ?? null,
    apiKey: endpoint?.apiKey ?? null,
    model: endpoint?.model ?? null,
    customHeaders: endpoint?.customHeaders ?? null,
    includeDump: endpoint?.includeDump ?? false,
  });
}

/**
 * Per-request injection accounting of one conversation: the last `limit`
 * requests with their user-character counts, local estimates and the residual
 * between the provider's reported prompt-token growth and the estimate.
 */
export async function getUserInjectionReport(
  sessionId: string,
  options?: { limit?: number; threshold?: number },
): Promise<UserInjectionReport> {
  return invoke("get_user_injection_report", {
    sessionId,
    limit: options?.limit ?? null,
    threshold: options?.threshold ?? null,
  });
}

export async function listSkills(): Promise<Skill[]> {
  return invoke("list_skills");
}

/**
 * Global experience packages — `<app_data>/experiences/<slug>/`.
 *
 * These are *not* skills: they never appear in `list_skills`, the workspace
 * `.data/skills` folder, the script library or the MCP roster. A package
 * bundles a guide plus executable tools and is only reachable through the
 * `experience` tool while self-evolution mode is on.
 */
/** What a package needs on the machine that runs it (recorded at pack time). */
export interface ExperienceRequires {
  tools: string[];
  packages: Record<string, string[]>;
  notes: string;
  checked: string;
}

export interface ExperienceRow {
  slug: string;
  title: string;
  state: string;
  when: string[];
  tools: string[];
  has_guide: boolean;
  fingerprint: string;
  dir: string;
  source_workspace: string;
  requires: ExperienceRequires;
  /** Pre-rendered `tools: … | python: …` line, so the row needs no formatting logic. */
  requires_summary: string;
  /** Script file names the package ships in `scripts/`. */
  scripts: string[];
  /** Which parts `experience install` already copied into the current workspace. */
  installed: { skill: boolean; scripts: string[]; mcp: boolean; plugin: boolean };
}

export interface ExperienceRegistry {
  store: string;
  experiences: ExperienceRow[];
}

export async function listExperiences(): Promise<ExperienceRegistry> {
  return invoke("list_experiences");
}

/** Archive a package (moved under `<store>/.archive/`, never deleted). */
export async function deleteExperience(slug: string): Promise<void> {
  return invoke("delete_experience", { slug });
}

export async function saveSkill(skill: Skill): Promise<void> {
  return invoke("save_skill", { skill });
}

export async function deleteSkill(name: string): Promise<void> {
  return invoke("delete_skill", { name });
}

/**
 * Return the subset of `names` that still resolve to a loadable skill.
 *
 * Read-only: the persisted selection (`<workspace>/.data/skills.status`) keeps
 * names whose folder is temporarily gone, so this only decides which of them
 * can be sent to the model right now — it never edits the selection.
 */
export async function filterExistingSkills(names: string[]): Promise<string[]> {
  return invoke("filter_existing_skills", { names });
}

/**
 * Read the workspace skill status (`<workspace>/.data/skills.status`), folding
 * in any skill that appeared on disk. Entries are never removed.
 */
export async function getSkillsStatus(): Promise<SkillsStatus> {
  return invoke("get_skills_status");
}

/** Persist the workspace skill status (enablement + metadata). */
export async function saveSkillsStatus(status: SkillsStatus): Promise<void> {
  return invoke("save_skills_status", { status });
}

// ─── Self-evolution memory ───────────────────────────────────────────────────

/**
 * Ranked evolution memory entries, in exactly the order the prompt injects
 * them. Read-only: the panel never mutates memory.
 */
export async function listEvolutionMemory(): Promise<EvolutionMemoryEntry[]> {
  return invoke("list_evolution_memory");
}

/** Full markdown of one entry (front matter + body), hot or archived. */
export async function readEvolutionEntry(key: string): Promise<string> {
  return invoke("read_evolution_entry", { key });
}

/** Skills that currently own an archive of consolidated memory entries. */
export async function listArchivedSkills(): Promise<ArchivedSkill[]> {
  return invoke("list_archived_skills");
}

// ─── Update check (GitHub Releases) ──────────────────────────────────────────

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
 * Stop the session's running turn.
 *
 * Resolves `false` when the backend had no turn published for that session:
 * the caller must then drop its own bookkeeping (a badge whose turn is already
 * gone) instead of waiting for a terminal event that can never arrive.
 */
export async function stopChatCompletion(sessionId: string): Promise<boolean> {
  return invoke("stop_chat_completion", { sessionId });
}

/**
 * The model a conversation is pinned to — the one its first turn froze, or
 * `null` when it never sent one.
 *
 * Used to restore a conversation reopened after a restart: the picker's value is
 * per-window state, so without the recorded model the conversation would answer
 * with the global default and read as a mid-session switch (which the pin rule
 * forbids and the un-pinned rule compacts for).
 */
export async function getSessionModel(
  sessionId: string,
): Promise<string | null> {
  return invoke("get_session_model", { sessionId });
}

/** One running turn of this window — the History panel's "running" badge. */
export interface ActiveTurnInfo {
  session_id: string;
  turn_id: string;
  model: string;
  /** Thinking depth the turn runs with (frozen at its start); absent =
   *  provider default. */
  reasoning_effort?: string | null;
  started_at_ms: number;
  phase: string;
}

/** Live snapshot of a running turn, used to re-attach after a session switch. */
export interface TurnSnapshot {
  session_id: string;
  turn_id: string;
  model: string;
  /** Thinking depth the turn runs with (frozen at its start); absent =
   *  provider default. */
  reasoning_effort?: string | null;
  started_at_ms: number;
  phase: string;
  content: string;
  reasoning: string;
  /** Settled tool rows in the same `ToolCallEntry` shape the transcript uses. */
  tool_calls: Array<{
    task_id: string;
    agent_name: string;
    kind?: "tool";
    description: string;
    status: "done" | "error";
    summary: string;
    /** Failure line, measured when the call settled. */
    error?: string;
    /** Result metrics, so a re-attached row shows them like a live one. */
    outcome?: ToolCallOutcome;
  }>;
  injections: Array<{
    id: string;
    text: string;
    created_at_ms: number;
    kind?: string | null;
  }>;
  usage: {
    prompt_tokens: number;
    completion_tokens: number;
    cached_tokens: number;
    requests: number;
    cache_reported: boolean;
  };
}

export async function listActiveTurns(): Promise<ActiveTurnInfo[]> {
  return invoke("list_active_turns");
}

/** One file another conversation holds (or touched a moment ago). */
export interface FileTouchView {
  path: string;
  /** The `file_actions` verb that touched it — `read`, `write`, `patch`, … */
  action: string;
  at_ms: number;
  /** Held right now: the write guard is inside this path. */
  in_flight: boolean;
}

/**
 * What one conversation of this workspace is doing right now.
 *
 * Observable facts only — the running turn, the paths it holds or touched, and
 * its background / timer / todo load. Another session's messages are never
 * part of this: a peer is visible through the shared workspace, not by reading
 * its transcript.
 */
export interface SessionActivityView {
  session_id: string;
  title: string;
  running: boolean;
  phase?: string | null;
  model?: string | null;
  started_at_ms?: number | null;
  editing: FileTouchView[];
  recent_files: FileTouchView[];
  background_tasks: number;
  pending_timers: number;
  todo_completed: number;
  todo_total: number;
  updated_at_ms: number;
}

/**
 * Every conversation with recent activity, running ones first. `viewer` is
 * this window's session id, so the caller can mark "you" instead of showing a
 * session its own badge.
 */
export async function listSessionActivity(
  viewer?: string,
): Promise<SessionActivityView[]> {
  return invoke("list_session_activity", { viewer });
}

export async function getTurnSnapshot(
  sessionId: string,
): Promise<TurnSnapshot | null> {
  return invoke("get_turn_snapshot", { sessionId });
}

// ─── Evolution maintenance (the empty-state "nap face") ─────────────────────

/**
 * Start a silent maintenance pass. Returns as soon as the backend claimed the
 * run; the outcome arrives through `onEvolutionMaintenanceState`.
 */
export async function startEvolutionMaintenance(
  modelOverride?: string,
): Promise<void> {
  return invoke("start_evolution_maintenance", { modelOverride });
}

/** Stop the running maintenance pass (double-click on the napping face). */
export async function stopEvolutionMaintenance(): Promise<void> {
  return invoke("stop_evolution_maintenance");
}

/** Whether a maintenance pass is running (used to restore the napping face). */
export async function getEvolutionMaintenanceState(): Promise<boolean> {
  return invoke("get_evolution_maintenance_state");
}

/** Subscribe to the maintenance turn's start / terminal state. */
export async function onEvolutionMaintenanceState(
  cb: (state: EvolutionMaintenanceState) => void,
): Promise<UnlistenFn> {
  return listen<EvolutionMaintenanceState>("evolution-maintenance-state", (e) =>
    cb(e.payload),
  );
}

// ─── Launch (the boot veil) ──────────────────────────────────────────────────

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
 * Pending delay timers (soonest first). Used once on mount; afterwards the
 * `timer-state` event keeps the list current.
 */
export async function listTimers(): Promise<TimerEntry[]> {
  return invoke("list_timers");
}

/** Cancel a pending timer so it never resumes the conversation. */
export async function cancelTimer(id: string): Promise<TimerEntry> {
  return invoke("cancel_timer", { id });
}

// ─── Background tool tasks ───────────────────────────────────────────────────

/** Background tasks of one chat session (used on mount / session switch). */
export async function listBackgroundTasks(
  sessionId: string,
): Promise<BackgroundTaskState[]> {
  return invoke("list_background_tasks", { sessionId });
}

// ─── Todo list ───────────────────────────────────────────────────────────────

/**
 * The session's active todo list, or `null` when it has none. The panel is
 * mounted per assistant message and therefore has no state of its own: this is
 * what makes a list created in an earlier turn (or before a reload) visible as
 * soon as the user sends the next message.
 */
export async function getActiveTodoList(
  sessionId: string,
): Promise<TodoListSummary | null> {
  return invoke("get_active_todo_list", { sessionId });
}

/**
 * Submit (or dismiss) a pending `todos ask` form. `answers` carries one
 * `{ id, value }` pair per question; `null` dismisses the form and the tool
 * tells the model the user skipped it. The backend ignores a stale request id,
 * so a late panel cannot answer a newer form.
 */
export async function todoAskReply(
  requestId: string,
  answers: TodoAskAnswer[] | null,
): Promise<void> {
  return invoke("todo_ask_reply", { requestId, answers });
}

/**
 * The still-open `todos ask` form, if any — called on mount so a webview
 * reload restores the panel instead of leaving the assistant waiting on a
 * form nobody can see. `sessionId` narrows it to one conversation; without it
 * the call answers whatever form is open (what a plugin asking meant before
 * the gates became per-conversation).
 */
export async function getPendingTodoAsk(
  sessionId?: string,
): Promise<TodoAskRequest | null> {
  return invoke("get_pending_todo_ask", { sessionId });
}

/**
 * Every still-open `todos ask` form, one per conversation — what a reloading
 * window restores so a background conversation's form still badges its History
 * row while the user reads another chat.
 */
export async function getPendingTodoAsks(): Promise<TodoAskRequest[]> {
  return invoke("get_pending_todo_asks");
}

/**
 * The still-open approval request, if any — same reason as
 * `getPendingTodoAsk`: a webview reload must land back on the gate that is
 * blocking the turn instead of waiting out the gate's ceiling.
 */
export async function getPendingConfirm(
  sessionId?: string,
): Promise<ConfirmRequest | null> {
  return invoke("get_pending_confirm", { sessionId });
}

/** Every still-open approval, one per conversation (see `getPendingTodoAsks`). */
export async function getPendingConfirms(): Promise<ConfirmRequest[]> {
  return invoke("get_pending_confirms");
}

/** Stop one background task; its whole process tree is terminated. */
export async function cancelBackgroundTask(
  taskId: string,
): Promise<BackgroundTaskState> {
  return invoke("cancel_background_task", { taskId });
}

/**
 * Current sleep-lock state (badge in the timer bar). Used once on mount;
 * afterwards the `sleep-lock` event reports every change.
 */
export async function getSleepLockState(): Promise<SleepLockState> {
  return invoke("get_sleep_lock_state");
}

// ─── run_shell serve processes ───────────────────────────────────────────────

/**
 * Every background process started by `run_shell` with `run_type: "serve"`,
 * including recently finished ones. Polled by the Tools panel monitor.
 */
export async function listServeProcesses(): Promise<ServeProcessInfo[]> {
  return invoke("list_serve_processes");
}

/** Stop one serve process (or remove a finished entry). */
export async function stopServeProcess(serveId: string): Promise<string> {
  return invoke("stop_serve_process", { serveId });
}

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
 */
export async function showNotifyCard(
  title: string,
  body: string,
  kind: string,
  sessionId?: string,
): Promise<void> {
  await invoke("show_notify_card", { title, body, kind, sessionId: sessionId ?? null });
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

export interface StreamCallbacks {
  onToken: (token: string) => void;
  onReasoningToken?: (token: string) => void;
  /**
   * The backend's answer about **whether** the turn started, delivered before
   * anything can arrive on it. An admission refusal produces no event at all,
   * so a caller that retries (an automatic continuation) reads the decision
   * here instead of inferring it from an empty transcript.
   */
  onStart?: (outcome: StartOutcome) => void;
  /**
   * The backend retried a failed streaming attempt. The payload is the exact
   * text the failed attempt had streamed — drop it from the running
   * accumulator so the retry's regenerated tokens are not appended after the
   * partial text of the dead attempt.
   */
  onRetry?: (payload: { content: string; reasoning: string }) => void;
  onDone: () => void;
  /**
   * The turn produced no answer. `refused` marks the one case where nothing
   * ever started: no token, no row and no terminal event belong to it, so a
   * caller that retries must not settle what it opened as a failed reply.
   */
  onError: (err: string, refused?: boolean) => void;
  onAgentTaskStart?: (e: AgentTaskEvent) => void;
  onAgentTaskDone?: (e: AgentTaskEvent) => void;
  onAgentTaskError?: (e: AgentTaskEvent) => void;
  onAgentPlanStart?: (taskCount: number) => void;
  /** The mission report was assembled — the step is already complete. */
  onAgentAggregateDone?: (taskCount: number) => void;
}

/**
 * Fresh id for one chat turn.
 *
 * The backend echoes it on every `chat-*` event and the frontend drops any
 * payload carrying a different id: a turn the user stopped can keep emitting
 * for seconds while its tools and sub-agents unwind, and without this it ended
 * the turn that had replaced it (empty reply, dead transcript).
 */
export function newTurnId(): string {
  const uuid = globalThis.crypto?.randomUUID?.();
  if (uuid) return uuid;
  // Uniqueness, not cryptographic strength, is what matters here.
  return `turn-${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
}

/**
 * Handle for one foreground turn.
 *
 * Callable exactly like the old unlisten cleanup: it marks the turn closed and
 * drops the listeners, so a late event or invoke rejection cannot settle it a
 * second time. `abandon` is for the case the caller is stuck in — the backend
 * no longer owns the turn, so no terminal event will ever arrive, and the
 * foreground has to settle its own state instead of waiting forever.
 */
export type TurnHandle = (() => void) & {
  /** Settle the turn locally as failed. No-op once it already settled. */
  abandon: (err: string) => void;
};

/**
 * The backend's answer to "did this turn start?" — `chat_completion` resolves
 * with it in milliseconds instead of staying pending for the whole turn.
 *
 * Two shapes only, because the question has two useful answers: the turn is
 * running (and this is its id), or every concurrency slot was taken, so
 * nothing ran and nothing was superseded — the caller waits and tries again.
 * A permanent refusal (a broken configuration) is still a rejected invoke.
 */
export type StartOutcome =
  | { kind: "started"; turn_id: string }
  | { kind: "admission"; running: number; limit: number; message: string };

export async function chatCompletion(
  messages: {
    role: Message["role"];
    content: MessageContent;
    reasoning_content?: string;
    /** Skills loaded earlier in the session (assistant messages only). */
    loaded_skills?: string[];
  }[],
  skillIds: string[],
  sessionId: string,
  modelOverride: string | undefined,
  callbacks: StreamCallbacks,
  useAgents?: boolean,
  /**
   * Automatic planning pass (selection + task plan) before the answer. Separate
   * from `useAgents`: off means the main agent delegates with `call_subagent`
   * on its own instead of every turn running a mission first.
   */
  autoPlan?: boolean,
  /**
   * Composer `+agent` selections for a session's FIRST turn. The backend
   * snapshots their system prompts into `session_meta.embedded_roles`; later
   * turns pass nothing and read the snapshot instead.
   */
  embeddedAgentIds?: string[],
  /**
   * Set to the minted turn id when provided. The multi-session handoff needs
   * the id BEFORE `chatCompletion` resolves: switching away must publish it
   * into the background driver so the running turn can be re-attached later.
   */
  turnIdHolder?: { current: string | null },
  /**
   * The caller owns the transcript (a background driver does): the typing
   * cadence is skipped, because a turn nobody watches must not spend its
   * humanising timers on characters no live bubble shows. Everything else
   * stays wired — `done` / `error` are what close this handle.
   */
  headless?: boolean,
): Promise<TurnHandle> {
  const unlisteners: UnlistenFn[] = [];

  // One id for this turn: the backend echoes it on every `chat-*` payload, so
  // a turn that is still winding down after Stop (a foreground tool returning,
  // a sub-agent tearing down) can no longer drive *this* turn's transcript.
  // A caller may pre-fill the holder with an id it already published: the
  // background resume arms its driver BEFORE the request fires, and the driver
  // keys on exactly this id, so minting another one here would orphan it.
  const turnId = turnIdHolder?.current ?? newTurnId();
  if (turnIdHolder) turnIdHolder.current = turnId;
  /** Only a payload carrying our own id belongs to this turn. */
  const mine = (payload: { turn_id?: string } | null | undefined) =>
    payload?.turn_id === turnId;

  const cleanup = () => {
    unlisteners.forEach((fn) => fn());
    unlisteners.length = 0;
    // A turn that closes here is over: whatever the pacer still holds must not
    // reach the transcript after the row was saved. `finish` flushes first, so
    // this normally finds an empty buffer; the Stop path is the one that
    // really drops text, and dropping is what Stop means.
    pacer?.discard();
  };

  // Human typing rhythm — the second half of the one "Humanization" switch
  // (`voice.enabled`, Settings → System). The provider hands the whole reply
  // over in one burst and a burst is what a machine does; the pacer releases it
  // in small jittered chunks with a hesitation behind the full stop. Reasoning
  // tokens stay unpaced — that block renders as thinking, not as speech.
  const pacer = !headless && isPacingEnabled() ? new TokenPacer(callbacks.onToken) : null;

  // `chat_completion` can both emit `chat-error` and reject the invoke promise
  // (the same failure travels through both paths). Callbacks must run once per
  // turn — a doubled `onError` would persist the partial assistant row twice.
  let settled = false;
  const finish = (error?: string, refused?: boolean) => {
    if (settled) return;
    settled = true;
    if (error !== undefined) {
      // A failure must not wait for the cadence: the next attempt and the
      // persisted row both need the received text *now*.
      pacer?.flush();
      callbacks.onError(error, refused);
      cleanup();
      return;
    }
    // A normal completion still has a tail in the buffer — a provider hands
    // over 400 characters in half a second, and no human cadence shows that
    // fast. `drain` reveals the rest at an accelerated, bounded rate and calls
    // `onDone` when the last character is on screen, so `onDone` still sees the
    // whole reply (it persists the accumulator) and the transcript never gets
    // the second half pasted in one block. Stop during that window drops the
    // rest exactly like a stop mid-stream.
    const done = () => {
      callbacks.onDone();
      cleanup();
    };
    if (pacer) {
      pacer.drain(done);
    } else {
      done();
    }
  };

  const unToken = await listen<{ turn_id?: string; text: string }>(
    "chat-token",
    (e) => {
      if (!mine(e.payload)) return;
      if (pacer) pacer.push(e.payload.text);
      else callbacks.onToken(e.payload.text);
    },
  );
  const unReasoning = await listen<{ turn_id?: string; text: string }>(
    "chat-reasoning-token",
    (e) => {
      if (!mine(e.payload)) return;
      callbacks.onReasoningToken?.(e.payload.text);
    },
  );
  const unRetry = await listen<{
    turn_id?: string;
    content: string;
    reasoning: string;
  }>("chat-retry", (e) => {
    if (!mine(e.payload)) return;
    // Release the buffered tokens of the dead attempt first: `onRetry` drops
    // the attempt's exact tail from the accumulator, and a character still
    // sitting in the pacer would make that suffix miss — the retry's text
    // would then be appended after a fragment of the failed one.
    pacer?.flush();
    callbacks.onRetry?.(e.payload);
  });
  const unDone = await listen<{ turn_id?: string }>("chat-done", (e) => {
    if (!mine(e.payload)) return;
    finish();
  });
  const unError = await listen<{ turn_id?: string; error: string }>(
    "chat-error",
    (e) => {
      if (!mine(e.payload)) return;
      finish(e.payload.error || "the turn failed");
    },
  );
  const unTaskStart = await listen<AgentTaskEvent>("agent-task-start", (e) => {
    callbacks.onAgentTaskStart?.(e.payload);
  });
  const unTaskDone = await listen<AgentTaskEvent>("agent-task-done", (e) => {
    callbacks.onAgentTaskDone?.(e.payload);
  });
  const unTaskError = await listen<AgentTaskEvent>("agent-task-error", (e) => {
    callbacks.onAgentTaskError?.(e.payload);
  });
  const unPlanStart = await listen<{ task_count: number }>(
    "agent-plan-start",
    (e) => {
      callbacks.onAgentPlanStart?.(e.payload.task_count);
    },
  );
  const unAggDone = await listen<{ task_count: number }>(
    "agent-aggregate-done",
    (e) => {
      callbacks.onAgentAggregateDone?.(e.payload?.task_count ?? 0);
    },
  );

  unlisteners.push(
    unToken,
    unReasoning,
    unRetry,
    unDone,
    unError,
    unTaskStart,
    unTaskDone,
    unTaskError,
    unPlanStart,
    unAggDone,
  );

  // The start is its own answer now: the turn runs detached on the backend, so
  // this resolves as soon as the turn is published (or refused) and every
  // `chat-*` event carries `turnId`. Awaiting it here is what makes "did it
  // start?" a fact the caller can act on instead of something to infer from a
  // transcript that stayed empty.
  let started: StartOutcome | null = null;
  try {
    started = await invoke<StartOutcome>("chat_completion", {
      messages: messages.map((m) => ({
        role: m.role,
        content: m.content,
        reasoning_content: m.reasoning_content,
        loaded_skills: m.loaded_skills,
      })),
      skillIds,
      sessionId,
      modelOverride,
      useAgents: useAgents ?? false,
      autoPlan: autoPlan ?? true,
      embeddedAgentIds: embeddedAgentIds ?? [],
      turnId,
    });
  } catch (err) {
    finish(String(err));
  }
  if (started) {
    callbacks.onStart?.(started);
    // Every slot taken: nothing ran and nothing was superseded, so this is the
    // same sentence a rejected invoke used to carry — reported on the error
    // path, flagged so a caller that retries can tell it from a reply that
    // died mid-stream.
    if (started.kind === "admission") finish(started.message, true);
  }

  // Mark the turn closed before removing listeners: a late invoke rejection
  // after Stop must not run the error path (and persist a second partial row).
  const handle = (() => {
    settled = true;
    cleanup();
  }) as TurnHandle;
  // Settles the foreground from outside the event stream: the reconcile sweep
  // calls it when the backend has no turn with this id any more, because in
  // that case `chat-done` / `chat-error` is never going to arrive.
  handle.abandon = (err: string) => finish(err);
  return handle;
}

export async function saveHistory(
  sessionId: string,
  role: string,
  content: string,
  toolCalls?: string,
  reasoningContent?: string,
  attachments?: Attachment[],
  /** JSON-serialized `ChatInjection[]` for an assistant turn. */
  injections?: string,
  /** UI-only failure text; never part of the model context. */
  error?: string,
  /** `done` / `error` / `stopped`; omitted for a normal completed turn. */
  status?: string,
  /** Turn duration / token totals / cache hit, stored as JSON. */
  usageMeta?: TurnUsageMeta,
  /**
   * Turn this row belongs to. The backend stores the turn's terminal row
   * itself when the turn ends; passing the id makes this write an upsert over
   * that row instead of a second copy of the same reply. Omitted for a user
   * message, which is stored before its turn id exists.
   */
  turnId?: string,
): Promise<number> {
  // Serialise the attachments array as JSON so it can be stored in a
  // single TEXT column. Pass `null` (not `undefined`) when absent so the
  // Tauri command receives an explicit `None` and writes NULL.
  //
  // A converted PDF mention is stored by path instead of by text: its Markdown
  // is already in `content`, and the two copies would double the row.
  const stored =
    attachments && attachments.length > 0
      ? compactAttachmentsForDb(attachments)
      : undefined;
  const attachmentsJson =
    stored && stored.length > 0 ? JSON.stringify(stored) : null;
  return invoke("save_history", {
    sessionId,
    role,
    content,
    toolCalls: toolCalls ?? null,
    reasoningContent: reasoningContent ?? null,
    attachments: attachmentsJson,
    injections: injections ?? null,
    error: error ?? null,
    status: status ?? null,
    usageMeta: usageMeta ? JSON.stringify(usageMeta) : null,
    turnId: turnId ?? null,
  });
}

/**
 * Push a message into the assistant turn that is currently running.
 *
 * Returns `accepted: false` when no turn is running for this session — the
 * caller must then send the text as a normal next-turn message, because a turn
 * that already made its last request will never read the queue.
 */
export async function injectUserMessage(
  sessionId: string,
  id: string,
  text: string,
): Promise<{ accepted: boolean }> {
  return invoke("inject_user_message", { sessionId, id, text });
}

export interface HistoryRecord {
  id: number;
  session_id: string;
  role: string;
  content: string;
  timestamp: string;
  tool_calls?: string;
  reasoning_content?: string;
  /** JSON-serialized `Attachment[]` for user messages. */
  attachments?: string;
  /** JSON-serialized `ChatInjection[]` for assistant turns. */
  injections?: string;
  /** UI-only failure text restored for display. */
  error?: string;
  /** `done` / `error` / `stopped` for partial assistant turns. */
  status?: string;
  /** JSON with the turn's duration / token totals / cache hit. */
  usage_meta?: string;
}

/** One row of the history sidebar — no message bodies. */
export interface HistorySessionSummary {
  session_id: string;
  message_count: number;
  created_at: string;
  /** First user message text (clamped), used as the default title. */
  first_user_content: string;
}

/**
 * List history sessions (newest activity first). `keyword` filters by session
 * id, message content or the first user message; omit it to list everything.
 * The payload never contains full message bodies.
 */
export async function listHistorySessions(
  keyword?: string,
): Promise<HistorySessionSummary[]> {
  return invoke("list_history_sessions", {
    keyword: keyword?.trim() ? keyword : null,
  });
}

/** Load every message of one session, oldest first (no truncation). */
export async function loadSessionMessages(
  sessionId: string,
): Promise<HistoryRecord[]> {
  return invoke("load_session_messages", { sessionId });
}

export async function deleteHistory(sessionId: string): Promise<void> {
  return invoke("delete_history", { sessionId });
}

export interface SessionMeta {
  session_id: string;
  title?: string;
  favorite: boolean;
  archived: boolean;
}

export async function listSessionMeta(): Promise<SessionMeta[]> {
  return invoke("list_session_meta");
}

export async function updateSessionMeta(
  sessionId: string,
  fields: { title?: string; favorite?: boolean; archived?: boolean },
): Promise<void> {
  return invoke("update_session_meta", {
    sessionId,
    title: fields.title ?? null,
    favorite: fields.favorite ?? null,
    archived: fields.archived ?? null,
  });
}

export async function deleteMessage(messageId: number): Promise<void> {
  return invoke("delete_message", { messageId });
}

/**
 * Delete every stored message after `afterMessageId` in one session.
 *
 * Retrying a failed turn regenerates the answer after a user message, so the
 * partial rows the failed attempt persisted must go before the new request —
 * otherwise a reload would replay them next to the retried reply. Returns the
 * number of rows removed.
 */
export async function deleteMessagesAfter(
  sessionId: string,
  afterMessageId: number,
): Promise<number> {
  return invoke("delete_messages_after", { sessionId, afterMessageId });
}

export async function forkSession(
  sourceSessionId: string,
  newSessionId: string,
  upToMessageId: number,
): Promise<number> {
  return invoke("fork_session", {
    sourceSessionId,
    newSessionId,
    upToMessageId,
  });
}

export async function listMcpServers(): Promise<McpServer[]> {
  return invoke("list_mcp_servers");
}

export async function saveMcpServer(server: McpServer): Promise<void> {
  return invoke("save_mcp_server", { server });
}

export async function deleteMcpServer(id: string): Promise<void> {
  return invoke("delete_mcp_server", { id });
}

/**
 * Ask the backend whether a server's configuration is usable.
 *
 * `quiet` leaves the diagnostic log alone: the panel's automatic check runs on
 * every roster change and must not bury the server's own stderr beneath
 * "Test started / Test passed" pairs, while a click wants that record.
 */
export async function testMcpServer(server: McpServer, quiet = false): Promise<string> {
  return invoke("test_mcp_server", { server, quiet });
}

export async function startStdioMcp(id: string): Promise<void> {
  return invoke("mcp_start_stdio", { serverId: id });
}

export async function stopStdioMcp(id: string): Promise<void> {
  return invoke("mcp_stop_stdio", { serverId: id });
}

// ─── MCP Diagnostic Log ───────────────────────────────────────────────────────

export async function getMcpLogs(id: string): Promise<McpLogEntry[]> {
  return invoke<McpLogEntry[]>("get_mcp_logs", { id });
}

export async function clearMcpLogs(id: string): Promise<void> {
  return invoke("clear_mcp_logs", { id });
}

/**
 * One registry mutation performed by the assistant's `mcp_self` tool
 * (self-evolution mode): create / update / enable / disable / remove.
 *
 * The open MCP panel refreshes its list from this event, so a server the model
 * built mid-chat shows up without reopening the panel.
 */
export interface McpServersChanged {
  id: string;
  name: string;
  action: string;
  enabled: boolean;
  source?: string;
  definition_path?: string;
}

export async function onMcpServersChanged(
  cb: (change: McpServersChanged) => void,
): Promise<UnlistenFn> {
  return listen<McpServersChanged>("mcp-servers-changed", (e) => cb(e.payload));
}

// ─── Plugins ─────────────────────────────────────────────────────────────────

/** Everything the plugin manager window needs to draw its first frame. */
export async function getPluginManagerState(): Promise<PluginManagerState> {
  return invoke("get_plugin_manager_state");
}

/** The plugin list alone (no bus endpoint, no instances). */
export async function listPlugins(): Promise<PluginView[]> {
  return invoke("list_plugins");
}

export async function getPluginConfig(
  pluginId: string,
): Promise<PluginConfigView> {
  return invoke("get_plugin_config", { pluginId });
}

/**
 * Validate and persist one plugin's settings, hot-pushing them to the running
 * instances. Validation failures reject with `[{ key, message }]` rather than
 * a string, so callers must handle both shapes.
 */
export async function savePluginConfig(
  pluginId: string,
  values: Record<string, unknown>,
): Promise<PluginConfigView> {
  return invoke("save_plugin_config", { pluginId, values });
}

export async function resetPluginConfig(
  pluginId: string,
): Promise<PluginConfigView> {
  return invoke("reset_plugin_config", { pluginId });
}

/**
 * Save one plugin's IPC-bridge policy from the panel.
 *
 * A *section* save, not a manifest save: it rewrites the `ipc` block and leaves
 * the rest of `plugin.json` exactly as the file has it. A running instance
 * picks the new `allow` / `events` / `turns` up on its next call — no restart.
 */
export async function savePluginIpc(
  pluginId: string,
  ipc: PluginIpcPolicy,
): Promise<PluginView> {
  return invoke("save_plugin_ipc", { pluginId, ipc });
}

/** Top the instance pool up; resolves with the number of ready instances. */
export async function startPlugin(id: string): Promise<number> {
  return invoke("start_plugin", { id });
}

export async function stopPlugin(id: string): Promise<number> {
  return invoke("stop_plugin", { id });
}

/**
 * Pack one plugin into the `.zip` path the user picked.
 *
 * Settings the schema marks `secret` are stripped before packing, so an
 * archive can be shared without carrying a token.
 */
export async function exportPluginPackage(
  id: string,
  path: string,
): Promise<PluginExportReport> {
  return invoke("export_plugin_package", { id, path });
}

/**
 * Install a plugin package.
 *
 * A plugin the archive replaces is stopped first: its instances still run the
 * code that was just removed from disk.
 */
export async function importPluginPackage(
  path: string,
): Promise<PluginImportReport> {
  return invoke("import_plugin_package", { path });
}

export async function reloadPlugins(): Promise<void> {
  await invoke("reload_plugins");
}

export async function getPluginLogs(
  pluginId: string,
  limit = 120,
): Promise<PluginLogEntry[]> {
  return invoke("get_plugin_logs", { pluginId, limit });
}

export async function getPluginBusRecords(
  limit = 24,
): Promise<PluginBusRecord[]> {
  return invoke("get_plugin_bus_records", { limit });
}

/** Open (or focus) the plugin manager window; `pluginId` preselects a plugin. */
export async function openPluginManager(pluginId?: string): Promise<void> {
  await invoke("open_plugin_manager", { pluginId: pluginId ?? null });
}

/** Instance state changed (started, ready, failed, exited). */
export async function onPluginState(cb: () => void): Promise<UnlistenFn> {
  return listen("plugin-state", () => cb());
}

/** One line of bus traffic, emitted live. */
export async function onPluginBus(
  cb: (record: PluginBusRecord) => void,
): Promise<UnlistenFn> {
  return listen<PluginBusRecord>("plugin-bus", (e) => cb(e.payload));
}

/** Result of a database compaction run. */
export interface CompactDbResult {
  /** Expired log rows dropped by the retention policy during this run. */
  rows_pruned: number;
  /**
   * Log rows that kept their row but lost their text, because
   * `log_payload_retention_days` is shorter than `log_retention_days`.
   */
  rows_payload_pruned: number;
  /** Log rows whose payload was rewritten down to `log_payload_max_kb`. */
  rows_shrunk: number;
  /** Prompt rows rewritten to keep only what the round before them lacked. */
  rows_shared: number;
  /** Log rows whose payload moved into a deflated blob beside the row. */
  rows_packed: number;
  /** Transcript rows whose reasoning block or tool-call list was deflated. */
  rows_history_packed: number;
  /** Retention window (days) that was applied; `0` = pruning disabled. */
  retention_days: number;
  bytes_before: number;
  bytes_after: number;
}

/**
 * Delete every request/interaction log row. Message history is untouched.
 * Returns the number of removed rows; run `compactDatabase` to reclaim the
 * space on disk.
 */
export async function clearLogs(): Promise<number> {
  return invoke("clear_logs");
}

/**
 * Apply the configured log retention window, rewrite every stored payload down
 * to `log_payload_max_kb` and `VACUUM` the database file, so the space actually
 * returns to the disk (dropping or shrinking rows alone leaves the file size
 * unchanged).
 */
export async function compactDatabase(): Promise<CompactDbResult> {
  return invoke("compact_database");
}

// ─── Sub-Agent Management ─────────────────────────────────────────────────────

export async function listSubAgents(): Promise<SubAgent[]> {
  return invoke("list_sub_agents");
}

/**
 * Lightweight `+agent` popup roster: enabled `llm` agents with a system prompt,
 * already carrying the token that gets inserted after `+`.
 */
export async function listAgentMentions(): Promise<AgentMention[]> {
  return invoke("list_agent_mentions");
}

/**
 * Re-scan the agents/ markdown tree, replace `agents/index.yaml`, and return
 * the merged roster. The Sub Agents panel's Refresh button is the only
 * discovery trigger.
 */
export async function refreshSubAgentIndex(): Promise<SubAgent[]> {
  return invoke("refresh_agent_index");
}

export async function saveSubAgent(agent: SubAgent): Promise<SubAgent> {
  return invoke("save_sub_agent", { agent });
}

export async function deleteSubAgent(id: string): Promise<void> {
  return invoke("delete_sub_agent", { id });
}

export async function getAgentOrchestration(): Promise<AgentOrchestration> {
  return invoke("get_agent_orchestration");
}

export async function saveAgentOrchestration(
  orchestration: AgentOrchestration,
): Promise<void> {
  return invoke("save_agent_orchestration", { orchestration });
}

export async function listAgentMissions(
  sessionId: string,
): Promise<AgentMissionSnapshot[]> {
  return invoke("list_agent_missions", { sessionId });
}

/**
 * Deliverable files produced in this chat session
 * (`.data/deliver/<session-id>/<batch>/…`), newest batch first.
 */
export async function listDeliverables(
  sessionId: string,
): Promise<DeliverableBatch[]> {
  return invoke("list_deliverables", { sessionId });
}

export async function listMissionBusMessages(
  missionId: string,
  limit = 200,
): Promise<AgentBusMessage[]> {
  return invoke("list_mission_bus_messages", { missionId, limit });
}

// ─── Agent probes (Sub Agents panel "Test" buttons) ──────────────────────────

/**
 * Resolve a `cli` agent's command (PATH + PATHEXT) and try to run it (`args`,
 * e.g. `["--version"]`).
 */
export async function probeAgentCli(
  command: string,
  args?: string[],
): Promise<CliProbe> {
  return invoke("probe_agent_cli", { command, args: args ?? null });
}

/** Check that a `cloud` agent's endpoint is reachable with the given token. */
export async function probeAgentCloud(
  endpoint: string,
  token?: string,
  headers?: KeyValue[],
): Promise<CloudProbe> {
  return invoke("probe_agent_cloud", {
    endpoint,
    token: token ?? null,
    headers: headers ?? null,
  });
}

// ─── Interaction Log Monitor ──────────────────────────────────────────────────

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

export async function listInteractions(
  sessionId: string,
): Promise<InteractionLogRecord[]> {
  return invoke("list_interactions", { sessionId });
}

export async function getInteraction(
  id: number,
): Promise<InteractionLogDetail> {
  return invoke("get_interaction", { id });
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

export async function saveMarkdownFile(
  path: string,
  content: string,
): Promise<void> {
  return invoke("save_markdown_file", { path, content });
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

/** Export the backup archive to a path the caller picked. */
export async function exportBackupTo(path: string): Promise<void> {
  return invoke("app_export_backup", { path });
}

/** Restore a backup archive from a path the caller picked. */
export async function importBackupFrom(path: string): Promise<void> {
  return invoke("app_import_backup", { path });
}
