/**
 * The composer's `/` capability picker: one list for the three things a
 * message can call on.
 *
 * `/` used to list built-in commands and workspace skills while a separate
 * `+` trigger listed the embeddable sub-agents. They are one list now: every
 * row carries its kind — `tool` (a built-in command such as `/plan`), `skill`
 * (a workspace skill) or `agent` (a sub-agent whose system prompt the
 * conversation embeds) — and the popup prints that kind on the row.
 *
 * Accepting a row writes the token its kind already uses: `/<name>` for a
 * skill, `+<token>` at the draft's head for an agent, and a built-in command
 * runs at once instead of travelling as text.
 *
 * Ordering: built-in commands come first and shadow a skill of the same name
 * (`slashCommands.ts`), then skills and agents together by relevance — name
 * prefix first, name match, description match — with enabled skills ahead of
 * disabled ones within one relevance tier.
 */
import { scoreAgentMention, type AgentMentionOption } from "./agentMention";
import { scoreSkillOption, type SkillMentionOption } from "./slashMention";
import { builtinSlashOptions, isBuiltinCommandName } from "./slashCommands";
import type { MessageKey } from "./i18n";

/** What one `/` row stands for — the badge the popup prints on it. */
export type CapabilityKind = "agent" | "skill" | "tool";

/** One row of the `/` picker. */
export interface CapabilityOption {
  kind: CapabilityKind;
  /** Skill name, built-in command name, or the agent's display name. */
  name: string;
  description: string;
  /** `agent` rows carry the payload accepting the row embeds. */
  agent?: AgentMentionOption;
}

/** What the `/` picker loads: the workspace's skills and the sub-agent roster. */
export interface CapabilityCatalog {
  skills: SkillMentionOption[];
  agents: AgentMentionOption[];
}

export interface CapabilityListInput {
  query: string;
  skills: readonly SkillMentionOption[];
  /** Sub-agents eligible to be embedded; empty once the conversation cannot take one. */
  agents: readonly AgentMentionOption[];
  /** Enabled skills rank ahead of disabled ones within the same relevance tier. */
  isSkillEnabled?: (name: string) => boolean;
  t: (key: MessageKey) => string;
}

/**
 * Rank the `/` rows for `query` and cap them at `max`.
 *
 * Nothing is filtered out of the skills: `use_skill` resolves any skill in the
 * workspace, so mentioning a disabled one is still meaningful — enabling only
 * preloads its description into the system prompt. The agents list arrives
 * already gated by the caller (it is empty once the conversation can no
 * longer embed a role).
 */
export function capabilityOptions(
  { query, skills, agents, isSkillEnabled, t }: CapabilityListInput,
  max: number,
): CapabilityOption[] {
  const tools: CapabilityOption[] = builtinSlashOptions(query, t).map(
    (command) => ({
      kind: "tool",
      name: command.name,
      description: command.description,
    }),
  );
  const scored: { item: CapabilityOption; score: number; rank: number }[] = [];
  for (const skill of skills) {
    if (isBuiltinCommandName(skill.name)) continue;
    const score = scoreSkillOption(skill, query);
    if (score === null) continue;
    scored.push({
      item: { kind: "skill", name: skill.name, description: skill.description },
      score,
      rank: isSkillEnabled?.(skill.name) ? 0 : 1,
    });
  }
  for (const agent of agents) {
    const score = scoreAgentMention(agent, query);
    if (score === null) continue;
    scored.push({
      item: {
        kind: "agent",
        name: agent.name || agent.token,
        description: agent.description,
        agent,
      },
      score,
      rank: 0,
    });
  }
  scored.sort(
    (a, b) =>
      a.score - b.score ||
      a.rank - b.rank ||
      a.item.name.localeCompare(b.item.name),
  );
  return [...tools, ...scored.map((entry) => entry.item)].slice(0, max);
}
