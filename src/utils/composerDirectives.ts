/**
 * The composer's directive tokens inside a sent message — `#folder`,
 * `+agent`, `/skill`.
 *
 * They are instructions to the model, not prose: the transcript hides them in
 * the user bubble (the composer's status bar states the choices). One grammar,
 * shared with the composer: a token must open a line or follow whitespace and
 * must end at a boundary, so `#123` in prose, `2 + 2` and `/usr/bin` are never
 * touched.
 */

/** What a turn runs with: the `#` folder, the `+` roles and the `/` skills. */
export interface ComposerDirectives {
  /** `#folder` — the sub-workspace the conversation is pinned to. */
  subWorkspace?: string;
  /** `+token` — the agent tokens embedded into the conversation. */
  agentTokens?: string[];
  /** `/name` — the skills the message invoked. */
  skills?: string[];
}

/** One span of text that is a composer directive. */
export interface DirectiveSpan {
  start: number;
  end: number;
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/** Characters that end a token: whitespace and sentence punctuation. */
const BOUNDARY = /[\s.,;:!?)\]}"'，。；：！？、]/u;

/**
 * Spans of `text` that are composer directives, in order and non-overlapping.
 *
 * A token is matched whole: `+design` never eats into `+designer`, because the
 * character after it must be a boundary.
 */
export function composerDirectiveSpans(
  text: string,
  directives: ComposerDirectives,
): DirectiveSpan[] {
  const tokens: string[] = [];
  const folder = (directives.subWorkspace ?? "").trim();
  if (folder) tokens.push(`#${folder}`);
  for (const token of directives.agentTokens ?? []) {
    if (token) tokens.push(`+${token}`);
  }
  for (const skill of directives.skills ?? []) {
    if (skill) tokens.push(`/${skill}`);
  }
  if (tokens.length === 0 || text.length === 0) return [];

  // Longest first, so a longer token claims its characters before a prefix of
  // it can.
  const ordered = [...new Set(tokens)].sort((a, b) => b.length - a.length);
  const spans: DirectiveSpan[] = [];
  for (const token of ordered) {
    let from = 0;
    for (;;) {
      const at = text.indexOf(token, from);
      if (at < 0) break;
      from = at + token.length;
      // Must open a line or follow whitespace …
      if (at > 0 && !/\s/.test(text[at - 1])) continue;
      // … and end at a boundary, not in the middle of a longer word.
      const after = text[from] ?? "";
      if (after && !BOUNDARY.test(after)) continue;
      if (spans.some((span) => at < span.end && from > span.start)) continue;
      spans.push({ start: at, end: from });
    }
  }
  return spans.sort((a, b) => a.start - b.start);
}

/**
 * The text a user bubble shows when the message is nothing but composer
 * directives: the invoked `/skill` names, in order (`/code-review` →
 * `code-review`, `/a /b` → `a b`).
 *
 * Hiding the directives is the rule, but a message that was only `/skill` has
 * no prose left once they are hidden and the bubble would be blank. When the
 * message carries prose of its own — or its only directives are a `#folder` /
 * a `+agent` role, which never show — the answer is `null` and the bubble
 * hides the directives as before.
 */
export function directiveOnlySkillText(
  text: string,
  directives: ComposerDirectives,
): string | null {
  const spans = composerDirectiveSpans(text, directives);
  if (spans.length === 0) return null;
  let rest = "";
  let cursor = 0;
  for (const span of spans) {
    rest += text.slice(cursor, span.start);
    cursor = span.end;
  }
  rest += text.slice(cursor);
  if (rest.trim() !== "") return null;
  const skills = new Set(directives.skills ?? []);
  const names = spans
    .map((span) => text.slice(span.start, span.end))
    .filter((token) => token.startsWith("/") && skills.has(token.slice(1)))
    .map((token) => token.slice(1));
  return names.length > 0 ? names.join(" ") : null;
}

/**
 * A session title with the composer's directives taken out.
 *
 * The history list names a conversation by its first user message, and that
 * message opens with the tokens the composer inserted — `+role` words on the
 * first line, `#folder` at the head of the text, `/skill` wherever the caret
 * happened to be. None of them says what the conversation is about, so the
 * title drops all three: `+role` only at the start (the composer grammar puts
 * those words on a line of their own), `#folder` only when the session's own
 * pinned folder is known, `/skill` only for a name in `skillNames` — so `#123`,
 * `1/2` and `/usr/bin` stay prose.
 *
 * `skillNames` may name a skill that has since been renamed or deleted (the
 * status file keeps it): a stale `/old-skill` still opens an old message, so it
 * still has to go.
 */
export function stripTitleDirectives(
  text: string,
  subWorkspace?: string,
  skillNames?: readonly string[],
): string {
  let out = text;
  // `/skill` first: the role words are only stripped at the very start, and a
  // `/name` in front of them would push them off it.
  const skills = skillNames ?? [];
  if (skills.length > 0) {
    const spans = composerDirectiveSpans(out, { skills: [...skills] });
    for (let index = spans.length - 1; index >= 0; index -= 1) {
      const span = spans[index];
      out = `${out.slice(0, span.start)}${out.slice(span.end)}`;
    }
  }
  const folder = (subWorkspace ?? "").trim();
  if (folder) {
    const pattern = new RegExp(
      `(^|\\s)#${escapeRegExp(folder)}(?=$|[\\s.,;:!?)\\]}"'，。；：！？、])`,
      "gu",
    );
    out = out.replace(pattern, "$1");
  }
  // `\s+`, not `[ \t]+`: the role line may end in a newline the prose follows.
  out = out.replace(/^[ \t]*(?:\+[^\s+@/<>#]+\s+)+/u, "");
  return out.replace(/\s+/gu, " ").trim();
}
