import MarkdownIt from "markdown-it";
import { describe, expect, it } from "vitest";
import { renderMarkdownBlocks, renderMarkdownBlocksCached } from "./markdownBlocks";

function renderer(): MarkdownIt {
  return new MarkdownIt({ html: false, linkify: false, breaks: true });
}

describe("renderMarkdownBlocksCached", () => {
  it("renders the blocks an uncached pass would render", () => {
    const md = renderer();
    const source = "first para\n\n```ts\nconst a = 1;\n```\n\n- a\n- b\n\n> quoted\n";
    const cache = new Map<string, string>();
    expect(renderMarkdownBlocksCached(md, source, cache)).toEqual(
      renderMarkdownBlocks(md, source),
    );
    expect(cache.size).toBe(4);
  });

  it("hands back the cached html of unchanged blocks and renders only a changed tail", () => {
    const md = renderer();
    const cache = new Map<string, string>();
    const head = "intro line\n\n```js\nlet x = 1;\n```\n\n";
    renderMarkdownBlocksCached(md, `${head}tail`, cache);
    let rendered = 0;
    const render = md.renderer.render.bind(md.renderer);
    md.renderer.render = ((tokens, options, env) => {
      rendered += 1;
      return render(tokens, options, env);
    }) as typeof md.renderer.render;
    const blocks = renderMarkdownBlocksCached(md, `${head}tail grows`, cache);
    expect(rendered).toBe(1);
    expect(blocks.length).toBe(3);
    expect(blocks[2]).toContain("tail grows");
  });

  it("drops blocks from the cache that the source no longer has", () => {
    const md = renderer();
    const cache = new Map<string, string>();
    renderMarkdownBlocksCached(md, "one\n\ntwo\n\nthree", cache);
    expect(cache.size).toBe(3);
    renderMarkdownBlocksCached(md, "one\n\ntwo", cache);
    expect(cache.size).toBe(2);
  });

  it("does not reuse an unchanged block across a change in reference definitions", () => {
    const md = renderer();
    const cache = new Map<string, string>();
    const link = "[see][ref]\n\n";
    const defined = renderMarkdownBlocksCached(md, `${link}[ref]: https://example.com`, cache);
    expect(defined[0]).toContain('href="https://example.com"');
    const unresolved = renderMarkdownBlocksCached(md, `${link}plain tail`, cache);
    expect(unresolved[0]).not.toContain('href="https://example.com"');
  });
});
