/**
 * `#folder` is the composer token that pins a conversation to a sub-workspace,
 * and its anchor is what keeps prose out of it: only the draft's first
 * character or the spot right after a line's `+agent` head may carry a token.
 * A `@path#12` range, a Markdown heading, `C#`, `see #123` and a second `#`
 * after an accepted token must never open the popup — while a bare `#` at the
 * head must, so the folder list appears.
 */
import { describe, expect, it } from "vitest";
import {
  activeSubWorkspaceQuery,
  firstSubWorkspaceToken,
  hasSubWorkspaceToken,
  isSubWorkspaceQueryValid,
  rankSubWorkspaceOptions,
  stripSubWorkspaceTokens,
  subWorkspacePrefix,
  subWorkspaceTokenInsertion,
  type SubWorkspaceOption,
} from "./subWorkspaceMention";

function folder(path: string): SubWorkspaceOption {
  return { path, name: path.slice(path.lastIndexOf("/") + 1) };
}

const FOLDERS = [
  folder("docs"),
  folder("project"),
  folder("project/src"),
  folder("project/docs"),
  folder("workspace"),
  folder("workspace/app"),
];

/** The popup query for a draft with the caret at the end. */
function queryAt(text: string, caret = text.length) {
  return activeSubWorkspaceQuery(text, caret);
}

/** Assert that `text` opens the popup on its final `#query` fragment. */
function expectQuery(text: string, query: string) {
  expect(queryAt(text)).toEqual({ start: text.length - query.length - 1, query });
}

describe("activeSubWorkspaceQuery", () => {
  it("opens on a bare `#` at the head and on a typed folder name", () => {
    expect(queryAt("#")).toEqual({ start: 0, query: "" });
    expect(queryAt("#pro")).toEqual({ start: 0, query: "pro" });
    expect(queryAt("#workspace/ap")).toEqual({ start: 0, query: "workspace/ap" });
  });

  it("opens right after the line's `+agent` head", () => {
    expectQuery("+design #", "");
    expectQuery("+design #pro", "pro");
    expectQuery("+embedded #workspace/ap", "workspace/ap");
    // Several `+token` words in the head, and leading indentation.
    expectQuery("+a +b #pro", "pro");
    expectQuery("  +a #pro", "pro");
    // The head of a later line counts: the grammar is per line.
    expectQuery("请先读代码\n+design #pro", "pro");
  });

  it("never opens on a `#` in prose", () => {
    expect(queryAt("please #workspace/ap")).toBeNull();
    expect(queryAt("see #123 for the issue")).toBeNull();
    expect(queryAt("hello #pro")).toBeNull();
    // A second `#` after an accepted token is not a new choice.
    expect(queryAt("#project #docs")).toBeNull();
    // `+design` without its closing space is not a head.
    expect(queryAt("+design#pro")).toBeNull();
    // The head must be on the `#`'s own line.
    expect(queryAt("+design\n#pro")).toBeNull();
  });

  it("still refuses a `#` glued to a word, a heading and a stop character", () => {
    // A line range on an `@file` mention is not a folder.
    expect(queryAt("@src/App.tsx#12")).toBeNull();
    expect(queryAt("see @src/App.tsx#12-24")).toBeNull();
    // `C#` is a language, not a mention.
    expect(queryAt("C#")).toBeNull();
  });

  it("leaves Markdown headings alone", () => {
    expect(queryAt("# ")).toBeNull();
    expect(queryAt("## chapter")).toBeNull();
    expect(queryAt("# heading")).toBeNull();
  });

  it("closes once the query holds a stop character", () => {
    expect(queryAt("# project")).toBeNull();
    expect(queryAt("#pro@ject")).toBeNull();
  });

  it("finds the token the caret sits in, not the last one in the text", () => {
    // The caret is inside `#pro` of a draft that also ends with prose.
    expect(activeSubWorkspaceQuery("#pro and more", 4)).toEqual({ start: 0, query: "pro" });
  });
});

describe("subWorkspaceTokenInsertion", () => {
  it("leaves a caret that can already hold a token alone", () => {
    expect(subWorkspaceTokenInsertion("", 0)).toBeNull();
    expect(subWorkspaceTokenInsertion("+design ", 8)).toBeNull();
  });

  it("moves the `#` to the head of the draft when the caret is in prose", () => {
    expect(subWorkspaceTokenInsertion("fix the build", 13)).toEqual({ index: 0, fragment: "# " });
    // A caret at index 0 in front of words would glue them into the query.
    expect(subWorkspaceTokenInsertion("fix the build", 0)).toEqual({ index: 0, fragment: "# " });
    expect(subWorkspaceTokenInsertion("#pro", 0)).toEqual({ index: 0, fragment: "# " });
    // After a token the spot is no longer an anchor: a second `#` there would
    // sit behind words the grammar already closed.
    expect(subWorkspaceTokenInsertion("#pro", 4)).toEqual({ index: 0, fragment: "# " });
  });

  it("keeps a `+agent` head in front of the `#`", () => {
    expect(subWorkspaceTokenInsertion("+design fix it", 12)).toEqual({ index: 8, fragment: "# " });
    // A caret right after the head still cannot swallow the prose that follows.
    expect(subWorkspaceTokenInsertion("+design 请改", 8)).toEqual({ index: 8, fragment: "# " });
  });

  it("adds no space when the insertion point ends a line or a word gap", () => {
    expect(subWorkspaceTokenInsertion("+design \nfix it", 15)).toEqual({ index: 8, fragment: "#" });
  });
});

describe("subWorkspacePrefix", () => {
  it("narrows to the folder the next level belongs to", () => {
    expect(subWorkspacePrefix("")).toBe("");
    expect(subWorkspacePrefix("pro")).toBe("");
    expect(subWorkspacePrefix("workspace/")).toBe("workspace/");
    expect(subWorkspacePrefix("workspace/ap")).toBe("workspace/");
  });
});

describe("rankSubWorkspaceOptions", () => {
  it("lists the workspace's top-level folders for an empty query", () => {
    const paths = rankSubWorkspaceOptions(FOLDERS, "", 20).map((o) => o.path);
    expect(paths).toEqual(["docs", "project", "workspace"]);
  });

  it("ranks a name prefix first and hides deeper folders", () => {
    const paths = rankSubWorkspaceOptions(FOLDERS, "pro", 20).map((o) => o.path);
    expect(paths).toEqual(["project"]);
  });

  it("lists one level inside the typed prefix", () => {
    const paths = rankSubWorkspaceOptions(FOLDERS, "project/", 20).map((o) => o.path);
    expect(paths).toEqual(["project/docs", "project/src"]);
    // A name-prefix match ranks above a mere substring match.
    expect(rankSubWorkspaceOptions(FOLDERS, "project/s", 20).map((o) => o.path)).toEqual([
      "project/src",
      "project/docs",
    ]);
  });

  it("caps the list", () => {
    expect(rankSubWorkspaceOptions(FOLDERS, "", 2)).toHaveLength(2);
  });
});

describe("isSubWorkspaceQueryValid", () => {
  it("accepts a plain or nested folder name", () => {
    expect(isSubWorkspaceQueryValid("project")).toBe(true);
    expect(isSubWorkspaceQueryValid("workspace/app")).toBe(true);
    expect(isSubWorkspaceQueryValid("project/")).toBe(true);
  });

  it("refuses names that cannot be a folder inside the workspace", () => {
    expect(isSubWorkspaceQueryValid("")).toBe(false);
    expect(isSubWorkspaceQueryValid("/")).toBe(false);
    expect(isSubWorkspaceQueryValid("..")).toBe(false);
    expect(isSubWorkspaceQueryValid("a/../b")).toBe(false);
    expect(isSubWorkspaceQueryValid(".data")).toBe(false);
    expect(isSubWorkspaceQueryValid("a/.hidden")).toBe(false);
    expect(isSubWorkspaceQueryValid("bad:name")).toBe(false);
    expect(isSubWorkspaceQueryValid("a//b")).toBe(false);
  });
});

describe("hasSubWorkspaceToken", () => {
  it("matches an anchored token, with or without trailing punctuation", () => {
    expect(hasSubWorkspaceToken("#project 开始", "project")).toBe(true);
    expect(hasSubWorkspaceToken("#project，please", "project")).toBe(true);
    expect(hasSubWorkspaceToken("+design #workspace/app now", "workspace/app")).toBe(true);
  });

  it("does not match a different folder or a longer token", () => {
    expect(hasSubWorkspaceToken("#projects", "project")).toBe(false);
    expect(hasSubWorkspaceToken("#workspace/app", "workspace")).toBe(false);
    expect(hasSubWorkspaceToken("no token here", "project")).toBe(false);
    expect(hasSubWorkspaceToken("#project", "")).toBe(false);
  });

  it("does not read a token out of prose", () => {
    expect(hasSubWorkspaceToken("use #project，please", "project")).toBe(false);
    expect(hasSubWorkspaceToken("see #123 for the issue", "123")).toBe(false);
    expect(hasSubWorkspaceToken("@src/App.tsx#12", "12")).toBe(false);
  });
});

describe("firstSubWorkspaceToken", () => {
  it("reads the folder out of a draft", () => {
    expect(firstSubWorkspaceToken("#workspace/app fix the build")).toBe("workspace/app");
    expect(firstSubWorkspaceToken("#project. fix the build")).toBe("project");
    expect(firstSubWorkspaceToken("+design #project fix the build")).toBe("project");
    expect(firstSubWorkspaceToken("no folder")).toBe("");
  });

  it("ignores a `#` typed in prose", () => {
    // The `#12` of an `@file` range is not a folder.
    expect(firstSubWorkspaceToken("@src/App.tsx#12")).toBe("");
    expect(firstSubWorkspaceToken("see #123 for the issue")).toBe("");
    expect(firstSubWorkspaceToken("please #workspace/ap")).toBe("");
    // …a head-anchored token on a later line still counts.
    expect(firstSubWorkspaceToken("see #123\n+a #project")).toBe("project");
  });
});

describe("stripSubWorkspaceTokens", () => {
  it("drops every `#folder` token and nothing else", () => {
    expect(stripSubWorkspaceTokens("fix #project the build")).toBe("fix the build");
    expect(stripSubWorkspaceTokens("#project fix #docs it")).toBe("fix it");
    expect(stripSubWorkspaceTokens("@src/App.tsx#12 stays")).toBe("@src/App.tsx#12 stays");
    expect(stripSubWorkspaceTokens("plain text")).toBe("plain text");
  });
});
