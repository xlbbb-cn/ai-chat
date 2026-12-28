/**
 * The assistant turn as a flow: its body text and its tool rounds, interleaved
 * in the order they happened.
 *
 * A turn is one assistant row, but the body it accumulates is every round's
 * prose run together (`onToken` appends across rounds), so the transcript used
 * to draw one boxed tool group and then one wall of text — the model's "I will
 * read the file", the next round's "now I will run the tests" and the final
 * answer all under the same tools. The flow puts each round back where it
 * happened:
 *
 *     text of round 1 → calls of round 1 → text of round 2 → calls of round 2 → …
 *
 * The boundary is the anchor the webview stamps on a call when it opens
 * (`ToolCallEntry.text_at`): the body-text length at that moment is exactly
 * where that round's prose stopped. Rounds whose calls share an anchor are one
 * segment (a parallel round opens several rows at once).
 *
 * Rows written before anchors existed — and a transcript page's digest stubs
 * before the real list is fetched — carry no `text_at`; they all keep the
 * legacy grouping: the calls first, then the whole body.
 *
 * No React, no DOM: the ordering rule is a pure function, tested on its own.
 */
import type { ToolCallEntry } from "../types";

/** One round's calls, sharing the body-text anchor they opened at. */
export interface ToolRound {
  /** Stable identity for the segment: the first call's id, or a fallback. */
  key: string;
  /** Body-text characters accumulated when the round opened; `0` for legacy rows. */
  textAt: number;
  /** The round's calls, in the order they were opened. */
  entries: ToolCallEntry[];
}

/** A run of reply prose between two tool rounds. */
export interface TurnTextItem {
  kind: "text";
  /** Stable across renders: the slot's ordinal among the flow's text items. */
  key: string;
  text: string;
}

/** One tool round as a segment of the flow. */
export interface TurnToolItem {
  kind: "tools";
  key: string;
  round: ToolRound;
}

export type TurnFlowItem = TurnTextItem | TurnToolItem;

/** A row can be placed by the flow only when its anchor is a real figure. */
function anchoredAt(entry: ToolCallEntry): number | null {
  const at = entry.text_at;
  if (typeof at !== "number" || !Number.isFinite(at) || at < 0) return null;
  return Math.floor(at);
}

function roundKey(entry: ToolCallEntry, ordinal: number): string {
  return entry.task_id || `round-${ordinal}`;
}

/**
 * Group the calls of one turn into rounds, in the order they were opened.
 *
 * Consecutive calls that share an anchor are one round. Calls without an
 * anchor gather into one leading legacy round (at offset 0) — the call list is
 * append-only, so an old row's calls are simply all of them, and a turn that
 * reloaded mid-flight keeps its pre-reload calls ahead of the prose.
 *
 * The result is memo-friendly: as long as the input array is the same, the
 * caller can keep this list (and its `entries` arrays) and pass them to a
 * memoised row, so a streamed token does not re-render the tool rows.
 */
export function groupToolRounds(
  toolCalls: ToolCallEntry[] | undefined,
): ToolRound[] {
  const rounds: ToolRound[] = [];
  if (!toolCalls || toolCalls.length === 0) return rounds;

  const legacy: ToolCallEntry[] = [];
  for (const entry of toolCalls) {
    if (anchoredAt(entry) === null) legacy.push(entry);
  }
  if (legacy.length > 0) {
    rounds.push({
      key: roundKey(legacy[0], 0),
      textAt: 0,
      entries: legacy,
    });
  }

  let last: ToolRound | null = null;
  for (const entry of toolCalls) {
    const at = anchoredAt(entry);
    if (at === null) continue;
    if (last && last.textAt === at) {
      last.entries.push(entry);
    } else {
      last = { key: roundKey(entry, rounds.length), textAt: at, entries: [entry] };
      rounds.push(last);
    }
  }
  return rounds;
}

/**
 * Cut the turn's body at the rounds' anchors, in chronological order.
 *
 * A round's text comes before its calls — the model says what it is about to
 * do, then the round's calls open — and the text after the last round is the
 * answer (or the next round's prose, as it streams). Offsets are clamped so a
 * pair of anchors that is not monotonic, or a body that shrank, can never
 * produce a negative slice or a dropped character.
 */
export function buildTurnFlow(
  content: string,
  rounds: readonly ToolRound[],
): TurnFlowItem[] {
  const items: TurnFlowItem[] = [];
  const source = content ?? "";
  let cursor = 0;
  let ordinal = 0;
  for (const round of rounds) {
    const at = Math.min(source.length, Math.max(cursor, round.textAt));
    if (at > cursor) {
      items.push({
        kind: "text",
        key: `text-${ordinal++}`,
        text: source.slice(cursor, at),
      });
    }
    items.push({ kind: "tools", key: round.key, round });
    cursor = at;
  }
  if (cursor < source.length) {
    items.push({
      kind: "text",
      key: `text-${ordinal++}`,
      text: source.slice(cursor),
    });
  }
  return items;
}
