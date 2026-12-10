import {
  invoke,
} from "@tauri-apps/api/core";
import type {
  ArchivedSkill,
  Skill,
  SkillsStatus,
} from "../types";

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

export async function listSkills(): Promise<Skill[]> {
  return invoke("list_skills");
}

export async function deleteSkill(name: string): Promise<void> {
  return invoke("delete_skill", { name });
}

export async function saveSkill(skill: Skill): Promise<void> {
  return invoke("save_skill", { skill });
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

/** Skills that currently own an archive of consolidated memory entries. */
export async function listArchivedSkills(): Promise<ArchivedSkill[]> {
  return invoke("list_archived_skills");
}

// ─── Update check (GitHub Releases) ──────────────────────────────────────────

export async function listExperiences(): Promise<ExperienceRegistry> {
  return invoke("list_experiences");
}

/** Archive a package (moved under `<store>/.archive/`, never deleted). */
export async function deleteExperience(slug: string): Promise<void> {
  return invoke("delete_experience", { slug });
}
