/**
 * Research mode (a per-conversation mode: the built-in `research-mode` skill
 * plus the `research` tool) — the Markdown report file the tool writes and
 * the report overlay reads back.
 */

/** The conversation's research report file, as `get_research` returns it. */
export interface ResearchView {
  /** Workspace-relative path (`.data/research/<session_id>.md`). */
  path: string;
  content: string;
  /** 1 + the number of `.bak.<n>` backups — the "第 N 版" the button shows. */
  revision: number;
  lines: number;
  /** File mtime in epoch milliseconds. */
  updated_at_ms: number;
  /** The report text before the latest write (the newest `.bak.<n>`). */
  previous?: string;
}

/** Payload of the backend `research-updated` event. */
export interface ResearchUpdated {
  session_id: string;
  path: string;
  revision: number;
  lines: number;
  updated_at_ms: number;
}
