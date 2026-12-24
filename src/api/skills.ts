import {
  invoke,
} from "@tauri-apps/api/core";
import type {
  ArchivedSkill,
  Skill,
  SkillsStatus,
} from "../types";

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

