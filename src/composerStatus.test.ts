/**
 * The composer's status bar states what the turn runs with, and it has to read
 * the send path's own rules: the draft's anchored `#folder` / `+agent` tokens
 * while the conversation has no reply yet, the frozen folder and session roles
 * afterwards, and the known `/skill` names in the draft. The near-misses
 * matter most — `#123`, `2 + 2`, `/usr/bin` are prose, and a token the user
 * deleted from the draft is no longer a choice.
 */
import { describe, expect, it } from "vitest";
import {
  composerContextValues,
  hasComposerContext,
  type ComposerContextInput,
} from "./composerStatus";

const AGENTS = [
  { name: "代码审查员", token: "reviewer" },
  { name: "架构师", token: "architect" },
];

function values(overrides: Partial<ComposerContextInput> = {}) {
  return composerContextValues({
    draft: "",
    pinnedSubWorkspace: "",
    embeddedAgents: [],
    sessionRoles: [],
    hasReply: false,
    knownSkills: ["code-plan", "pdf"],
    ...overrides,
  });
}

describe("composerContextValues", () => {
  it("reads the draft's #folder, +agent and /skill choices", () => {
    expect(
      values({
        draft: "#project +reviewer 看一下 /code-plan 的结论",
        embeddedAgents: AGENTS,
      }),
    ).toEqual({
      subWorkspace: "project",
      roles: ["代码审查员"],
      skills: ["code-plan"],
    });
  });

  it("states nothing for an empty draft in a fresh conversation", () => {
    const empty = values();
    expect(empty).toEqual({ subWorkspace: undefined, roles: [], skills: [] });
    expect(hasComposerContext(empty)).toBe(false);
  });

  it("drops a choice the user deleted from the draft", () => {
    // The token was accepted once; only one still in the draft is a choice.
    expect(
      values({ draft: "+reviewer 看看", embeddedAgents: AGENTS }).roles,
    ).toEqual(["代码审查员"]);
    expect(values({ draft: "看看", embeddedAgents: AGENTS }).roles).toEqual([]);
  });

  it("keeps the frozen folder once the draft is cleared", () => {
    expect(
      values({ pinnedSubWorkspace: "project", hasReply: true }).subWorkspace,
    ).toBe("project");
  });

  it("prefers the draft's folder to the pin before the first reply", () => {
    expect(
      values({ draft: "#other 看看", pinnedSubWorkspace: "project" })
        .subWorkspace,
    ).toBe("other");
  });

  it("reads roles from the session snapshot after the first reply", () => {
    const v = values({
      draft: "+architect 继续", // a draft token no longer travels
      embeddedAgents: AGENTS,
      sessionRoles: [{ id: "a1", name: "代码审查员" }],
      hasReply: true,
    });
    expect(v.roles).toEqual(["代码审查员"]);
    // The frozen folder speaks for the conversation, not a typed `#token`.
    expect(values({ draft: "#other 继续", pinnedSubWorkspace: "project", hasReply: true }).subWorkspace).toBe("project");
  });

  it("falls back to a role's id when the snapshot carries no name", () => {
    expect(
      values({ hasReply: true, sessionRoles: [{ id: "agent-7", name: "" }] })
        .roles,
    ).toEqual(["agent-7"]);
  });

  it("ignores prose that merely looks like a directive", () => {
    expect(
      values({
        draft: "修复 #123 的 2 + 2，看看 /usr/bin 和 /pdfs 目录",
        embeddedAgents: AGENTS,
      }),
    ).toEqual({ subWorkspace: undefined, roles: [], skills: [] });
  });

  it("lists each skill once, in the order it appears", () => {
    expect(values({ draft: "/pdf 然后 /code-plan 再 /pdf" }).skills).toEqual([
      "pdf",
      "code-plan",
    ]);
  });

  it("reports whether there is anything to state", () => {
    expect(hasComposerContext(values({ draft: "/pdf" }))).toBe(true);
    expect(hasComposerContext(values({ pinnedSubWorkspace: "project" }))).toBe(
      true,
    );
  });
});
