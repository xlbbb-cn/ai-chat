/**
 * `+agent` mentions in the composer.
 *
 * A mention embeds a sub-agent's **system prompt** into a new conversation.
 * Unlike `/skill`, the token is not a reference the model resolves itself: the
 * backend snapshots the agent definition on the session's first send and
 * appends the prompt to the main system prompt for the whole session.
 *
 * Grammar (a `+` opens only at the draft's first character or right after the
 * head of `#folder` / `+agent` words on its line — see `composerHead.ts`):
 *
 * ```text
 * +<agent token>
 * +<agent token> +<another token>
 * #<folder> +<agent token>
 * ```
 *
 * The anchor is what keeps ordinary arithmetic (`2 + 2`), `C++` and a `+` in
 * prose from opening the popup. The token stays in the message body so the
 * transcript records which role shaped the answer.
 */
import { isTokenAnchor, tokenInsertion } from "./composerHead";
import type { AgentMention } from "./types";

/** One row of the `+agent` popup. */
export type AgentMentionOption = AgentMention;

/** Characters that end a `+` query — the same set the other popups refuse. */
const STOP = /[\s+@/<>#]/;

/** Characters that may follow a token: whitespace and sentence punctuation. */
const BOUNDARY = /[\s,.;:!?，。；：！？、)}\]]/u;

/**
 * Whether a `+` at `index` stands where an agent token may begin: the draft's
 * first character, or the spot right after the line's `#folder` / `+agent`
 * head (`+a +b`, `#project +b`). Anywhere else a `+` is ordinary text.
 */
export function isAgentTokenAnchor(text: string, index: number): boolean {
  return isTokenAnchor(text, index, "#+");
}

/**
 * The `+agent` token the caret currently sits in, if any.
 *
 * `start` is the index of the `+` that opened the popup — accepting an item
 * replaces the whole `+query` fragment. The head may hold a `#folder` word and
 * earlier `+token` words, so `+a +b` and `#project +design` can be typed
 * without closing and reopening the popup; a `+` anywhere else opens nothing.
 */
export function activeAgentQuery(
  text: string,
  caret: number,
): { start: number; query: string } | null {
  const before = text.slice(0, caret);
  const plus = before.lastIndexOf("+");
  if (plus < 0) return null;
  if (!isAgentTokenAnchor(before, plus)) return null;
  const query = before.slice(plus + 1);
  if (STOP.test(query)) return null;
  return { start: plus, query };
}

/** Popup ordering: name/token prefix first, then contains, then description. */
export function scoreAgentMention(option: AgentMentionOption, query: string): number | null {
  const needle = query.toLowerCase();
  const name = option.name.toLowerCase();
  const token = option.token.toLowerCase();
  const description = option.description.toLowerCase();
  if (needle === "") return 3;
  if (name.startsWith(needle) || token.startsWith(needle)) return 0;
  if (name.includes(needle) || token.includes(needle)) return 1;
  if (description.includes(needle)) return 2;
  return null;
}

/**
 * Whether the draft still carries `+<token>` at an anchor position.
 *
 * The popup records the selection, but the user may delete the token before
 * sending; only a token that survived into the body at its anchor may embed a
 * role. Matching the whole word keeps `+design` from claiming `+designer`, and
 * the punctuation set covers both ASCII and CJK sentence endings, because
 * `+嵌入式固件工程师，请…` is a mention followed by prose.
 */
export function hasAgentToken(text: string, token: string): boolean {
  if (!token) return false;
  const needle = `+${token}`;
  let from = 0;
  for (;;) {
    const at = text.indexOf(needle, from);
    if (at < 0) return false;
    from = at + 1;
    if (!isAgentTokenAnchor(text, at)) continue;
    const after = text.slice(at + needle.length, at + needle.length + 1);
    if (after === "" || BOUNDARY.test(after)) return true;
  }
}

/**
 * Where the composer's `+` button has to write a fresh token.
 *
 * `null` when the caret itself can hold one; otherwise the button moves the
 * `+` to the draft's head (see `composerHead.ts`), because a `+` typed in prose
 * would open nothing.
 */
export function agentTokenInsertion(
  text: string,
  caret: number,
): { index: number; fragment: string } | null {
  return tokenInsertion(text, caret, "+", "#+");
}

/**
 * Put `+<token>` into `text` at the nearest anchor the `+` grammar accepts and
 * return the new draft plus the caret right behind the token.
 *
 * The `/` capability picker accepts an agent row wherever a `/` was typed, but
 * a `+token` only counts at the draft's head (`isTokenAnchor`), so the token
 * moves there: in place when the caret already sits at an anchor, else right
 * after the existing `#folder` / `+agent` head (or at the draft's first
 * character).
 */
export function placeAgentToken(
  text: string,
  caret: number,
  token: string,
): { text: string; caret: number } {
  const word = `+${token}`;
  const spot = tokenInsertion(text, caret, "+", "#+");
  const index = spot ? spot.index : caret;
  const suffix = spot && spot.fragment.endsWith(" ") ? " " : "";
  return {
    text: `${text.slice(0, index)}${word}${suffix}${text.slice(index)}`,
    caret: index + word.length + suffix.length,
  };
}
