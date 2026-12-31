/**
 * The composer's directives — `#folder`, `+agent`, `/skill` — are instructions
 * to the model, not prose. The bubble hides exactly those tokens (the
 * composer's status bar states the choices), so what matters here is the
 * near-misses: `#123` in prose, `2 + 2`, `/usr/bin`, and a token that is only a
 * prefix of a longer word must all stay untouched.
 */
import { describe, expect, it } from "vitest";
import {
  composerDirectiveSpans,
  directiveOnlySkillText,
  stripTitleDirectives,
  type ComposerDirectives,
} from "./utils/composerDirectives";
import { skillTokensIn } from "./slashMention";

const DIRECTIVES: ComposerDirectives = {
  subWorkspace: "project",
  agentTokens: ["设计", "reviewer"],
  skills: ["pdf", "code-review"],
};

/** The text the spans cover, in order. */
function hidden(text: string, directives: ComposerDirectives = DIRECTIVES) {
  return composerDirectiveSpans(text, directives).map((span) =>
    text.slice(span.start, span.end),
  );
}

describe("composerDirectiveSpans", () => {
  it("finds each kind of directive", () => {
    expect(
      hidden("#project 帮我看 @src/App.tsx\n+设计 检查一下\n/pdf 读这个"),
    ).toEqual(["#project", "+设计", "/pdf"]);
  });

  it("requires a word boundary before the token", () => {
    // `@src/App.tsx#12` is a line range, `foo#project` is a word.
    expect(hidden("@src/App.tsx#12 看看")).toEqual([]);
    expect(hidden("foo#project")).toEqual([]);
    expect(hidden("x+设计")).toEqual([]);
    expect(hidden("a/pdf")).toEqual([]);
  });

  it("requires a boundary after the token", () => {
    // `+设计` is a prefix of this word, not a token.
    expect(hidden("+设计师 你好")).toEqual([]);
    expect(hidden("#projects 列表")).toEqual([]);
    expect(hidden("/pdfs 目录")).toEqual([]);
    // Punctuation ends a token.
    expect(hidden("用 #project，然后 /pdf.")).toEqual(["#project", "/pdf"]);
  });

  it("leaves prose that merely looks like a directive alone", () => {
    expect(hidden("修复 #123 的问题")).toEqual([]);
    expect(hidden("2 + 2 = 4")).toEqual([]);
    expect(hidden("看看 /usr/bin 里的东西")).toEqual([]);
  });

  it("matches nothing without directives", () => {
    expect(hidden("#project +设计 /pdf", {})).toEqual([]);
  });
});

describe("directiveOnlySkillText", () => {
  it("shows the skill name when the message is only a `/skill` token", () => {
    expect(directiveOnlySkillText("/code-review", { skills: ["code-review"] })).toBe(
      "code-review",
    );
    expect(directiveOnlySkillText("/pdf  ", { skills: ["pdf"] })).toBe("pdf");
  });

  it("shows every invoked skill, in order", () => {
    expect(
      directiveOnlySkillText("/pdf /code-review", { skills: ["pdf", "code-review"] }),
    ).toBe("pdf code-review");
  });

  it("hides as usual once the message has prose of its own", () => {
    expect(directiveOnlySkillText("/pdf 读一下这个", { skills: ["pdf"] })).toBeNull();
  });

  it("keeps folder and role tokens hidden when they are all the message holds", () => {
    expect(
      directiveOnlySkillText("#project +设计", {
        subWorkspace: "project",
        agentTokens: ["设计"],
      }),
    ).toBeNull();
  });
});

describe("stripTitleDirectives", () => {
  it("drops the folder and the leading role words", () => {
    expect(stripTitleDirectives("#project +设计 帮我看这个文件", "project")).toBe(
      "帮我看这个文件",
    );
    expect(stripTitleDirectives("+设计 +reviewer\n检查一下", "project")).toBe(
      "检查一下",
    );
  });

  it("drops the `/skill` token the message invoked", () => {
    const known = ["code-plan", "pdf"];
    expect(stripTitleDirectives("/code-plan 帮我看这个组件", "", known)).toBe(
      "帮我看这个组件",
    );
    // A role word behind the skill token still goes: it is the head now.
    expect(stripTitleDirectives("/code-plan +设计 检查一下", "", known)).toBe(
      "检查一下",
    );
    expect(stripTitleDirectives("#project /pdf 读这个", "project", known)).toBe(
      "读这个",
    );
  });

  it("keeps a `/word` that names no known skill", () => {
    const known = ["code-plan", "pdf"];
    // The grammar alone would eat the first two; the known-name set saves them.
    expect(stripTitleDirectives("/usr/bin 里有什么", "", known)).toBe(
      "/usr/bin 里有什么",
    );
    expect(stripTitleDirectives("/pdfs 目录在哪", "", known)).toBe(
      "/pdfs 目录在哪",
    );
    expect(stripTitleDirectives("比例 1/2 而已", "", known)).toBe(
      "比例 1/2 而已",
    );
  });

  it("leaves an empty title when the message was only a skill token", () => {
    // The caller falls back to `history.titleEmpty`.
    expect(stripTitleDirectives("/code-plan", "", ["code-plan"])).toBe("");
  });

  it("keeps `#` that is not the session's folder", () => {
    // `#123` in prose is an issue number, not a sub-workspace.
    expect(stripTitleDirectives("修复 #123 的问题", "project")).toBe(
      "修复 #123 的问题",
    );
    expect(stripTitleDirectives("#123 的问题", "")).toBe("#123 的问题");
  });

  it("flattens the message to one line", () => {
    expect(stripTitleDirectives("第一行\n第二行")).toBe("第一行 第二行");
  });
});

describe("skillTokensIn", () => {
  const KNOWN = ["pdf", "code-review", "docs"];

  it("reads the known skills a message invoked, once each", () => {
    expect(skillTokensIn("/pdf 读一下这个 /pdf", KNOWN)).toEqual(["pdf"]);
    expect(skillTokensIn("先 /docs 再 /code-review", KNOWN)).toEqual([
      "docs",
      "code-review",
    ]);
  });

  it("ignores paths, fractions and unknown names", () => {
    expect(skillTokensIn("看看 /usr/bin/env", KNOWN)).toEqual([]);
    expect(skillTokensIn("比例 1/2 而已", KNOWN)).toEqual([]);
    expect(skillTokensIn("/unknown 一下", KNOWN)).toEqual([]);
  });

  it("takes the sentence punctuation out of the token", () => {
    expect(skillTokensIn("用 /pdf，然后 /docs。", KNOWN)).toEqual([
      "pdf",
      "docs",
    ]);
  });
});
