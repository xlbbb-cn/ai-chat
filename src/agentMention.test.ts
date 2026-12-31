/**
 * `+agent` shares the `#folder` anchor: the `+` opens its popup only as the
 * draft's first character or right after a line's `#folder` / `+agent` head.
 * `2 + 2`, `C++`, `请看 +design`, a `+` indented at the draft's start and a `+`
 * that opens a later line must never trigger it — and the send side reads the
 * token at the same anchor, so prose cannot embed a role either.
 */
import { describe, expect, it } from "vitest";
import {
  activeAgentQuery,
  agentTokenInsertion,
  hasAgentToken,
  isAgentTokenAnchor,
  placeAgentToken,
  scoreAgentMention,
  type AgentMentionOption,
} from "./agentMention";
import { activeSubWorkspaceQuery } from "./subWorkspaceMention";

/** The popup query for a draft with the caret at the end. */
function queryAt(text: string, caret = text.length) {
  return activeAgentQuery(text, caret);
}

/** Assert that `text` opens the popup on its final `+query` fragment. */
function expectQuery(text: string, query: string) {
  expect(queryAt(text)).toEqual({ start: text.length - query.length - 1, query });
}

describe("activeAgentQuery", () => {
  it("opens on a bare `+` at the head and on a typed agent token", () => {
    expect(queryAt("+")).toEqual({ start: 0, query: "" });
    expect(queryAt("+design")).toEqual({ start: 0, query: "design" });
  });

  it("opens right after the `+agent` and `#folder` head of the line", () => {
    // A second `+` follows the accepted first one.
    expectQuery("+a +b", "b");
    // …and a `+` follows an accepted `#folder`.
    expectQuery("#project +design", "design");
    expectQuery("#project +a +b", "b");
    // Mixed head: `+a`, a folder, then `+b`.
    expectQuery("+a #project +design", "design");
  });

  it("never opens on a `+` in prose", () => {
    expect(queryAt("请看 +design")).toBeNull();
    expect(queryAt("2 + 2")).toBeNull();
    expect(queryAt("C++")).toBeNull();
    // The anchor is the draft's first character: indentation and a later line
    // start are not one.
    expect(queryAt("  +design")).toBeNull();
    expect(queryAt("+design\n+more")).toBeNull();
    expect(queryAt("请改一下\n+design")).toBeNull();
    // A head word needs its trailing gap: `+a#project +b` never closed `+a`.
    expect(queryAt("+a#project +b")).toBeNull();
  });

  it("closes once the query holds a stop character", () => {
    expect(queryAt("+design #layer")).toBeNull();
    expect(queryAt("+design +")).toEqual({ start: 8, query: "" });
    expect(queryAt("+design @a")).toBeNull();
    expect(queryAt("+ design")).toBeNull();
  });

  it("finds the token the caret sits in, not the last one in the text", () => {
    expect(activeAgentQuery("+design and more", 4)).toEqual({ start: 0, query: "des" });
  });

  it("asks the anchor helper directly", () => {
    expect(isAgentTokenAnchor("+design", 0)).toBe(true);
    expect(isAgentTokenAnchor("#project +design", 9)).toBe(true);
    expect(isAgentTokenAnchor("请看 +design", 3)).toBe(false);
  });
});

describe("hasAgentToken", () => {
  it("matches a token at an anchor position, at a word boundary", () => {
    expect(hasAgentToken("+design 请改", "design")).toBe(true);
    expect(hasAgentToken("+design，请改", "design")).toBe(true);
    expect(hasAgentToken("#project +design 请改", "design")).toBe(true);
    expect(hasAgentToken("+a +design 请改", "design")).toBe(true);
  });

  it("does not match a different token or a longer one", () => {
    expect(hasAgentToken("+designer 请改", "design")).toBe(false);
    expect(hasAgentToken("no token here", "design")).toBe(false);
    expect(hasAgentToken("+design", "")).toBe(false);
  });

  it("does not read a token out of prose", () => {
    expect(hasAgentToken("请看 +design", "design")).toBe(false);
    expect(hasAgentToken("2 + design", "design")).toBe(false);
    // A token on a later line is not at the draft's head.
    expect(hasAgentToken("请改一下\n+design", "design")).toBe(false);
  });
});

describe("agentTokenInsertion", () => {
  it("leaves a caret that can already hold a token alone", () => {
    expect(agentTokenInsertion("", 0)).toBeNull();
    expect(agentTokenInsertion("+design ", 8)).toBeNull();
    expect(agentTokenInsertion("#project ", 9)).toBeNull();
  });

  it("moves the `+` to the head of the draft when the caret is in prose", () => {
    expect(agentTokenInsertion("fix the build", 13)).toEqual({ index: 0, fragment: "+ " });
    expect(agentTokenInsertion("请看", 2)).toEqual({ index: 0, fragment: "+ " });
  });

  it("keeps the existing `#folder` / `+agent` head in front of the `+`", () => {
    expect(agentTokenInsertion("#project fix it", 14)).toEqual({ index: 9, fragment: "+ " });
    expect(agentTokenInsertion("+design fix it", 12)).toEqual({ index: 8, fragment: "+ " });
  });

  it("adds no space when the insertion point ends a line or a word gap", () => {
    expect(agentTokenInsertion("#project \nfix it", 18)).toEqual({ index: 9, fragment: "+" });
  });
});

describe("placeAgentToken", () => {
  it("writes the token in place at an anchor", () => {
    expect(placeAgentToken("", 0, "design")).toEqual({ text: "+design", caret: 7 });
    expect(placeAgentToken("+design ", 8, "review")).toEqual({
      text: "+design +review",
      caret: 15,
    });
  });

  it("moves a token chosen from prose to the draft's head", () => {
    expect(placeAgentToken("fix the build", 13, "design")).toEqual({
      text: "+design fix the build",
      caret: 8,
    });
  });

  it("keeps an existing head in front and spaces the token from what follows", () => {
    expect(placeAgentToken("#project fix it", 14, "design")).toEqual({
      text: "#project +design fix it",
      caret: 17,
    });
  });
});

describe("scoreAgentMention", () => {
  const option: AgentMentionOption = {
    id: "a1",
    name: "嵌入工程师",
    token: "embedded",
    description: "嵌入式固件",
  };

  it("ranks a prefix first and hides an unrelated agent", () => {
    expect(scoreAgentMention(option, "emb")).toBe(0);
    expect(scoreAgentMention(option, "嵌入")).toBe(0);
    expect(scoreAgentMention(option, "固件")).toBe(2);
    expect(scoreAgentMention(option, "zzz")).toBeNull();
  });
});

describe("the `#` / `+` pair", () => {
  it("lets `#` and `+` follow each other, in either order", () => {
    expect(activeSubWorkspaceQuery("+design #pro", 12)).toEqual({ start: 8, query: "pro" });
    expect(activeAgentQuery("#project +design", 17)).toEqual({ start: 9, query: "design" });
  });

  it("reads the second `#` as an ordinary character, but still opens `+` after it", () => {
    // `#` triggers once: the head of a second `#` may not hold a folder.
    expect(activeSubWorkspaceQuery("#project #docs", 15)).toBeNull();
    // `+` accepts `#` words in its head, so this one still opens.
    expect(activeAgentQuery("#project #docs +design", 22)).toEqual({ start: 15, query: "design" });
  });
});
