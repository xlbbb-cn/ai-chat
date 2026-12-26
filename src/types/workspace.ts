
/**
 * One row of the titlebar workspace switcher (`workspace_history_entries`).
 *
 * The list is derived on the backend — recorded history plus the *resolved*
 * current workspace — so the popup never has to rebuild it from `AppConfig`,
 * which only knows `workspace_dir: None` for the default (app-data) workspace
 * and not the path that resolves to.
 */
export interface WorkspaceHistoryEntry {
  path: string;
  /** `false` once the folder was moved or deleted since it was last used. */
  exists: boolean;
  /** The workspace this window shows right now. */
  current: boolean;
}

/**
 * One file offered by the composer's `@` mention popup
 * (`workspace_files::list_workspace_files`).
 */
export interface WorkspaceFileEntry {
  /** Workspace-relative path with `/` separators. */
  path: string;
  /** File name (basename) — what the popup filters on first. */
  name: string;
  /** Lowercase extension without the dot; `""` when there is none. */
  ext: string;
  size: number;
}

/** A text file sliced to a 1-based line range (`read_workspace_file_range`). */
export interface WorkspaceFileRange {
  text: string;
  total_lines: number;
  start_line: number;
  end_line: number;
  /** The requested range ran past the end of the file and was clamped. */
  truncated: boolean;
}

/**
 * One figure the assistant drew, saved as a PNG (`figures::save_figure`).
 *
 * The webview rasterises the SVG / 3D canvas and sends the bytes; the backend
 * only names and writes the file, under `<workspace>/figures/`.
 */
export interface SavedFigure {
  /** Workspace-relative path with `/` separators. */
  path: string;
  bytes: number;
  /** That name already existed, so a `-2`, `-3`… suffix was used. */
  renamed: boolean;
}

/**
 * What `HEAD` points at in the workspace's git repository
 * (`workspace_git_head`) — the titlebar's branch mark.
 */
export interface GitHead {
  /** Branch name, or the abbreviated commit hash for a detached HEAD. */
  name: string;
  /** `HEAD` names a commit rather than a branch (`git checkout <sha>`). */
  detached: boolean;
}

/**
 * One local branch the titlebar's branch switcher offers
 * (`workspace_git_branches`).
 */
export interface GitBranch {
  name: string;
  /** `HEAD` points at this branch. */
  current: boolean;
}
