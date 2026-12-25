export interface Skill {
  name: string;
  description: string;
  system_prompt: string;
  /** Allowlist of executable names for direct execution (empty = unrestricted). */
  allowed_commands?: string[];
  allowed_tools?: string[];
  context?: string;
  agent?: string;
  license?: string;
  version?: string;
  author?: string;
  /** Evolution memory keys this skill archives (written by `memory consolidate`). */
  source_memory?: string[];
}

/** One ranked row of the read-only self-evolution memory panel. */
export interface EvolutionMemoryEntry {
  rank: number;
  key: string;
  title: string;
  kind: string;
  tags: string[];
  importance: number;
  confidence: number;
  /** Times a real result contradicted this fact (trust calibration). */
  contradictions: number;
  /** One-line reason of the most recent conflict, if any. */
  last_conflict?: string | null;
  evidence: number;
  uses: number;
  /** Cumulative turns in which the entry was injected. */
  trace_hits: number;
  /** Of those, the turns that failed somewhere. */
  trace_failed_hits: number;
  pinned: boolean;
  source: string;
  updated_at: string;
  chars: number;
  score: number;
  /** Whether the entry fits the prompt budget on the current ranking. */
  injected: boolean;
}

/** A skill that archives consolidated evolution-memory entries. */
export interface ArchivedSkill {
  name: string;
  entries: number;
  chars: number;
  skill_exists: boolean;
}

/**
 * Per-skill status metadata, stored per workspace in
 * `<workspace>/.data/skills.status`. Only `enabled` drives the chat request —
 * the rest is provenance shown in the Skills panel.
 */
export interface SkillStatusEntry {
  enabled: boolean;
  /** `user` (written through the Skills panel) or `self-evolution`. */
  source: string;
  enabled_at?: string;
  updated_at?: string;
  last_seen_at?: string;
  file_mtime?: string;
}

export interface SkillsStatus {
  version: number;
  updated_at?: string;
  skills: Record<string, SkillStatusEntry>;
}

/** One skill's usage across the turn archive (`turn_context.loaded_skills`). */
export interface SkillUsageEntry {
  name: string;
  /** Turns that loaded this skill. */
  turns: number;
  /** Timestamp of the newest such turn, if any. */
  last_used?: string | null;
}
