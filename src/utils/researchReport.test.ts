import { describe, expect, it } from "vitest";

import {
  CITATION_RE,
  citationNumbers,
  estimateReadMinutes,
  parseResearchReport,
  sourceAnchor,
} from "./researchReport";

const SAMPLE = [
  "# Why multi-step agents feel slow",
  "",
  "> An analysis of 1.4 million production runs shows tool waits and cold prompt caches now outpace model generation.",
  "",
  "## Key findings",
  "",
  "- Median first-token latency fell to **310 ms** this year [1][6].",
  "- p95 waits still spike 3.1x when long system prompts miss the KV cache [2].",
  "",
  "## Where the time goes",
  "",
  "```kpi",
  "310 ms | Median TTFT | -38% YoY",
  "164 tok/s | Mid-tier decode | +54% YoY",
  "```",
  "",
  "Paragraph with citation [2, 4].",
  "",
  "```bars Sustained decode speed (16k cached prefix)",
  "Harborline Fast (FP8) | 215 tok/s",
  "Claude Sonnet 4.5 | 164 tok/s",
  "```",
  "",
  "| Model tier | TTFT p95 |",
  "| --- | --- |",
  "| Hosted | 310 ms |",
  "",
  "> **Keep the prefix stable**",
  "> Place timestamps last.",
  "",
  "### Cost and latency by tier",
  "",
  "1. First recommendation",
  "",
  "## Sources",
  "",
  "1. [Harborline Production Agent Telemetry](https://harborline.dev/research/q3) — harborline.dev · Oct 2026",
  "   Across 1.4M production agent traces.",
  "2. [Anthropic prompt caching docs](https://docs.anthropic.com/caching) — docs.anthropic.com · Aug 2026",
].join("\n");

describe("parseResearchReport", () => {
  it("reads the title, deck, sections and sources of the dialect", () => {
    const report = parseResearchReport(SAMPLE);
    expect(report.title).toBe("Why multi-step agents feel slow");
    expect(report.deck).toBe(
      "An analysis of 1.4 million production runs shows tool waits and cold prompt caches now outpace model generation.",
    );
    expect(report.sections.map((s) => s.heading)).toEqual([
      "Key findings",
      "Where the time goes",
      "Cost and latency by tier",
    ]);
    expect(report.sections[0].kind).toBe("findings");
    expect(report.sections[2].level).toBe(3);
    expect(report.sections[0].id).toBe("rr-sec-0");
    expect(report.sections[1].id).toBe("rr-sec-1");
    expect(report.stats.sections).toBe(3);
    expect(report.stats.sources).toBe(2);
    expect(report.stats.minutes).toBeGreaterThanOrEqual(1);
    // The Sources heading is collected as a bibliography, not a section.
    expect(report.sections.some((s) => /sources/i.test(s.heading))).toBe(false);
  });

  it("parses the kpi and bars fenced blocks and keeps other fences as prose", () => {
    const report = parseResearchReport(SAMPLE);
    const blocks = report.sections[1].blocks;

    const kpi = blocks.find((b) => b.type === "kpi");
    expect(kpi && kpi.type === "kpi" ? kpi.items : []).toEqual([
      { value: "310 ms", label: "Median TTFT", change: "-38% YoY" },
      { value: "164 tok/s", label: "Mid-tier decode", change: "+54% YoY" },
    ]);

    const bars = blocks.find((b) => b.type === "bars");
    if (bars?.type !== "bars") throw new Error("bars block missing");
    expect(bars.chart.title).toBe("Sustained decode speed (16k cached prefix)");
    expect(bars.chart.bars.map((b) => b.label)).toEqual([
      "Harborline Fast (FP8)",
      "Claude Sonnet 4.5",
    ]);
    expect(bars.chart.bars[0].pct).toBe(100);
    expect(bars.chart.bars[1].pct).toBe(Math.round((164 / 215) * 100));

    // The GFM table stayed in the prose stream (markdown-it renders it).
    const proseText = blocks
      .filter((b) => b.type === "prose")
      .map((b) => (b.type === "prose" ? b.markdown : ""))
      .join("\n---\n");
    expect(proseText).toContain("| Model tier | TTFT p95 |");
    expect(proseText).toContain("Paragraph with citation [2, 4].");

    // An ordinary code fence is not swallowed by the kpi/bars parser.
    const plain = parseResearchReport("# T\n\n```js\nconst x = 1;\n```\n");
    const plainText = plain.sections[0].blocks[0];
    expect(plainText.type).toBe("prose");
    expect(plainText.type === "prose" ? plainText.markdown : "").toContain("```js");
  });

  it("turns a blockquote into a callout: bold first line is the title", () => {
    const report = parseResearchReport(SAMPLE);
    const callout = report.sections[1].blocks.find((b) => b.type === "callout");
    expect(callout).toEqual({
      type: "callout",
      title: "Keep the prefix stable",
      markdown: "Place timestamps last.",
    });

    const plain = parseResearchReport("# T\n\n## S\n\n> just a note\n");
    expect(plain.sections[0].blocks[0]).toEqual({
      type: "callout",
      title: "",
      markdown: "just a note",
    });
  });

  it("parses numbered sources with link, site · date and the indented annotation", () => {
    const report = parseResearchReport(SAMPLE);
    expect(report.sources).toEqual([
      {
        n: 1,
        title: "Harborline Production Agent Telemetry",
        url: "https://harborline.dev/research/q3",
        site: "harborline.dev",
        date: "Oct 2026",
        note: "Across 1.4M production agent traces.",
      },
      {
        n: 2,
        title: "Anthropic prompt caching docs",
        url: "https://docs.anthropic.com/caching",
        site: "docs.anthropic.com",
        date: "Aug 2026",
        note: "",
      },
    ]);
    expect(sourceAnchor(2)).toBe("rr-source-2");
  });

  it("falls back to prose for whatever the dialect does not cover", () => {
    const report = parseResearchReport("# Only a title\n\nJust prose.");
    expect(report.title).toBe("Only a title");
    expect(report.deck).toBe("");
    expect(report.sections).toHaveLength(1);
    expect(report.sections[0].heading).toBe("");
    expect(report.sections[0].blocks).toEqual([
      { type: "prose", markdown: "Just prose." },
    ]);

    // An empty document parses to an empty report instead of throwing.
    const empty = parseResearchReport("");
    expect(empty.title).toBe("");
    expect(empty.sections).toEqual([]);
    expect(empty.sources).toEqual([]);
    expect(empty.stats.minutes).toBe(1);
  });

  it("handles CRLF input and a source written without a markdown link", () => {
    const crlf = SAMPLE.replace(/\n/g, "\r\n");
    expect(parseResearchReport(crlf).title).toBe("Why multi-step agents feel slow");

    const report = parseResearchReport(
      "# T\n\n## Sources\n\n1. Some report title — example.org · 2026\n",
    );
    expect(report.sources).toEqual([
      { n: 1, title: "Some report title", url: "", site: "example.org", date: "2026", note: "" },
    ]);
  });
});

describe("citations", () => {
  it("finds [1], [1][2] and [1, 2] markers", () => {
    const text = "one [1][6], two [2, 4] and [9]";
    const groups = [...text.matchAll(CITATION_RE)].map((m) => m[1]);
    expect(groups).toEqual(["1", "6", "2, 4", "9"]);
    expect(citationNumbers("2, 4")).toEqual([2, 4]);
    expect(citationNumbers("7")).toEqual([7]);
  });
});

describe("estimateReadMinutes", () => {
  it("scales with the text and never returns zero", () => {
    expect(estimateReadMinutes("")).toBe(1);
    expect(estimateReadMinutes("字".repeat(400))).toBe(1);
    expect(estimateReadMinutes("字".repeat(1200))).toBe(3);
    expect(estimateReadMinutes("word ".repeat(440))).toBe(2);
  });
});
