/**
 * `#folder` mentions in the composer — the conversation's **sub-workspace**.
 *
 * Grammar (one mention, `#` must start a word):
 *
 * ```text
 * #<workspace-relative folder>      #project      #workspace/project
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
 * Why the detector demands a word boundary and a non-`#` follower:
 *
 * - `@src/App.tsx#12` is a line range — its `#` follows a non-space character;
 * - `# 标题` and `## 小节` are Markdown headings — the query would hold a space,
 *   or the character right after `#` is another `#`.
 */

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
  // The `#` must open a word: anything before it makes it part of a token —
  // `@src/App.tsx#12` is a line range, `C#` is a language.
  const previous = hash === 0 ? "" : before[hash - 1];
  if (previous && !/\s/.test(previous)) return null;
  // `##` is a Markdown heading, never a folder.
  if (before[hash + 1] === "#") return null;
  const query = before.slice(hash + 1);
  if (STOP.test(query)) return null;
  return { start: hash, query };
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
 * Whether the draft still contains `#<path>` as a whole word.
 *
 * The popup records the selection, but the user may delete the token before
 * sending; only a token that survived into the body pins a folder — the same
 * rule `+agent` uses. Trailing punctuation is left outside the token because
 * `#project，请…` is a mention followed by prose.
 */
export function hasSubWorkspaceToken(text: string, path: string): boolean {
  if (!path) return false;
  const escaped = path.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const pattern = new RegExp(
    `(^|\\s)#${escaped}(?=$|[\\s,.;:!?，。；：！？、)}\\]]|$)`,
    "u",
  );
  return pattern.test(text);
}

/** The first `#folder` token in `text`, or `""` when there is none. */
export function firstSubWorkspaceToken(text: string): string {
  const match = /(?:^|\s)#([^\s@#]+)/.exec(text);
  return match ? match[1].replace(/[.,;:!?，。；：！？)\]}]+$/u, "") : "";
}

/**
 * Drop every `#folder` token from a draft fragment.
 *
 * A conversation has exactly one sub-workspace, so accepting a new one removes
 * the old token wherever it sits. The `#` of an `@path#12` range is not a word
 * boundary and is left alone.
 */
export function stripSubWorkspaceTokens(text: string): string {
  if (!text.includes("#")) return text;
  return text
    // The space that separated the token goes with it, so removing a token
    // from the middle of a sentence does not leave a double gap.
    .replace(/(^|\s)#[^\s@#]*[ \t]?/g, "$1")
    .replace(/[ \t]{2,}/g, " ");
}
