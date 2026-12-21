/**
 * `#folder` mentions in the composer — the conversation's **sub-workspace**.
 *
 * Grammar (one mention, and it opens the draft or follows the line's `+agent`
 * head):
 *
 * ```text
 * #<workspace-relative folder>                 #project   #workspace/project
 * +<agent token> #<workspace-relative folder>  +design #project
 * ```
 *
 * A `#folder` pin is different from the other three composer popups: it is not
 * content and not a reference — it narrows *where this conversation works*.
 * The session's file tools are confined to that folder (`file_actions`, and the
 * `@` list only offers files inside it), while the workspace's own `.data`
 * stays the shared state directory it always was.
 *
 * The token stays in the message body so the transcript records the choice, and
 * the backend repeats the rule: the folder is frozen into
 * `session_meta.sub_workspace` by the session's FIRST send and can never be
 * changed afterwards. The popup is therefore only reachable while the
 * transcript is empty.
 *
 * Why the anchor is this narrow (see `isSubWorkspaceTokenAnchor`):
 *
 * - `@src/App.tsx#12` is a line range — its `#` follows a non-space character;
 * - `# 标题` and `## 小节` are Markdown headings — the query would hold a space,
 *   or the character right after `#` is another `#`;
 * - `see #123` is prose: a `#` in the middle of a sentence is not a choice, so
 *   it neither opens the popup nor pins a folder on send.
 */
import { isTokenAnchor, tokenInsertion } from "./composerHead";

/** One row of the `#` popup: a folder, or the synthetic "create it" row. */
export interface SubWorkspaceOption {
  /** Workspace-relative path with `/` separators, e.g. `workspace/project`. */
  path: string;
  /** Folder name (basename) — what the popup filters on. */
  name: string;
  /**
   * True for the "create this folder" row: the query names a folder that does
   * not exist yet, and accepting the row creates it before pinning it.
   */
  create?: boolean;
}

/** Characters that end a `#` token — the same set the other popups refuse. */
const STOP = /[\s@#]/;

/** Punctuation that trails a token (`#project，请…`) and is not part of it. */
const TRAILING_PUNCTUATION = /[.,;:!?、，。；：！？)\]}]+$/u;

/**
 * A token run. Sentence punctuation ends it, so `#project，请改` is the folder
 * `project` followed by prose rather than a folder named `project，请改`; a `.`
 * stays inside the run (`#v1.2`) and is only stripped when it trails.
 */
const TOKEN = /^#([^\s@#,;:!?、，。；：！？)\]}]+)/;

/**
 * Whether a `#` at `index` stands where a sub-workspace token may begin.
 *
 * Two places only: the draft's first character, or the spot right after the
 * `+agent` head of the line the `#` sits on (`+design #pro`). Everywhere else
 * a `#` is ordinary text — `see #123` stays an issue number.
 */
export function isSubWorkspaceTokenAnchor(text: string, index: number): boolean {
  // The `+agent` head is the only thing a `#` may follow, never another
  // `#folder` — a second `#` in the head stays an ordinary character.
  return isTokenAnchor(text, index, "+");
}

/** The `#<name>` token starting at `index`, without its trailing punctuation. */
function subWorkspaceTokenAt(text: string, index: number): string | null {
  const match = TOKEN.exec(text.slice(index));
  return match ? match[1].replace(TRAILING_PUNCTUATION, "") : null;
}

/** Every `#folder` token sitting at an anchor position, in draft order. */
function anchoredSubWorkspaceTokens(text: string): string[] {
  const tokens: string[] = [];
  let index = text.indexOf("#");
  while (index >= 0) {
    if (isSubWorkspaceTokenAnchor(text, index)) {
      const token = subWorkspaceTokenAt(text, index);
      if (token) tokens.push(token);
    }
    index = text.indexOf("#", index + 1);
  }
  return tokens;
}

/**
 * The `#folder` token the caret currently sits in, if any.
 *
 * `start` is the index of the `#` that opened the popup; accepting a row
 * replaces the whole `#query` fragment.
 */
export function activeSubWorkspaceQuery(
  text: string,
  caret: number,
): { start: number; query: string } | null {
  const before = text.slice(0, caret);
  const hash = before.lastIndexOf("#");
  if (hash < 0) return null;
  // A `#` only opens the popup where a sub-workspace token may sit: as the
  // draft's first character, or right after the line's `+agent` head. Anywhere
  // else it is prose — `@src/App.tsx#12` is a line range, `C#` is a language,
  // `please #workspace/ap` is a sentence.
  if (!isSubWorkspaceTokenAnchor(before, hash)) return null;
  // `##` is a Markdown heading, never a folder.
  if (before[hash + 1] === "#") return null;
  const query = before.slice(hash + 1);
  if (STOP.test(query)) return null;
  return { start: hash, query };
}

/**
 * Where the composer's `#` button has to write a fresh token.
 *
 * `null` when the caret itself can hold one — the button then types the `#`
 * exactly where the caret is, the way typing would. Otherwise the caret is in
 * prose, where the grammar ignores a `#`, so the button moves to the nearest
 * allowed spot: right after the draft's `+agent` head when it has one (so
 * `+design #` keeps that head intact), else the draft's first character. A
 * fragment ends with its space whenever text already follows, so the existing
 * words are not swallowed by the query.
 */
export function subWorkspaceTokenInsertion(
  text: string,
  caret: number,
): { index: number; fragment: string } | null {
  return tokenInsertion(text, caret, "#", "+");
}

/** The folder prefix a query narrows to (`workspace/` in `#workspace/ap`). */
export function subWorkspacePrefix(query: string): string {
  const slash = query.lastIndexOf("/");
  return slash < 0 ? "" : query.slice(0, slash + 1);
}

/**
 * The rows the popup offers for `query`, best first.
 *
 * Only the direct children of the typed prefix are listed, so `#` offers the
 * workspace's top-level folders and `#workspace/` offers that folder's
 * children — one level at a time instead of a flat tree.
 */
export function rankSubWorkspaceOptions(
  options: SubWorkspaceOption[],
  query: string,
  limit: number,
): SubWorkspaceOption[] {
  const prefix = subWorkspacePrefix(query);
  const needle = query.slice(prefix.length).toLowerCase();
  const scored: { item: SubWorkspaceOption; score: number }[] = [];
  for (const option of options) {
    if (prefix && !option.path.startsWith(prefix)) continue;
    const rest = option.path.slice(prefix.length);
    // A deeper folder belongs to the level the next `/` opens, not this one.
    if (rest.includes("/")) continue;
    const name = rest.toLowerCase();
    const score = needle === "" ? 3 : name.startsWith(needle) ? 0 : name.includes(needle) ? 1 : null;
    if (score === null) continue;
    scored.push({ item: option, score });
  }
  scored.sort((a, b) => a.score - b.score || a.item.path.localeCompare(b.item.path));
  return scored.slice(0, limit).map((entry) => entry.item);
}

/**
 * Whether the popup should offer a "create this folder" row for `query`.
 *
 * Only a name that could really become a folder qualifies: no empty segment,
 * no `..`, no character Windows refuses in a name, and no hidden `.name`
 * folder (the workspace's own hidden directories are not sub-workspaces). An
 * existing folder of that name is filtered by the caller — creating it again
 * would be a no-op row that only confuses.
 */
export function isSubWorkspaceQueryValid(query: string): boolean {
  const trimmed = query.replace(/\/+$/, "");
  if (!trimmed) return false;
  return trimmed.split("/").every(
    (segment) =>
      segment.length > 0 &&
      segment !== "." &&
      segment !== ".." &&
      !segment.startsWith(".") &&
      !/[<>:"|?*]/.test(segment),
  );
}

/**
 * Whether the draft still carries `#<path>` at an anchor position.
 *
 * The popup records the selection, but the user may delete the token before
 * sending; only a token that survived into the body pins a folder — the same
 * rule `+agent` uses. The anchor is the detector's own, so a `#` typed in prose
 * (`see #123`) never reaches the backend either.
 */
export function hasSubWorkspaceToken(text: string, path: string): boolean {
  if (!path) return false;
  return anchoredSubWorkspaceTokens(text).includes(path);
}

/** The first anchored `#folder` token in `text`, or `""` when there is none. */
export function firstSubWorkspaceToken(text: string): string {
  return anchoredSubWorkspaceTokens(text)[0] ?? "";
}

/**
 * Drop every `#folder` token from a draft fragment.
 *
 * A conversation has exactly one sub-workspace, so accepting a new one removes
 * the old token wherever it sits. The `#` of an `@path#12` range follows a
 * non-space character and is left alone.
 */
export function stripSubWorkspaceTokens(text: string): string {
  if (!text.includes("#")) return text;
  return text
    // The space that separated the token goes with it, so removing a token
    // from the middle of a sentence does not leave a double gap.
    .replace(/(^|\s)#[^\s@#]*[ \t]?/g, "$1")
    .replace(/[ \t]{2,}/g, " ");
}
