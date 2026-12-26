import {
  Channel,
  invoke,
} from "@tauri-apps/api/core";
import type {
  GitBranch,
  GitHead,
  SavedFigure,
  WorkspaceFileEntry,
  WorkspaceFileRange,
  WorkspaceHistoryEntry,
} from "../types";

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
 * The branch (or detached commit) the workspace's git repository has checked
 * out — the titlebar's branch mark. `null` when the workspace is not inside a
 * git repository, and the titlebar then draws no mark at all.
 */
export async function getWorkspaceGitHead(): Promise<GitHead | null> {
  return invoke("workspace_git_head");
}

/**
 * The local branches the titlebar's branch switcher offers. Rejects when Git
 * is unavailable or the folder is not a repository.
 */
export async function getWorkspaceGitBranches(): Promise<GitBranch[]> {
  return invoke("workspace_git_branches");
}

/**
 * Check out one local branch (`git switch`). Refused while a turn is
 * streaming; a dirty working tree is Git's own error, surfaced verbatim.
 */
export async function switchWorkspaceGitBranch(branch: string): Promise<void> {
  return invoke("workspace_git_switch", { branch });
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
 *
 * `under` narrows the list to one folder — the `#` sub-workspace this
 * conversation is pinned to, which is the only place its files may come from.
 * The returned paths stay workspace-relative either way
 * (`project/src/App.tsx`), so a mention reads back through the same
 * `readWorkspaceFileRange` path as one picked from the whole workspace.
 */
export async function listWorkspaceFiles(
  under?: string,
): Promise<WorkspaceFileEntry[]> {
  return invoke("list_workspace_files", { under: under ?? null });
}

/**
 * Folders the composer's `#` popup can offer as a sub-workspace.
 *
 * The backend applies the same filters as the file list, so `.data`, `target`
 * and `node_modules` are never offered as a conversation folder.
 */
export interface WorkspaceDirEntry {
  /** Workspace-relative path with `/` separators, e.g. `workspace/project`. */
  path: string;
  /** Folder name (basename). */
  name: string;
}

export async function listWorkspaceDirs(): Promise<WorkspaceDirEntry[]> {
  return invoke("list_workspace_dirs");
}

/**
 * Create (when missing) the folder the `#` popup named, and return its
 * normalized workspace-relative path — the token that goes into the draft.
 */
export async function createWorkspaceFolder(path: string): Promise<string> {
  return invoke("create_workspace_folder", { path });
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
 * Which `@file` extensions the backend can convert right now.
 *
 * Cheap enough to re-read whenever the plugin set may have changed: it loads the
 * plugin manifests and reads declared converters, nothing is started.
 */
export async function convertibleExtensions(): Promise<ConvertibleExtension[]> {
  return invoke("convertible_extensions");
}

/**
 * One extension the backend can turn into Markdown, and what `#N` counts there.
 *
 * The list is the backend registry (`doc_mentions.rs`): the four built-ins plus
 * every `converters` entry an enabled parser plugin declared. The composer keeps
 * a copy (`src/attachments.ts`, because the `@` popup cannot await) and re-reads
 * it at startup, on window focus and when the plugin manager modal closes.
 */
export interface ConvertibleExtension {
  /** Extension, lowercase, no dot. */
  extension: string;
  /** What `#N` counts: `paragraph`, `slide`, `sheet`, or a plugin's own word. */
  unit: string;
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
