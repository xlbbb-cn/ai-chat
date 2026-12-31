/**
 * Research report model: the Markdown dialect the `research` tool writes
 * (`src-tauri/src/research.rs` → `SKILL_BODY`) parsed into the document the
 * report overlay renders — outline, key findings, KPI cards, bar charts,
 * callouts and the numbered source list.
 *
 * Everything is optional: a document with just a `# Title` parses into one
 * empty report, and anything the parser does not recognise stays prose
 * Markdown (the overlay renders prose blocks through the shared markdown-it
 * instance, so a plain report still reads). The parser is pure — no DOM, no
 * i18n — so the dialect is unit-tested away from the component.
 */

/** One numbered bibliography entry from `## Sources`. */
export interface ResearchSource {
  /** The `[n]` citation number (the list item's number). */
  n: number;
  title: string;
  url: string;
  /** The page before the first `·` — e.g. `harborline.dev` (may be ""). */
  site: string;
  /** Everything after the first `·` — e.g. `Oct 2026` (may be ""). */
  date: string;
  /** The annotation lines under the entry (Markdown, may be ""). */
  note: string;
}

export interface ResearchKpi {
  value: string;
  label: string;
  /** Optional delta, e.g. `-38% YoY` or `+54% YoY` (may be ""). */
  change: string;
}

export interface ResearchBar {
  label: string;
  value: string;
  /** 0–100, relative to the largest bar of the chart (2 = the smallest drawn). */
  pct: number;
}

export interface ResearchChart {
  title: string;
  bars: ResearchBar[];
}

export type ResearchBlock =
  | { type: "prose"; markdown: string }
  | { type: "kpi"; items: ResearchKpi[] }
  | { type: "bars"; chart: ResearchChart }
  | { type: "callout"; title: string; markdown: string };

export interface ResearchSection {
  /** DOM anchor id (`rr-sec-<n>`) — the outline scrolls to it. */
  id: string;
  /** `""` for the preamble blocks (content before the first `##`). */
  heading: string;
  level: 2 | 3;
  kind: "body" | "findings";
  blocks: ResearchBlock[];
}

export interface ResearchReport {
  title: string;
  /** The `> deck` sentence under the title ("" when absent). */
  deck: string;
  sections: ResearchSection[];
  sources: ResearchSource[];
  stats: {
    /** Number of bibliography entries. */
    sources: number;
    /** Estimated reading time in minutes (>= 1). */
    minutes: number;
    /** Number of titled sections (what the outline lists). */
    sections: number;
  };
}

/** Anchor prefix of a section (`rr-sec-0`, …). */
export const SECTION_ANCHOR_PREFIX = "rr-sec-";
/** Anchor of the bibliography entry `n` (the citation jump target). */
export function sourceAnchor(n: number): string {
  return `rr-source-${n}`;
}
/** Anchor of the `Sources` outline entry. */
export const SOURCES_ANCHOR = "rr-sources";

const HEADING_RE = /^\s{0,3}(#{1,6})[ \t]+(.+?)[ \t]*#*[ \t]*$/;
const FENCE_RE = /^\s{0,3}(`{3,}|~{3,})[ \t]*(.*)$/;
const QUOTE_RE = /^\s{0,3}>/;
const LIST_ITEM_RE = /^\s*(\d{1,3})[.)]\s+(.*)$/;
const FINDINGS_RE = /^\s*(key findings|核心发现|关键发现)\s*[:：]?\s*$/i;
const SOURCES_RE = /^\s*(sources|参考来源|来源|参考文献)\s*[:：]?\s*$/i;

/**
 * Citation markers in prose: `[1]`, `[1][2]` (two matches) and `[1, 2]`
 * (one match). The overlay turns every match into a chip that opens the
 * source's preview card.
 */
export const CITATION_RE = /\[(\d{1,3}(?:\s*[,，]\s*\d{1,3})*)\]/g;

/** The citation numbers inside one `CITATION_RE` match group (`"1, 2"` → [1, 2]). */
export function citationNumbers(inner: string): number[] {
  return inner
    .split(/[,，]/)
    .map((part) => Number(part.trim()))
    .filter((n) => Number.isInteger(n) && n > 0);
}

/** Estimated reading time of a report: CJK ~400 chars/min, Latin ~220 wpm. */
export function estimateReadMinutes(markdown: string): number {
  const text = markdown
    .replace(/```[\s\S]*?(?:```|$)/g, " ")
    .replace(/https?:\/\/\S+/g, " ");
  const cjk = (text.match(/[\u3400-\u9fff\uf900-\ufaff]/g) ?? []).length;
  const latin = text.replace(/[\u3400-\u9fff\uf900-\ufaff]/g, " ");
  const words = (latin.match(/[A-Za-z0-9]+(?:['’.-][A-Za-z0-9]+)*/g) ?? []).length;
  return Math.max(1, Math.round(cjk / 400 + words / 220));
}

/**
 * Parse the report dialect. Never throws: malformed or missing parts simply
 * produce fewer blocks (`title` and `deck` may be "").
 */
export function parseResearchReport(markdown: string): ResearchReport {
  const text = (markdown ?? "").replace(/\r\n?/g, "\n");
  const lines = text.split("\n");

  let title = "";
  let deck = "";
  let deckTaken = false;
  const preamble: ResearchBlock[] = [];
  interface Draft {
    heading: string;
    level: 2 | 3;
    kind: "body" | "findings";
    blocks: ResearchBlock[];
  }
  const drafts: Draft[] = [];
  let draft: Draft | null = null;
  let prose: string[] = [];
  const sources: ResearchSource[] = [];
  let inSources = false;
  let sourceNumber = 0;
  let sourceLines: string[] = [];

  const pushBlock = (block: ResearchBlock) => {
    if (draft) draft.blocks.push(block);
    else preamble.push(block);
  };

  const flushProse = () => {
    const markdownBlock = prose.join("\n").trim();
    prose = [];
    if (markdownBlock) pushBlock({ type: "prose", markdown: markdownBlock });
  };

  const finalizeSource = () => {
    if (sourceLines.length === 0) return;
    const parsed = parseSourceItem(sourceLines);
    sourceLines = [];
    if (parsed) sources.push({ n: sourceNumber, ...parsed });
  };

  let i = 0;
  while (i < lines.length) {
    const line = lines[i];

    // ── Sources section: only the numbered list matters; other lines are
    // annotation continuations of the item being collected.
    if (inSources) {
      const item = LIST_ITEM_RE.exec(line);
      if (item) {
        finalizeSource();
        sourceNumber = Number(item[1]);
        sourceLines = [item[2]];
      } else if (sourceLines.length > 0) {
        sourceLines.push(line);
      }
      i += 1;
      continue;
    }

    // ── Fenced blocks: `kpi`, `bars …` are parsed; anything else stays prose.
    const fence = FENCE_RE.exec(line);
    if (fence) {
      const marker = fence[1];
      const info = fence[2].trim();
      let j = i + 1;
      while (j < lines.length) {
        if (isFenceClose(lines[j], marker)) break;
        j += 1;
      }
      const inner = lines.slice(i + 1, j);
      if (/^kpi\b/i.test(info)) {
        const items = parseKpi(inner);
        if (items.length > 0) {
          flushProse();
          pushBlock({ type: "kpi", items });
        }
      } else if (/^bars\b/i.test(info)) {
        const chart = parseBars(info.replace(/^bars\b/i, "").trim(), inner);
        if (chart.bars.length > 0) {
          flushProse();
          pushBlock({ type: "bars", chart });
        }
      } else {
        for (let k = i; k <= j && k < lines.length; k += 1) prose.push(lines[k]);
      }
      i = j + 1;
      continue;
    }

    // ── Blockquote: the deck right under the title, otherwise a callout.
    if (QUOTE_RE.test(line)) {
      let j = i;
      const quoted: string[] = [];
      while (j < lines.length && QUOTE_RE.test(lines[j])) {
        quoted.push(lines[j]);
        j += 1;
      }
      const plain = quoted.map(stripQuote).join("\n").trim();
      if (
        !deckTaken &&
        title !== "" &&
        draft === null &&
        preamble.length === 0 &&
        prose.join("").trim() === ""
      ) {
        deck = plain
          .replace(/\*\*([^*]+)\*\*/g, "$1")
          .replace(/[*_`]/g, "")
          .replace(/\s+/g, " ")
          .trim();
        deckTaken = true;
      } else {
        flushProse();
        pushBlock(parseCallout(quoted));
      }
      i = j;
      continue;
    }

    // ── Heading: the first `#` is the title; `##` / `###` start sections;
    // the Sources heading switches the collector to the bibliography.
    const heading = HEADING_RE.exec(line);
    if (heading) {
      const level = heading[1].length;
      const headingText = heading[2].trim();
      if (level === 1 && title === "" && draft === null && prose.join("").trim() === "") {
        title = headingText;
        i += 1;
        continue;
      }
      if (SOURCES_RE.test(headingText)) {
        flushProse();
        draft = null;
        inSources = true;
        sourceLines = [];
        i += 1;
        continue;
      }
      flushProse();
      draft = {
        heading: headingText,
        level: level >= 3 ? 3 : 2,
        kind: FINDINGS_RE.test(headingText) ? "findings" : "body",
        blocks: [],
      };
      drafts.push(draft);
      i += 1;
      continue;
    }

    prose.push(line);
    i += 1;
  }

  flushProse();
  finalizeSource();

  const sections: ResearchSection[] = [];
  if (preamble.length > 0) {
    sections.push({
      id: `${SECTION_ANCHOR_PREFIX}0`,
      heading: "",
      level: 2,
      kind: "body",
      blocks: preamble,
    });
  }
  for (const d of drafts) {
    sections.push({
      id: `${SECTION_ANCHOR_PREFIX}${sections.length}`,
      heading: d.heading,
      level: d.level,
      kind: d.kind,
      blocks: d.blocks,
    });
  }

  return {
    title,
    deck,
    sections,
    sources,
    stats: {
      sources: sources.length,
      minutes: estimateReadMinutes(text),
      sections: sections.filter((s) => s.heading !== "").length,
    },
  };
}

function stripQuote(line: string): string {
  return line.replace(/^\s{0,3}>\s?/, "");
}

/** Whether `line` closes a fence opened with `marker` (`` ``` `` / `~~~`). */
function isFenceClose(line: string, marker: string): boolean {
  const trimmed = line.trim();
  if (trimmed.length < marker.length) return false;
  const ch = marker[0];
  for (const c of trimmed) if (c !== ch) return false;
  return true;
}

function parseKpi(lines: string[]): ResearchKpi[] {
  const items: ResearchKpi[] = [];
  for (const raw of lines) {
    const line = raw.trim();
    if (!line) continue;
    const parts = line.split("|").map((part) => part.trim());
    if (parts.length < 2 || !parts[0] || !parts[1]) continue;
    items.push({
      value: parts[0],
      label: parts[1],
      change: parts.slice(2).join(" · ").trim(),
    });
  }
  return items;
}

function parseBars(title: string, lines: string[]): ResearchChart {
  const entries: Array<{ label: string; value: string; numeric: number }> = [];
  for (const raw of lines) {
    const line = raw.trim();
    if (!line) continue;
    const parts = line.split("|").map((part) => part.trim());
    if (parts.length < 2 || !parts[0] || !parts[1]) continue;
    entries.push({
      label: parts[0],
      value: parts.slice(1).join(" · ").trim(),
      numeric: numericPrefix(parts[1]),
    });
  }
  const max = entries.reduce((m, entry) => Math.max(m, Math.abs(entry.numeric)), 0);
  const bars: ResearchBar[] = entries.map((entry) => ({
    label: entry.label,
    value: entry.value,
    pct:
      max > 0
        ? Math.max(2, Math.min(100, Math.round((Math.abs(entry.numeric) / max) * 100)))
        : 0,
  }));
  return { title, bars };
}

function numericPrefix(value: string): number {
  const match = /[-+]?\d[\d,]*(?:\.\d+)?/.exec(value.replace(/\u00a0/g, " "));
  if (!match) return 0;
  const n = Number(match[0].replace(/,/g, ""));
  return Number.isFinite(n) ? n : 0;
}

function parseCallout(quoted: string[]): ResearchBlock {
  const inner = quoted.map(stripQuote).join("\n").trim();
  const cut = inner.indexOf("\n");
  const first = (cut === -1 ? inner : inner.slice(0, cut)).trim();
  const rest = cut === -1 ? "" : inner.slice(cut + 1).trim();
  const bold = /^\*\*([^*]+)\*\*\s*(.*)$/.exec(first);
  if (bold) {
    return {
      type: "callout",
      title: bold[1].trim(),
      markdown: [bold[2].trim(), rest].filter(Boolean).join("\n").trim(),
    };
  }
  return { type: "callout", title: "", markdown: inner };
}

/**
 * One `## Sources` list item: `[Title](url) — site · date` on the first line,
 * annotation lines under it. Without the link the title is the text before the
 * dash; without `·` the whole remainder is the site.
 */
function parseSourceItem(sourceItemLines: string[]): Omit<ResearchSource, "n"> | null {
  const [firstRaw, ...restRaw] = sourceItemLines;
  const first = (firstRaw ?? "").trim();
  if (!first) return null;

  let title = first;
  let url = "";
  let remainder = "";
  const link = /^\[([^\]]+)\]\(([^)\s]+)(?:\s+["'][^"']*["'])?\)\s*(.*)$/.exec(first);
  if (link) {
    title = link[1].trim();
    url = link[2].trim();
    remainder = link[3].trim();
  } else {
    const dash = /^(.*?)\s+[—–-]\s+(.*)$/.exec(first);
    if (dash) {
      title = dash[1].trim();
      remainder = dash[2].trim();
    }
  }
  remainder = remainder.replace(/^[—–\-:]+\s*/, "").trim();

  let site = "";
  let date = "";
  if (remainder) {
    const pieces = remainder.split(/\s*[·•]\s*/);
    if (pieces.length >= 2) {
      site = pieces[0].trim();
      date = pieces.slice(1).join(" · ").trim();
    } else {
      site = remainder;
    }
  }
  const note = restRaw
    .map((line) => line.trim())
    .filter(Boolean)
    .join("\n");
  return { title, url, site, date, note };
}
