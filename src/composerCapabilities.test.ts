/**
 * The merged `/` capability picker: built-in commands (tool), workspace
 * skills (skill) and embeddable sub-agents (agent) in one list, each row
 * labelled with its kind.
 */
import { describe, expect, it } from "vitest";
import { capabilityOptions } from "./composerCapabilities";
import type { AgentMentionOption } from "./agentMention";
import type { SkillMentionOption } from "./slashMention";

const t = (key: string) => key;

const skills: SkillMentionOption[] = [
  { name: "code-review", description: "Review a change" },
  { name: "plan", description: "A skill shadowed by the built-in /plan" },
  { name: "deploy", description: "Ship a release" },
];

const agents: AgentMentionOption[] = [
  { id: "a1", name: "Designer", description: "UI design", token: "design" },
  { id: "a2", name: "Reviewer", description: "Review partner", token: "review" },
];

describe("capabilityOptions", () => {
  it("lists built-in commands as tool rows and shadows a same-named skill", () => {
    const rows = capabilityOptions({ query: "plan", skills, agents, t }, 8);
    expect(rows.map((row) => [row.kind, row.name])).toEqual([["tool", "plan"]]);
    expect(rows[0].description).toBe("app.planMode.commandDescription");
  });

  it("labels skills and agents with their own kind and keeps the agent payload", () => {
    const agent = capabilityOptions({ query: "design", skills, agents, t }, 8);
    expect(agent.map((row) => [row.kind, row.name])).toEqual([["agent", "Designer"]]);
    expect(agent[0].agent).toBe(agents[0]);

    const skill = capabilityOptions({ query: "deploy", skills, agents: [], t }, 8);
    expect(skill.map((row) => [row.kind, row.name])).toEqual([["skill", "deploy"]]);
    expect(skill[0].agent).toBeUndefined();
  });

  it("ranks a prefix match ahead of a name match across kinds", () => {
    // "review" prefixes the Reviewer agent (score 0) and only sits inside
    // code-review's name (score 1).
    const rows = capabilityOptions({ query: "review", skills, agents, t }, 8);
    expect(rows.map((row) => [row.kind, row.name])).toEqual([
      ["agent", "Reviewer"],
      ["skill", "code-review"],
    ]);
  });

  it("ranks enabled skills ahead of disabled ones within one tier", () => {
    const tied: SkillMentionOption[] = [
      { name: "alpha", description: "handles ship" },
      { name: "beta", description: "handles ship" },
    ];
    const rows = capabilityOptions(
      {
        query: "ship",
        skills: tied,
        agents: [],
        isSkillEnabled: (name) => name === "beta",
        t,
      },
      8,
    );
    expect(rows.map((row) => row.name)).toEqual(["beta", "alpha"]);
  });

  it("caps the list at max and returns nothing when nothing matches", () => {
    const rows = capabilityOptions({ query: "", skills, agents, t }, 3);
    expect(rows).toHaveLength(3);
    // Commands first, then the rank-0 rows (agents) alphabetically.
    expect(rows.map((row) => row.name)).toEqual(["plan", "research", "Designer"]);
    expect(capabilityOptions({ query: "zzz", skills, agents, t }, 8)).toEqual([]);
  });
});
