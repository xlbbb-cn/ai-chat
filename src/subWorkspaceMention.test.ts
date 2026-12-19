/**
 * `#folder` is the composer token that pins a conversation to a sub-workspace,
 * so the detector's near-misses are what matter: a `@path#12` line range, a
 * Markdown heading, `C#`, and a query holding whitespace must never open the
 * popup — while `#` alone must, so the folder list appears.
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

describe("activeSubWorkspaceQuery", () => {
  it("opens on a bare `#` and on a typed folder name", () => {
    expect(queryAt("#")).toEqual({ start: 0, query: "" });
    expect(queryAt("#pro")).toEqual({ start: 0, query: "pro" });
    expect(queryAt("please #workspace/ap")).toEqual({ start: 7, query: "workspace/ap" });
  });

  it("only starts at a word boundary", () => {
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
  it("matches a whole-word token, with or without trailing punctuation", () => {
    expect(hasSubWorkspaceToken("#project 开始", "project")).toBe(true);
    expect(hasSubWorkspaceToken("use #project，please", "project")).toBe(true);
    expect(hasSubWorkspaceToken("in #workspace/app now", "workspace/app")).toBe(true);
  });

  it("does not match a different folder or a longer token", () => {
    expect(hasSubWorkspaceToken("#projects", "project")).toBe(false);
    expect(hasSubWorkspaceToken("#workspace/app", "workspace")).toBe(false);
    expect(hasSubWorkspaceToken("no token here", "project")).toBe(false);
    expect(hasSubWorkspaceToken("#project", "")).toBe(false);
  });
});

describe("firstSubWorkspaceToken", () => {
  it("reads the folder out of a draft", () => {
    expect(firstSubWorkspaceToken("#workspace/app fix the build")).toBe("workspace/app");
    expect(firstSubWorkspaceToken("see #project.")).toBe("project");
    expect(firstSubWorkspaceToken("no folder")).toBe("");
    // The `#12` of an `@file` range is not a folder.
    expect(firstSubWorkspaceToken("@src/App.tsx#12")).toBe("");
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
