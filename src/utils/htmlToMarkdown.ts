/**
 * The plan editor's DOM → Markdown serializer, and the block-level source
 * preservation that keeps the feedback diff honest.
 *
 * The editor (`components/RichMarkdownEditor.tsx`) is a contentEditable document
 * rendered from Markdown. Re-serializing the whole document naively would
 * rewrite untouched blocks too (`*` vs `_`, table padding, folded lines) and
 * the unified diff `plan_save_edit` sends back to the model would drown the
 * one line the user actually changed. So every top-level block remembers the
 * Markdown source it was rendered from: a block whose markup is unchanged is
 * written back byte for byte, and only a block the user touched (or inserted)
 * goes through the serializer below.
 *
 * Two layers:
 *  - `MdNode` — a DOM-free mirror of a block (element name + attributes +
 *    children, or text). `renderMdBlock` / `serializePlanBlocks` are pure and
 *    covered by `planRichText.test.ts`.
 *  - `domBlockToMarkdown` / `serializePlan` — the thin DOM adapter.
 */

import { normalizeBlockHtml } from "./planDiffMarks";

/** A text node of an edited block. */
export interface MdText {
  kind: "text";
  text: string;
}

/** An element of an edited block. */
export interface MdElement {
  kind: "element";
  tag: string;
  attrs: Record<string, string>;
  children: MdNode[];
}

export type MdNode = MdText | MdElement;

export function mdText(text: string): MdText {
  return { kind: "text", text };
}

export function mdElement(
  tag: string,
  children: MdNode[] = [],
  attrs: Record<string, string> = {},
): MdElement {
  return { kind: "element", attrs, tag, children };
}

/** Block-level tags: everything else is inline. */
const BLOCK_TAGS = new Set([
  "p",
  "div",
  "h1",
  "h2",
  "h3",
  "h4",
  "h5",
  "h6",
  "ul",
  "ol",
  "li",
  "blockquote",
  "pre",
  "table",
  "hr",
]);

function isElement(node: MdNode, tag?: string): node is MdElement {
  return node.kind === "element" && (tag === undefined || node.tag === tag);
}

/** The plain text of a node (a `<br>` reads as a newline). */
function plainText(node: MdNode): string {
  if (node.kind === "text") return node.text;
  if (node.tag === "br") return "\n";
  return node.children.map(plainText).join("");
}

function longestRun(text: string, ch: string): number {
  let longest = 0;
  let current = 0;
  for (const c of text) {
    if (c === ch) {
      current += 1;
      longest = Math.max(longest, current);
    } else {
      current = 0;
    }
  }
  return longest;
}

/**
 * Escape a text node so that it re-parses as the same characters.
 *
 * Runs only on blocks the user edited, so a little over-escaping (`\*` for a
 * literal star) is paid where the user typed it — never across the whole
 * document. `<`/`>` become entities (`&lt;` / `&gt;` render as the characters
 * with raw HTML off); `#`, `-`, `+`, `>` and `1.` are escaped only at the
 * start of a line, where they would open a block.
 */
export function escapeMarkdownText(text: string): string {
  const escaped = text
    .replace(/\u00a0/g, " ")
    .replace(/[\\`*_[\]]/g, (ch) => `\\${ch}`)
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
  return escaped
    .split("\n")
    .map((line) =>
      line
        .replace(/^(\s*)(#{1,6})(?=\s|$)/, "$1\\$2")
        .replace(/^(\s*)([-+])(?=\s|$)/, "$1\\$2")
        .replace(/^(\s*)(\d+)(\.)(?=\s|$)/, "$1$2\\$3"),
    )
    .join("\n");
}

/**
 * A link destination for the `[text](dest)` / `![alt](dest)` forms: bare,
 * unless it carries whitespace or parentheses — then CommonMark's
 * angle-bracketed destination (`<dest>`) keeps the Markdown parseable.
 */
function markdownDestination(url: string): string {
  if (!/[\s()<>]/.test(url)) return url;
  const inner = url.replace(/</g, "%3C").replace(/>/g, "%3E");
  return `<${inner}>`;
}

function wrapInlineCode(raw: string): string {
  const content = raw.replace(/\u00a0/g, " ").replace(/\n/g, " ");
  if (content === "") return "";
  const fence = "`".repeat(longestRun(content, "`") + 1);
  const pad = /^[\s`]|[\s`]$/.test(content) ? " " : "";
  return `${fence}${pad}${content}${pad}${fence}`;
}

function renderInline(nodes: MdNode[]): string {
  let out = "";
  for (const node of nodes) {
    if (node.kind === "text") {
      out += escapeMarkdownText(node.text);
      continue;
    }
    // Diff paint (the review overlay's red strike) is not document content:
    // skip it by attribute, never by tag — a user's own ~~strike~~ is a `del`
    // too and must survive the round trip.
    if (node.attrs["data-plan-diff"] === "del") continue;
    // The mermaid block's view and source toggle are editor chrome, not content.
    if ("data-plan-mermaid-view" in node.attrs) continue;
    if ((node.attrs.class ?? "").includes("plan-rt-mermaid-toggle")) continue;
    const inner = renderInline(node.children);
    switch (node.tag) {
      case "strong":
      case "b": {
        const text = inner.trim();
        if (text) out += `**${text}**`;
        break;
      }
      case "em":
      case "i": {
        const text = inner.trim();
        if (text) out += `*${text}*`;
        break;
      }
      case "s":
      case "del":
      case "strike": {
        const text = inner.trim();
        if (text) out += `~~${text}~~`;
        break;
      }
      case "code":
        out += wrapInlineCode(plainText(node));
        break;
      case "br":
        // Two trailing spaces make a hard line break that re-parses to <br>.
        out += "  \n";
        break;
      case "a": {
        const href = node.attrs["data-link-href"] ?? node.attrs.href ?? "";
        const text = inner.trim();
        out += href ? `[${text}](${markdownDestination(href)})` : text;
        break;
      }
      case "img": {
        const src = node.attrs["data-plan-image-src"] ?? node.attrs.src ?? "";
        const alt = node.attrs.alt ?? "";
        out += src
          ? `![${escapeMarkdownText(alt)}](${markdownDestination(src)})`
          : escapeMarkdownText(alt);
        break;
      }
      case "span": {
        // A refused or missing image stays visible as its alt text, with the
        // source on the element so the Markdown image is written back.
        const src = node.attrs["data-plan-image-src"];
        if (src === undefined) {
          out += inner;
          break;
        }
        const alt = node.attrs["data-plan-image-alt"] ?? "";
        out += `![${escapeMarkdownText(alt)}](${markdownDestination(src)})`;
        break;
      }
      default:
        out += inner;
    }
  }
  return out;
}

function renderList(node: MdElement, depth: number): string {
  const ordered = node.tag === "ol";
  const startRaw = Number(node.attrs.start ?? "1");
  const start = Number.isFinite(startRaw) && startRaw > 0 ? startRaw : 1;
  const indent = "  ".repeat(depth);
  const lines: string[] = [];
  let index = 0;
  for (const item of node.children) {
    if (!isElement(item, "li")) continue;
    index += 1;
    const marker = ordered ? `${start + index - 1}. ` : "- ";
    const own: MdNode[] = [];
    const nested: MdElement[] = [];
    for (const child of item.children) {
      if (isElement(child) && (child.tag === "ul" || child.tag === "ol")) nested.push(child);
      else own.push(child);
    }
    const text = renderFlow(own).trim();
    const ownLines = text ? text.split("\n") : [""];
    lines.push(`${indent}${marker}${ownLines[0]}`);
    for (const extra of ownLines.slice(1)) {
      lines.push(extra ? `${indent}${" ".repeat(marker.length)}${extra}` : "");
    }
    for (const list of nested) lines.push(renderList(list, depth + 1));
  }
  return lines.join("\n");
}

function languageOf(...elements: (MdElement | undefined)[]): string {
  for (const element of elements) {
    if (!element) continue;
    const match = /(?:^|\s)language-([A-Za-z0-9_+.-]+)/.exec(element.attrs.class ?? "");
    if (match) return match[1];
  }
  return "";
}

function renderFence(node: MdElement): string {
  let code: MdElement | undefined;
  for (const child of node.children) {
    if (isElement(child, "code")) {
      code = child;
      break;
    }
  }
  let body = plainText(code ?? node).replace(/\u00a0/g, " ");
  // The browser leaves a trailing newline in a <pre>; the fence supplies its own.
  if (body.endsWith("\n")) body = body.slice(0, -1);
  const language = languageOf(node, code);
  const fence = "`".repeat(Math.max(3, longestRun(body, "`") + 1));
  return `${fence}${language}\n${body}\n${fence}`;
}

function tableRows(node: MdElement): MdElement[] {
  const rows: MdElement[] = [];
  const visit = (parent: MdElement) => {
    for (const child of parent.children) {
      if (!isElement(child)) continue;
      if (child.tag === "tr") rows.push(child);
      else if (child.tag === "thead" || child.tag === "tbody" || child.tag === "tfoot") visit(child);
    }
  };
  visit(node);
  return rows;
}

function tableCellText(cell: MdElement): string {
  return renderInline(cell.children)
    .replace(/\n/g, " ")
    .replace(/\|/g, "\\|")
    .trim();
}

function renderTable(node: MdElement): string {
  const rows = tableRows(node);
  if (rows.length === 0) return "";
  const cells = rows.map((row) =>
    row.children
      .filter((child): child is MdElement => isElement(child, "th") || isElement(child, "td"))
      .map(tableCellText),
  );
  const width = Math.max(1, ...cells.map((row) => row.length));
  const pad = (row: string[]) => [...row, ...Array<string>(width - row.length).fill("")].slice(0, width);
  const line = (row: string[]) => `| ${pad(row).join(" | ")} |`;
  const separator = `| ${Array<string>(width).fill("---").join(" | ")} |`;
  return [line(cells[0]), separator, ...cells.slice(1).map(line)].join("\n");
}

function renderBlock(node: MdNode): string {
  if (node.kind === "text") return renderInline([node]).trim();
  const heading = /^h([1-6])$/.exec(node.tag);
  if (heading) {
    const text = renderInline(node.children).trim();
    return text ? `${"#".repeat(Number(heading[1]))} ${text}` : "";
  }
  switch (node.tag) {
    case "p":
    case "div":
      return renderFlow(node.children);
    case "ul":
    case "ol":
      return renderList(node, 0);
    case "li": {
      const text = renderInline(node.children).trim();
      return text ? `- ${text}` : "";
    }
    case "blockquote": {
      const inner = renderFlow(node.children).trim();
      if (!inner) return "";
      return inner
        .split("\n")
        .map((line) => (line ? `> ${line}` : ">"))
        .join("\n");
    }
    case "pre":
      return renderFence(node);
    case "table":
      return renderTable(node);
    case "hr":
      return "---";
    default:
      return renderInline(node.children).trim();
  }
}

/**
 * Render a node list as Markdown blocks: inline runs become paragraphs, block
 * elements render as themselves, and the parts are separated by blank lines.
 */
function renderFlow(nodes: MdNode[]): string {
  const parts: string[] = [];
  let inlineBuffer: MdNode[] = [];
  const flush = () => {
    if (inlineBuffer.length === 0) return;
    const text = renderInline(inlineBuffer).trim();
    inlineBuffer = [];
    if (text) parts.push(text);
  };
  for (const node of nodes) {
    if (node.kind === "element" && node.attrs["data-plan-diff"] === "del") continue;
    if (node.kind === "element" && BLOCK_TAGS.has(node.tag)) {
      flush();
      const block = renderBlock(node).trim();
      if (block) parts.push(block);
    } else if (node.kind === "text" && node.text.trim() === "" && inlineBuffer.length === 0) {
      // Whitespace between blocks (the browser's own formatting): dropped.
    } else {
      inlineBuffer.push(node);
    }
  }
  flush();
  return parts.join("\n\n");
}

/** Render one block node (as the DOM adapter reads it) to Markdown. */
export function renderMdBlock(node: MdNode): string {
  return renderFlow([node]).trim();
}

/** One top-level block of the editable document, as the save path sees it. */
export interface PlanBlockSnapshot {
  /** The block's `data-md-idx` (the source block it was rendered from), or `null`. */
  mdIndex: number | null;
  /** The block's live `outerHTML`. */
  html: string;
  /** The block's DOM-derived Markdown (used only when it is not an untouched original). */
  markdown: string;
}

/**
 * The save path: unchanged source blocks keep their original Markdown bytes,
 * everything the user touched (or inserted) is serialized from its DOM.
 *
 * `blocks[i]` / `initialHtml[i]` describe top-level block i as opened;
 * `children` is what the editable root holds now, in order. When every child
 * is still its original block (same index, same markup) the original document
 * is returned verbatim — a plan that was opened and closed, or opened and
 * undone, produces no diff at all.
 */
export function serializePlanBlocks(
  blocks: readonly string[],
  initialHtml: readonly string[],
  original: string,
  children: readonly PlanBlockSnapshot[],
): string {
  const untouched =
    children.length === initialHtml.length &&
    children.every((child, index) => child.mdIndex === index && child.html === initialHtml[index]);
  if (untouched) return original;
  const parts: string[] = [];
  for (const child of children) {
    const index = child.mdIndex;
    if (
      index !== null &&
      index >= 0 &&
      index < blocks.length &&
      initialHtml[index] === child.html
    ) {
      parts.push(blocks[index]);
    } else {
      const markdown = child.markdown.trim();
      if (markdown) parts.push(markdown);
    }
  }
  if (parts.length === 0) return "";
  return `${parts.join("\n\n")}\n`;
}

/** Read a DOM node into the `MdNode` mirror (`null` for comments and the like). */
export function domNodeToMdNode(node: Node): MdNode | null {
  // Numeric nodeType literals keep this module free of DOM globals at import.
  if (node.nodeType === 3) return mdText(node.nodeValue ?? "");
  if (node.nodeType !== 1) return null;
  const element = node as Element;
  const attrs: Record<string, string> = {};
  for (const attr of Array.from(element.attributes)) attrs[attr.name] = attr.value;
  const children: MdNode[] = [];
  for (const child of Array.from(element.childNodes)) {
    const converted = domNodeToMdNode(child);
    if (converted) children.push(converted);
  }
  return { kind: "element", attrs, tag: element.tagName.toLowerCase(), children };
}

/** Serialize one top-level block element of the editor to Markdown. */
export function domBlockToMarkdown(element: Element): string {
  const node = domNodeToMdNode(element);
  return node ? renderMdBlock(node) : "";
}

/** [`serializePlanBlocks`] over the live editable root. */
export function serializePlan(
  root: Element,
  blocks: readonly string[],
  initialHtml: readonly string[],
  original: string,
): string {
  const children: PlanBlockSnapshot[] = [];
  for (const node of Array.from(root.childNodes)) {
    if (node.nodeType === 3) {
      // Text typed straight into an empty document: the browser leaves a bare
      // text node in the editable root, not a block element. Treat it as a
      // paragraph so a prompt opened on "" and written from scratch is not
      // dropped on save (an untouched "\n" between rendered blocks is skipped).
      const text = node.nodeValue ?? "";
      if (!text.trim()) continue;
      const paragraph = root.ownerDocument.createElement("p");
      paragraph.textContent = text;
      children.push({
        html: paragraph.outerHTML,
        markdown: domBlockToMarkdown(paragraph),
        mdIndex: null,
      });
      continue;
    }
    if (node.nodeType !== 1) continue;
    const child = node as Element;
    // A deleted-block ghost is review paint, not content.
    if (child.getAttribute("data-plan-diff") === "del") continue;
    const attr = child.getAttribute("data-md-idx");
    const mdIndex = attr !== null && /^\d+$/.test(attr) ? Number(attr) : null;
    children.push({
      // Paint is stripped before the comparison: a block that merely carries a
      // highlight still matches its load-time snapshot and is written back
      // from its original Markdown bytes.
      html: normalizeBlockHtml(child),
      markdown: domBlockToMarkdown(child),
      mdIndex,
    });
  }
  return serializePlanBlocks(blocks, initialHtml, original, children);
}
