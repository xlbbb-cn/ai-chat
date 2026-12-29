import { describe, expect, it } from "vitest";

import { blockPlainText, inlineDiff, planBlockOps } from "./planDiff";
import { createPlanMarkdown } from "./planEditorMarkdown";

const md = createPlanMarkdown();

describe("inlineDiff", () => {
  it("returns one equal segment for identical text", () => {
    expect(inlineDiff("same", "same")).toEqual([{ kind: "equal", text: "same" }]);
    expect(inlineDiff("", "")).toEqual([]);
  });

  it("marks an English insertion without touching the shared words", () => {
    expect(inlineDiff("hello world", "hello brave world")).toEqual([
      { kind: "equal", text: "hello " },
      { kind: "insert", text: "brave " },
      { kind: "equal", text: "world" },
    ]);
  });

  it("marks a deletion and a CJK insertion", () => {
    expect(inlineDiff("one two three", "one three")).toEqual([
      { kind: "equal", text: "one " },
      { kind: "delete", text: "two " },
      { kind: "equal", text: "three" },
    ]);
    const replaced = inlineDiff("读取配置", "读取全部配置");
    expect(replaced.some((segment) => segment.kind === "insert" && segment.text === "全部")).toBe(
      true,
    );
  });

  it("keeps both texts reconstructable and never repeats a kind", () => {
    const pairs: [string, string][] = [
      ["第一步：读取配置\n然后校验", "第一步：读取配置文件\n然后校验并记录"],
      ["a b c d", "a x c"],
      ["完全不一样", "totally different"],
      ["去掉尾巴的文字", "去掉尾巴"],
    ];
    for (const [prevText, curText] of pairs) {
      const segments = inlineDiff(prevText, curText);
      const cur = segments
        .filter((segment) => segment.kind !== "delete")
        .map((segment) => segment.text)
        .join("");
      const prev = segments
        .filter((segment) => segment.kind !== "insert")
        .map((segment) => segment.text)
        .join("");
      expect(cur).toBe(curText);
      expect(prev).toBe(prevText);
      for (let i = 1; i < segments.length; i += 1) {
        expect(segments[i].kind).not.toBe(segments[i - 1].kind);
      }
    }
  });
});

describe("blockPlainText", () => {
  it("reads inline text, code and line breaks like textContent", () => {
    expect(blockPlainText(md, "a **bold** and `code` here")).toBe("a bold and code here");
    expect(blockPlainText(md, "line one\nline two")).toBe("line one\nline two");
    // A hard break renders `<br>\n`: the newline is a text node too.
    expect(blockPlainText(md, "one  \ntwo")).toBe("one\ntwo");
  });

  it("reads a fence's code and a list's / table's cell text (markers are CSS)", () => {
    expect(blockPlainText(md, "```ts\nconst a = 1;\n```")).toBe("const a = 1;\n");
    expect(blockPlainText(md, "- one\n- two")).toBe("onetwo");
    expect(blockPlainText(md, "| a | b |\n| --- | --- |\n| 1 | 2 |")).toBe("ab12");
  });
});

describe("planBlockOps", () => {
  const same = "# Plan\n\nstep one\n\n- a\n- b\n";

  it("reports every block equal for the same document", () => {
    const ops = planBlockOps(same, same, md);
    expect(ops).toEqual([
      { kind: "equal", index: 0 },
      { kind: "equal", index: 1 },
      { kind: "equal", index: 2 },
    ]);
  });

  it("marks an appended block as added", () => {
    const ops = planBlockOps(same, `${same}\nstep two\n`, md);
    expect(ops.map((op) => op.kind)).toEqual(["equal", "equal", "equal", "added"]);
    expect(ops[3]).toEqual({ kind: "added", index: 3 });
  });

  it("marks a deleted block as removed, with the previous block's html", () => {
    const ops = planBlockOps(same, "# Plan\n\nstep one\n", md);
    expect(ops.map((op) => op.kind)).toEqual(["equal", "equal", "removed"]);
    const removed = ops[2];
    expect(removed.kind).toBe("removed");
    if (removed.kind === "removed") {
      expect(removed.prevIndex).toBe(2);
      expect(removed.html).toContain("<li>a</li>");
    }
  });

  it("marks a reworded paragraph as changed with an insert segment", () => {
    const ops = planBlockOps(same, "# Plan\n\nstep one and more\n\n- a\n- b\n", md);
    expect(ops.map((op) => op.kind)).toEqual(["equal", "changed", "equal"]);
    const changed = ops[1];
    expect(changed.kind).toBe("changed");
    if (changed.kind === "changed") {
      expect(changed.index).toBe(1);
      const inserted = changed.segments
        .filter((segment) => segment.kind === "insert")
        .map((segment) => segment.text)
        .join("");
      expect(inserted).toBe(" and more");
    }
  });

  it("treats a formatting-only change as changed with nothing to paint", () => {
    const ops = planBlockOps("hello *world*\n", "hello _world_\n", md);
    expect(ops.map((op) => op.kind)).toEqual(["changed"]);
    const changed = ops[0];
    if (changed.kind === "changed") {
      expect(changed.segments.every((segment) => segment.kind === "equal")).toBe(true);
    }
  });

  it("pairs an unrelated removal and addition as removed then added", () => {
    const prev = "Alpha paragraph about the old approach, with plenty of words to describe it.\n";
    const cur = "| x | y |\n| --- | --- |\n| 1 | 2 |\n";
    expect(planBlockOps(prev, cur, md).map((op) => op.kind)).toEqual(["removed", "added"]);
  });

  it("keeps shared blocks aligned across a reorder", () => {
    const prev = "## A\n\nalpha text\n\n## B\n\nbeta text\n";
    const cur = "## B\n\nbeta text\n\n## A\n\nalpha text\n";
    const ops = planBlockOps(prev, cur, md);
    const count = (kind: string) => ops.filter((op) => op.kind === kind).length;
    expect(count("equal")).toBe(2);
    expect(count("removed")).toBe(2);
    expect(count("added")).toBe(2);
  });
});
