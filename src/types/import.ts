/**
 * Repository import (`src-tauri/src/repo_import.rs`).
 *
 * Two curated repositories feed the Skills panel and the Sub Agents panel:
 * `agents` → `xlbbb-cn/agency-agents`, `skills` → `xlbbb-cn/skill`. The source
 * is one of those two literals — the app never fetches an arbitrary URL. Both
 * are read through the index the Pages workflow packages
 * (`scripts/gen-import-index.py` → `docs/site/import/<source>/index.json`).
 */
export type ImportSource = "agents" | "skills";

/** One row of the import page. */
export interface ImportItem {
  /** Stable id: the repository-relative path of the definition file. */
  id: string;
  /** The name it is installed under (the frontmatter name when it has one). */
  name: string;
  description: string;
  /** Grouping key: the division (agents) or the top-level folder (skills). */
  group: string;
  /** Repository-relative path. */
  path: string;
  size: number;
  /** Already present in this workspace / app data. */
  installed: boolean;
}

export interface ImportCatalog {
  source: ImportSource;
  repo: string;
  /** The source repository's head commit the site index was built from. */
  commit: string;
  /** When the Pages workflow generated the index. */
  generated_at: string;
  /** When this machine last read the index from the site. */
  fetched_at: string;
  /** Served from the on-disk cache because the site could not be reached. */
  stale: boolean;
  items: ImportItem[];
}

export interface ImportedItem {
  id: string;
  name: string;
  /** Where it landed: the agents-relative file, or the skill folder. */
  path: string;
  /** Files written (the definition plus any sibling assets). */
  files: number;
  /** Sibling files left out by the size / count limits. */
  skipped_files: number;
}

export interface SkippedItem {
  id: string;
  name: string;
  reason: string;
}

export interface FailedItem {
  id: string;
  error: string;
}

export interface ImportReport {
  imported: ImportedItem[];
  skipped: SkippedItem[];
  failed: FailedItem[];
}
