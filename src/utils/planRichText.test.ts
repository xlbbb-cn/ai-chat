import { describe, expect, it } from "vitest";

import {
  escapeMarkdownText,
  mdElement,
  mdText,
  renderMdBlock,
  serializePlanBlocks,
  type PlanBlockSnapshot,
} from "./htmlToMarkdown";
import { renderMarkdownBlocks, splitMarkdownBlocks } from "./markdownBlocks";
import { createPlanMarkdown } from "./planEditorMarkdown";

describe("escapeMarkdownText", () => {
  it("escapes inline markdown specials and angle brackets", () => {
    expect(escapeMarkdownText("a *b* and _c_")).toBe("a \\*b\\* and \\_c\\_");
    expect(escapeMarkdownText("[d] `e`")).toBe("\\[d\\] \\`e\\`");
    expect(escapeMarkdownText("back\\slash")).toBe("back\\\\slash");
    expect(escapeMarkdownText("<div> & <b>")).toBe("&lt;div&gt; & &lt;b&gt;");
  });

  it("escapes block markers only at the start of a line", () => {
    expect(escapeMarkdownText("# heading")).toBe("\\# heading");
    expect(escapeMarkdownText("- item")).toBe("\\- item");
    expect(escapeMarkdownText("1. item")).toBe("1\\. item");
    expect(escapeMarkdownText("a - b, # here, > there")).toBe("a - b, # here, &gt; there");
  });
});

describe("renderMdBlock", () => {
  it("renders headings and paragraphs with inline marks", () => {
    expect(renderMdBlock(mdElement("h2", [mdText("Scope")]))).toBe("## Scope");
    expect(
      renderMdBlock(
        mdElement("p", [
          mdText("a "),
          mdElement("strong", [mdText("bold")]),
          mdText(" "),
          mdElement("em", [mdText("it")]),
          mdText(" "),
          mdElement("code", [mdText("x = 1")]),
        ]),
      ),
    ).toBe("a **bold** *it* `x = 1`");
  });

  it("renders nested lists with two-space indentation", () => {
    const list = mdElement("ul", [
      mdElement("li", [mdText("one")]),
      mdElement("li", [mdText("two"), mdElement("ul", [mdElement("li", [mdText("two.a")])])]),
    ]);
    expect(renderMdBlock(list)).toBe("- one\n- two\n  - two.a");
  });

  it("numbers an ordered list and honours start", () => {
    const list = mdElement(
      "ol",
      [mdElement("li", [mdText("a")]), mdElement("li", [mdText("b")])],
      { start: "3" },
    );
    expect(renderMdBlock(list)).toBe("3. a\n4. b");
  });

  it("renders blockquotes line by line", () => {
    const quote = mdElement("blockquote", [
      mdElement("p", [mdText("first")]),
      mdElement("p", [mdText("second")]),
    ]);
    expect(renderMdBlock(quote)).toBe("> first\n>\n> second");
  });

  it("fences code with its language and a fence longer than any backtick run", () => {
    const fence = mdElement("pre", [
      mdElement("code", [mdText("const a = 1;\nconsole.log(a);\n")], { class: "language-js" }),
    ]);
    expect(renderMdBlock(fence)).toBe("```js\nconst a = 1;\nconsole.log(a);\n```");
    const tricky = mdElement("pre", [mdElement("code", [mdText("```\ninner\n")])]);
    expect(renderMdBlock(tricky)).toBe("````\n```\ninner\n````");
  });

  it("renders a GFM table, padding short rows and escaping pipes", () => {
    const table = mdElement("table", [
      mdElement("thead", [
        mdElement("tr", [mdElement("th", [mdText("a")]), mdElement("th", [mdText("b")])]),
      ]),
      mdElement("tbody", [
        mdElement("tr", [
          mdElement("td", [mdText("x|y")]),
          mdElement("td", [mdElement("strong", [mdText("2")])]),
        ]),
        mdElement("tr", [mdElement("td", [mdText("only")])]),
      ]),
    ]);
    expect(renderMdBlock(table)).toBe(
      "| a | b |\n| --- | --- |\n| x\\|y | **2** |\n| only |  |",
    );
  });

  it("renders a rule and treats a div wrapper as flow", () => {
    expect(renderMdBlock(mdElement("hr"))).toBe("---");
    expect(
      renderMdBlock(
        mdElement("div", [mdElement("p", [mdText("a")]), mdElement("p", [mdText("b")])]),
      ),
    ).toBe("a\n\nb");
  });

  it("keeps a hard line break as two trailing spaces", () => {
    expect(
      renderMdBlock(mdElement("p", [mdText("one"), mdElement("br"), mdText("two")])),
    ).toBe("one  \ntwo");
  });

  it("skips diff paint by attribute but keeps the user's own strikethrough", () => {
    // A red strike from the review overlay carries data-plan-diff — not content.
    expect(
      renderMdBlock(
        mdElement("p", [
          mdText("keep"),
          mdElement("del", [mdText(" gone")], { "data-plan-diff": "del" }),
          mdText(" this"),
        ]),
      ),
    ).toBe("keep this");
    // A strike the user typed is a plain <del> and must round-trip.
    expect(renderMdBlock(mdElement("p", [mdElement("del", [mdText("struck")])]))).toBe(
      "~~struck~~",
    );
    // A green highlight wraps content in a span — the content stays.
    expect(
      renderMdBlock(
        mdElement("p", [
          mdText("a "),
          mdElement("span", [mdText("new")], { "data-plan-diff": "add", class: "plan-rt-add" }),
          mdText(" b"),
        ]),
      ),
    ).toBe("a new b");
    // A deleted-block ghost at block level is skipped whole.
    expect(
      renderMdBlock(
        mdElement("p", [
          mdText("now"),
          mdElement("div", [mdElement("p", [mdText("was")])], {
            "data-plan-diff": "del",
            class: "plan-rt-del-block",
          }),
          mdText("after"),
        ]),
      ),
    ).toBe("nowafter");
  });

  it("serializes a link from data-link-href and an image from its kept source", () => {
    const link = mdElement("a", [mdText("docs")], {
      "data-link-href": "https://example.com/a b",
      class: "plan-rt-link message-link",
      "data-link-kind": "web",
      "data-link-url": "https://example.com/a b",
    });
    expect(renderMdBlock(mdElement("p", [link]))).toBe("[docs](<https://example.com/a b>)");

    expect(
      renderMdBlock(
        mdElement("p", [
          mdElement("img", [], {
            alt: "pic",
            src: "data:image/png;base64,AAAA",
            "data-plan-image-src": "data:image/png;base64,AAAA",
          }),
        ]),
      ),
    ).toBe("![pic](data:image/png;base64,AAAA)");

    // A refused image's alt-text span still writes the image Markdown back.
    expect(
      renderMdBlock(
        mdElement("p", [
          mdElement("span", [mdText("alt")], {
            "data-plan-image-src": "figures/a.png",
            "data-plan-image-alt": "alt",
          }),
        ]),
      ),
    ).toBe("![alt](figures/a.png)");
  });
});

describe("serializePlanBlocks", () => {
  const blocks = ["# Title", "paragraph one", "- a\n- b"];
  const initialHtml = [
    '<h1 data-md-idx="0">Title</h1>',
    '<p data-md-idx="1">paragraph one</p>',
    '<ul data-md-idx="2"><li>a</li><li>b</li></ul>',
  ];
  const original = "# Title\n\nparagraph one\n\n- a\n- b\n";

  it("returns the original document verbatim when nothing was touched", () => {
    const children: PlanBlockSnapshot[] = blocks.map((_, index) => ({
      html: initialHtml[index],
      markdown: "ignored",
      mdIndex: index,
    }));
    expect(serializePlanBlocks(blocks, initialHtml, original, children)).toBe(original);
  });

  it("rewrites only the changed block and keeps the others byte for byte", () => {
    const children: PlanBlockSnapshot[] = [
      { html: initialHtml[0], markdown: "ignored — untouched", mdIndex: 0 },
      {
        html: '<p data-md-idx="1">paragraph <strong>one</strong></p>',
        markdown: "paragraph **one**",
        mdIndex: 1,
      },
      { html: initialHtml[2], markdown: "ignored — untouched", mdIndex: 2 },
    ];
    expect(serializePlanBlocks(blocks, initialHtml, original, children)).toBe(
      "# Title\n\nparagraph **one**\n\n- a\n- b\n",
    );
  });

  it("serializes a split block and an inserted block in place", () => {
    const children: PlanBlockSnapshot[] = [
      { html: initialHtml[0], markdown: "", mdIndex: 0 },
      { html: '<p data-md-idx="1">paragraph</p>', markdown: "paragraph", mdIndex: 1 },
      { html: "<p>new</p>", markdown: "new", mdIndex: null },
    ];
    expect(serializePlanBlocks(blocks, initialHtml, original, children)).toBe(
      "# Title\n\nparagraph\n\nnew\n",
    );
  });

  it("returns an empty string for an emptied document", () => {
    expect(serializePlanBlocks(blocks, initialHtml, original, [])).toBe("");
  });
});

describe("splitMarkdownBlocks", () => {
  const md = createPlanMarkdown();

  it("slices the source lines of each top-level block", () => {
    const source = "# Title\n\nparagraph one\n\n- item a\n- item b\n\n```\ncode\n```\n";
    const blocks = splitMarkdownBlocks(md, source);
    expect(blocks).toEqual(["# Title", "paragraph one", "- item a\n- item b", "```\ncode\n```"]);
    expect(blocks.join("\n\n") + "\n").toBe(source);
  });

  it("lines up with the rendered blocks and covers tables, quotes and rules", () => {
    const source = "| a | b |\n| --- | --- |\n| 1 | 2 |\n\n> quote\n\n---\n\n**para**\n";
    const blocks = splitMarkdownBlocks(md, source);
    expect(blocks).toEqual([
      "| a | b |\n| --- | --- |\n| 1 | 2 |",
      "> quote",
      "---",
      "**para**",
    ]);
    expect(blocks.length).toBe(renderMarkdownBlocks(md, source).length);
    expect(blocks.join("\n\n") + "\n").toBe(source);
  });
});

describe("createPlanMarkdown", () => {
  const md = createPlanMarkdown();

  it("renders links with data attributes only — never an href", () => {
    const html = md.render("see [docs](https://example.com/a) and <https://example.org>");
    expect(html).toContain('data-link-href="https://example.com/a"');
    expect(html).toContain("plan-rt-link message-link");
    expect(html).toContain('data-link-kind="web"');
    expect(html).toContain('data-link-url="https://example.com/a"');
    expect(html).not.toMatch(/\shref=/);
    expect(html).toContain('data-link-kind="web"');
    expect(html).toContain("https://example.org");
  });

  it("keeps a non-whitelisted destination as plain, unclickable text", () => {
    const html = md.render("[x](javascript:alert(1))");
    expect(html).toContain('<a data-link-href="javascript:alert(1)">');
    expect(html).not.toContain("plan-rt-link");
    expect(html).not.toMatch(/\shref=/);
  });

  it("renders safe and workspace images, the rest as alt text with the source kept", () => {
    const safe = md.render("![a](data:image/png;base64,AAAA)");
    expect(safe).toContain("<img ");
    expect(safe).toContain("data-plan-image-src=");
    expect(safe).toContain("plan-rt-image");

    const local = md.render("![pic](figures/a.png)");
    expect(local).toContain("plan-rt-image-local");
    expect(local).toContain('data-local-src="figures/a.png"');

    const refused = md.render("![alt](../secret.exe)");
    expect(refused).not.toContain("<img");
    expect(refused).toContain("plan-rt-image-literal");
    expect(refused).toContain('data-plan-image-src="../secret.exe"');

    expect(md.render("$x$")).toContain("$x$");
  });

  it("still renders the formatting a plan uses", () => {
    const html = md.render("# T\n\n**b** ~~s~~\n\n| a |\n| --- |\n| 1 |\n");
    expect(html).toContain("<h1>T</h1>");
    expect(html).toContain("<strong>b</strong>");
    expect(html).toContain("<s>s</s>");
    expect(html).toContain("<table>");
  });
});
