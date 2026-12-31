import { faPen } from "../icons";
import { useEffect, useRef, useState } from "react";

// Streamed-reply text animation and the writing indicator, split out of
// `components/ChatMessage.tsx`.

/**
 * Upper bound on the text one flush's entry fade covers. A mid-stream markdown
 * rewrite (an opening `**` turning into real bold) can touch a whole
 * paragraph; without the cap that paragraph would fade in again at once.
 */
export const STREAM_ANIMATED_CHARS = 400;

/**
 * How often the streamed markdown is parsed and committed — and how often the
 * body's entry fade runs. One flush wraps the new run in ONE span (see
 * `ReplyBody.tsx` and `ChatMessage.css`); there is no per-character schedule
 * any more, so a commit only decides how often new text is picked up.
 */
export const STREAM_FLUSH_MS = 110;

/**
 * Throttle a streaming reply to one markdown commit per `STREAM_FLUSH_MS`.
 * State is updated from an interval that always reads the latest prop, so the
 * timer never restarts as tokens arrive. When the turn ends the full text is
 * returned immediately instead of waiting for the next tick.
 */
export function useStreamedText(text: string, streaming: boolean): string {
  // `null` means "nothing is being animated": a settled row returns its text
  // as-is and never schedules a render of its own. A history row that mounts
  // with `streaming=false` used to setState once on mount for nothing, which
  // multiplied across every row of a long transcript on a session switch.
  const [shown, setShown] = useState<string | null>(null);
  const latest = useRef(text);
  latest.current = text;

  useEffect(() => {
    if (!streaming) return;
    const timer = window.setInterval(() => {
      setShown((previous) =>
        latest.current === previous ? previous : latest.current,
      );
    }, STREAM_FLUSH_MS);
    return () => window.clearInterval(timer);
  }, [streaming]);

  return streaming && shown !== null ? shown : text;
}

/** One loop of the writing indicator's nib + ink animations, in ms. */
export const WRITING_LOOP_MS = 1500;

/**
 * Builds the inline "assistant is writing" indicator: a pen nib scribbling
 * over an ink stroke. Markdown arrives as raw HTML, so the
 * indicator is created imperatively and appended to the last rendered block —
 * the only way to place it exactly at the end of the typewriter text.
 */
export function createWritingIndicator(): HTMLSpanElement {
  const svgNs = "http://www.w3.org/2000/svg";
  const indicator = document.createElement("span");
  indicator.className = "message-writing";
  indicator.setAttribute("aria-hidden", "true");

  const nib = document.createElement("span");
  nib.className = "message-writing-nib";
  const [iconWidth, iconHeight, , , iconPathData] = faPen.icon;
  const nibSvg = document.createElementNS(svgNs, "svg");
  nibSvg.setAttribute("viewBox", `0 0 ${iconWidth} ${iconHeight}`);
  nibSvg.setAttribute("aria-hidden", "true");
  nibSvg.setAttribute("focusable", "false");
  const nibPath = document.createElementNS(svgNs, "path");
  nibPath.setAttribute("fill", "currentColor");
  nibPath.setAttribute(
    "d",
    Array.isArray(iconPathData) ? iconPathData.join(" ") : iconPathData,
  );
  nibSvg.appendChild(nibPath);
  nib.appendChild(nibSvg);

  const ink = document.createElementNS(svgNs, "svg");
  ink.setAttribute("class", "message-writing-ink");
  ink.setAttribute("viewBox", "0 0 18 5");
  ink.setAttribute("aria-hidden", "true");
  const inkPath = document.createElementNS(svgNs, "path");
  inkPath.setAttribute(
    "d",
    "M1 3.4C2.5 1.2 4 4.2 5.6 2.6S8.4 1.4 10 3.2 13.2 4.4 15 2.2 16.6 1.8 17 2.4",
  );
  ink.appendChild(inkPath);

  indicator.append(nib, ink);
  return indicator;
}

/** Block elements the writing indicator may sit inside (deepest wins). */
export const WRITING_TAIL_BLOCKS = new Set([
  "P",
  "LI",
  "UL",
  "OL",
  "BLOCKQUOTE",
  "H1",
  "H2",
  "H3",
  "H4",
  "H5",
  "H6",
  "DIV",
  "DETAILS",
]);

/**
 * Deepest block at the end of the rendered markdown that can host an inline
 * indicator (last paragraph, list item or heading). Code, formulas and tables
 * keep their own layout, so the indicator follows them instead of entering.
 */
export function writingTailHost(content: HTMLElement): HTMLElement {
  let host = content;
  let child = host.lastElementChild as HTMLElement | null;
  while (child) {
    if (
      !WRITING_TAIL_BLOCKS.has(child.tagName) ||
      child.matches("pre, .code-block-wrapper, .katex-display, table")
    ) {
      break;
    }
    host = child;
    child = host.lastElementChild as HTMLElement | null;
  }
  return host;
}
