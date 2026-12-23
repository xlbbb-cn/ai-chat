/**
 * Mention parsing decides what gets attached to a message, so the cases that
 * matter are the near-misses: an e-mail address is not a mention, `@@name` is a
 * `.data/tmp` path, a `#12-` range runs to EOF, and a query holding a stop
 * character closes the popup instead of offering a wrong file.
 */
import { describe, expect, it } from "vitest";
import { t } from "./i18n";
import type { WorkspaceFileEntry } from "./types";
import {
  activeMentionQuery,
  isMentionExpressible,
  parseFileMentions,
  pathOnlyMentions,
  scoreWorkspaceFile,
} from "./fileMention";

function file(path: string, name: string, ext = ""): WorkspaceFileEntry {
  return { path, name, ext, size: 0 };
}

describe("parseFileMentions", () => {
  it("finds a bare path token", () => {
    const [token, ...rest] = parseFileMentions("see @src/App.tsx now");
    expect(rest).toHaveLength(0);
    expect(token.path).toBe("src/App.tsx");
    expect(token.raw).toBe("@src/App.tsx");
    expect(token.hasRange).toBe(false);
    expect(token.start).toBe(4);
    expect(token.end).toBe(token.start + token.raw.length);
  });

  it("expands @@name to the .data/tmp folder", () => {
    const [token] = parseFileMentions("look at @@note.md");
    expect(token.path).toBe(".data/tmp/note.md");
  });

  it("parses the three range forms", () => {
    const [range] = parseFileMentions("@src/a.ts#12-24");
    expect([range.startLine, range.endLine, range.hasRange]).toEqual([12, 24, true]);

    const [single] = parseFileMentions("@src/a.ts#12");
    expect([single.startLine, single.endLine]).toEqual([12, 12]);

    const [toEof] = parseFileMentions("@src/a.ts#12-");
    expect([toEof.startLine, toEof.endLine, toEof.hasRange]).toEqual([12, undefined, true]);
  });

  it("ignores an @ that is not at a word boundary", () => {
    expect(parseFileMentions("mail me at user@example.com")).toEqual([]);
  });

  it("returns every mention in order", () => {
    const tokens = parseFileMentions("@a.ts and @dir/b.ts");
    expect(tokens.map((t) => t.path)).toEqual(["a.ts", "dir/b.ts"]);
  });

  it("returns nothing for plain prose", () => {
    expect(parseFileMentions("no mentions here")).toEqual([]);
  });
});

describe("pathOnlyMentions", () => {
  // The lead-in is a translated clause, so the expectation is built from the
  // same key: the test asserts the shape, not one locale's wording.
  const hint = (path: string) => t("app.fileMention.handoffHint", { path });

  it("replaces a tmp token with the lead-in and the path", () => {
    expect(pathOnlyMentions("@@BOOT.bin 跑一下", [".data/tmp/BOOT.bin"])).toBe(
      `${hint(".data/tmp/BOOT.bin")} 跑一下`,
    );
  });

  it("drops the @ of a project path and the range it could not honour", () => {
    expect(pathOnlyMentions("see @docs/a.bin#3-5 now", ["docs/a.bin"])).toBe(
      `see ${hint("docs/a.bin")} now`,
    );
  });

  it("leaves a mention of an attached file untouched", () => {
    const text = "@src/App.tsx and @@notes.md";
    expect(pathOnlyMentions(text, [".data/tmp/notes.md"])).toBe(
      `@src/App.tsx and ${hint(".data/tmp/notes.md")}`,
    );
  });

  it("leaves addresses and prose alone", () => {
    const text = "mail me at user@example.com, no mention here";
    expect(pathOnlyMentions(text, [".data/tmp/x.bin"])).toBe(text);
  });

  it("names every handed-over path once, and is stable twice", () => {
    const a = ".data/tmp/a.bin";
    const b = ".data/tmp/b.bin";
    const once = pathOnlyMentions("@@a.bin and @@b.bin", [a, b]);
    expect(once).toBe(`${hint(a)} and ${hint(b)}`);
    expect(pathOnlyMentions(once, [a, b])).toBe(once);
  });

  it("returns the text unchanged when nothing is handed over", () => {
    expect(pathOnlyMentions("@@a.bin", [])).toBe("@@a.bin");
  });
});

describe("activeMentionQuery", () => {
  it("returns the query the caret sits in", () => {
    expect(activeMentionQuery("hello @sr", 10)).toEqual({ start: 6, query: "sr" });
    expect(activeMentionQuery("hello @s", 9)).toEqual({ start: 6, query: "s" });
  });

  it("closes once the token is followed by whitespace", () => {
    expect(activeMentionQuery("hello @sr more", 15)).toBeNull();
  });

  it("ignores an @ inside a word", () => {
    expect(activeMentionQuery("user@ex", 7)).toBeNull();
  });

  it("keeps the @@ tmp form closed", () => {
    expect(activeMentionQuery("@@tmp", 5)).toBeNull();
  });

  it("closes on a stop character such as a line range", () => {
    expect(activeMentionQuery("@a#1", 4)).toBeNull();
  });

  it("returns null when there is no @ at all", () => {
    expect(activeMentionQuery("no mention", 10)).toBeNull();
  });
});

describe("isMentionExpressible", () => {
  it("rejects paths the tokenizer would cut in half", () => {
    expect(isMentionExpressible("src/a b.ts")).toBe(false);
    expect(isMentionExpressible("src/a#b.ts")).toBe(false);
    expect(isMentionExpressible("src/a@b.ts")).toBe(false);
    expect(isMentionExpressible("")).toBe(false);
  });

  it("accepts an ordinary workspace path", () => {
    expect(isMentionExpressible("src/App.tsx")).toBe(true);
    expect(isMentionExpressible(".data/tmp/note.md")).toBe(true);
  });
});

describe("scoreWorkspaceFile", () => {
  it("orders name prefix, then name substring, then path substring", () => {
    const app = file("src/App.tsx", "App.tsx", "tsx");
    expect(scoreWorkspaceFile(app, "")).toBe(3);
    expect(scoreWorkspaceFile(app, "app")).toBe(0);
    expect(scoreWorkspaceFile(app, "pp.t")).toBe(1);
    expect(scoreWorkspaceFile(app, "src/")).toBe(2);
    expect(scoreWorkspaceFile(app, "zzz")).toBeNull();
  });

  it("matches case-insensitively", () => {
    const app = file("src/App.tsx", "App.tsx", "tsx");
    expect(scoreWorkspaceFile(app, "APP")).toBe(0);
  });
});
