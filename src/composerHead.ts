/**
 * The head of a composer line — the `#folder` / `+agent` words that may open a
 * message, and the only place either trigger may be typed.
 *
 * ```text
 * #project +design 请改…   ← each token right after the head before it
 * +design #project
 * ```
 *
 * `#` and `+` open their popup in two positions only: as the draft's very
 * FIRST character, or right after a line head built from the words the caller
 * allows — `#folder` may only follow `+agent` words (one folder per
 * conversation, so a second `#` is an ordinary character), while `+agent` may
 * follow either kind. Everywhere else the character is plain text: `2 + 2`,
 * `C++`, `请看 +design`, `see #123` and `@src/App.tsx#12` open no popup and
 * never reach the backend as a directive.
 *
 * A later line's head is not an anchor either: the tokens belong to the head of
 * the draft, so `+design\n#pro` stays text.
 */

/** What a trigger may follow: `#` only `+agent` words, `+` either kind. */
export type HeadKinds = "+" | "#+";

/** A line prefix that is exactly a head: one or more words, each with its gap. */
const HEADS: Record<HeadKinds, RegExp> = {
  "+": /^[ \t]*(?:\+[^\s+@/<>#]+[ \t]+)+$/,
  "#+": /^[ \t]*(?:[#+][^\s+@/<>#]+[ \t]+)+$/,
};

/** The same head at the very start of the draft, used to place a fresh token. */
const HEADS_AT_START: Record<HeadKinds, RegExp> = {
  "+": /^[ \t]*(?:\+[^\s+@/<>#]+[ \t]+)+/,
  "#+": /^[ \t]*(?:[#+][^\s+@/<>#]+[ \t]+)+/,
};

/**
 * Whether a trigger character at `index` stands where a token may begin.
 *
 * Two places only: the draft's first character, or the spot right after the
 * head of the line the trigger sits on.
 */
export function isTokenAnchor(text: string, index: number, kinds: HeadKinds): boolean {
  if (index === 0) return true;
  const lineStart = text.lastIndexOf("\n", index - 1) + 1;
  return HEADS[kinds].test(text.slice(lineStart, index));
}

/**
 * Where a composer trigger button has to write a fresh token.
 *
 * `null` when the caret itself can hold one — the button then types the
 * character exactly where the caret is, the way typing would. Otherwise the
 * caret is in prose, where the grammar ignores the character, so the button
 * moves to the nearest allowed spot: right after the draft's head when it has
 * one, else the draft's first character. A fragment ends with its space
 * whenever text already follows, so the existing words are not swallowed by
 * the query.
 */
export function tokenInsertion(
  text: string,
  caret: number,
  trigger: "#" | "+",
  kinds: HeadKinds,
): { index: number; fragment: string } | null {
  const follower = text.slice(caret, caret + 1);
  if (isTokenAnchor(text, caret, kinds) && (follower === "" || /^\s/.test(follower))) {
    return null;
  }
  const head = HEADS_AT_START[kinds].exec(text);
  const index = head ? head[0].length : 0;
  const next = text.slice(index, index + 1);
  return { index, fragment: next !== "" && !/^\s/.test(next) ? `${trigger} ` : trigger };
}
