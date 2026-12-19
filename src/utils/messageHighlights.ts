import { t as text } from "../i18n";
import { readWorkspaceImage, statWorkspacePaths } from "../api";

// DOM post-processing of a rendered reply, split out of `components/ChatMessage.tsx`:
// `@` mentions, file paths, local images, skill and agent mentions. Every function
// takes the rendered root and edits it in place.

/**
 * Wrap `@file#lines` mentions in the body with an accent span.
 *
 * A mention is how the user references an attached file, so it reads as a
 * reference rather than as prose — the accent is the same colour a link
 * already wears. Code, formulas and links are skipped: there an `@` is
 * literal text that must not be recoloured.
 */
export function highlightFileMentions(root: HTMLElement) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  while (walker.nextNode()) nodes.push(walker.currentNode as Text);

  // Mirrors `parseFileMentions` in `fileMention.ts`: `@path` (or `@@name` for a
  // file in the workspace tmp folder), then an optional `#12` / `#12-24` /
  // `#12-` range.
  const token = /@@?[^\s@#<>]+(?:#\d+(?:-\d*)?)?/g;

  for (const node of nodes) {
    const text = node.data;
    if (!text.includes("@")) continue;
    if (node.parentElement?.closest("pre, code, a, .katex, button")) continue;

    const fragment = document.createDocumentFragment();
    let cursor = 0;
    let found = false;
    token.lastIndex = 0;
    let match: RegExpExecArray | null;
    while ((match = token.exec(text)) !== null) {
      // Only a token that opens the line or follows whitespace is a mention.
      if (match.index > 0 && !/\s/.test(text[match.index - 1])) continue;
      found = true;
      if (match.index > cursor) {
        fragment.appendChild(
          document.createTextNode(text.slice(cursor, match.index)),
        );
      }
      const span = document.createElement("span");
      span.className = "file-mention-token";
      span.textContent = match[0];
      fragment.appendChild(span);
      cursor = match.index + match[0].length;
    }
    if (!found) continue;
    if (cursor < text.length) {
      fragment.appendChild(document.createTextNode(text.slice(cursor)));
    }
    node.replaceWith(fragment);
  }
}

/**
 * Wrap *legacy* `&path` references in the body with the same accent span
 * `@file` mentions wear.
 *
 * The `&` token was merged into `@` — a file the model cannot read now travels
 * as a path under the same token — so the composer no longer produces one.
 * Messages written before the merge still carry them, and this keeps those
 * readable instead of rewriting history. The rule stays narrow: the `&` must
 * open the line or follow whitespace, and the token ends at a stop character,
 * so `R&D`, `A & B` and a shell's `&&` stay prose. Trailing punctuation belongs
 * to the sentence, not to the path.
 */
export function highlightPathRefs(root: HTMLElement) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  while (walker.nextNode()) nodes.push(walker.currentNode as Text);

  const token = /&[^\s&@#<>]+/g;

  for (const node of nodes) {
    const text = node.data;
    if (!text.includes("&")) continue;
    // Already wrapped tokens are skipped, which keeps a re-run idempotent.
    if (
      node.parentElement?.closest(
        "pre, code, a, .katex, button, .file-mention-token",
      )
    )
      continue;

    const fragment = document.createDocumentFragment();
    let cursor = 0;
    let found = false;
    token.lastIndex = 0;
    let match: RegExpExecArray | null;
    while ((match = token.exec(text)) !== null) {
      // Only a token that opens the line or follows whitespace is a reference.
      if (match.index > 0 && !/\s/.test(text[match.index - 1])) continue;
      const raw = match[0].replace(/[.,;:!?，。；：！？)\]}"']+$/, "");
      if (raw.length < 2) continue;
      found = true;
      if (match.index > cursor) {
        fragment.appendChild(
          document.createTextNode(text.slice(cursor, match.index)),
        );
      }
      const span = document.createElement("span");
      span.className = "file-mention-token";
      span.textContent = raw;
      fragment.appendChild(span);
      cursor = match.index + raw.length;
    }
    if (!found) continue;
    if (cursor < text.length) {
      fragment.appendChild(document.createTextNode(text.slice(cursor)));
    }
    node.replaceWith(fragment);
  }
}
/**
 * Wrap file paths written into a reply body with an accent span that opens
 * the file manager at that file on click.
 *
 * A reply cites workspace files all day (`open src/App.tsx`), and until now
 * that citation was prose the reader had to copy out by hand. The accent a
 * `@mention` wears marks it as a reference, and the click is the gesture a
 * path already has in the tool-call rows — reveal, never an open, so a
 * citation cannot launch anything.
 *
 * The rule stays narrow so prose keeps its shape: the token needs a folder
 * separator and a file extension (`and/or`, `TCP/IP`, `3/4` and `chapter 4.2`
 * all stay text), a URL is refused (`https://…` is a link, not a path), and
 * trailing punctuation is left to the sentence. Inline code renders — that is
 * how a plan writes a path — while fenced blocks stay literal.
 *
 * Narrow as the rule is, a token is not yet a promise: `3.10/3.11` is a
 * version list, a stale citation outlives its file, and a path outside the
 * workspace resolves nowhere. So every candidate batch-checks against the
 * sandbox (`statWorkspacePaths`, cached per session) and only a file that is
 * actually there wears the accent; the rest stays prose.
 */

/**
 * Which paths the sandbox can locate, cached for the session: a streamed
 * rebuild re-runs this pass on every token, and a citation answered once
 * must never be asked about again.
 */
export const pathExistsCache = new Map<string, boolean>();

/** Paths with a batch check in flight — a rebuild mid-flight re-uses them. */
export const inFlightPaths = new Set<string>();

export function highlightFilePaths(
  root: HTMLElement,
  scopes: readonly HTMLElement[] = [root],
) {
  // Only `scopes` are read — the blocks a streamed flush just wrote — while
  // everything below still works on the whole body: the answer to a path
  // check demotes chips wherever they are by then, including a chip that a
  // later flush re-created in a block this call never saw.
  const nodes: Text[] = [];
  for (const scope of scopes) {
    const walker = document.createTreeWalker(scope, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) nodes.push(walker.currentNode as Text);
  }

  // A candidate is a run of non-space characters; `filePathToken` decides
  // whether it reads as a path.
  const candidate = /[^\s`"'<>|]+/g;
  // Paths this pass meets for the first time: one batch invoke covers them
  // all, answered by the demotion below.
  const unknownPaths = new Set<string>();

  for (const node of nodes) {
    const nodeText = node.data;
    if (!nodeText.includes("/") && !nodeText.includes("\\")) continue;
    // Already wrapped tokens are skipped, which keeps a re-run idempotent.
    // Inline `code` is deliberately absent: that is how a plan writes a path.
    if (
      node.parentElement?.closest(
        "pre, a, .katex, button, .file-mention-token, .file-path-token",
      )
    )
      continue;

    const fragment = document.createDocumentFragment();
    let cursor = 0;
    let found = false;
    candidate.lastIndex = 0;
    let match: RegExpExecArray | null;
    while ((match = candidate.exec(nodeText)) !== null) {
      // Only a token that opens the line or follows whitespace is a path.
      if (match.index > 0 && !/\s/.test(nodeText[match.index - 1])) continue;
      const path = filePathToken(match[0]);
      if (!path) continue;
      found = true;
      if (match.index > cursor) {
        fragment.appendChild(
          document.createTextNode(nodeText.slice(cursor, match.index)),
        );
      }
      // A chip promises "reveal on click", so it only forms when the
      // sandbox can locate the file: the batch check below answers every
      // path met for the first time, and a citation that fails renders as
      // plain prose instead of a dead link.
      const answered = pathExistsCache.get(path);
      const unknown = answered === undefined;
      if (unknown && !inFlightPaths.has(path)) {
        unknownPaths.add(path);
        inFlightPaths.add(path);
      }
      if (unknown || answered === true) {
        const span = document.createElement("span");
        span.className = "file-path-token";
        span.dataset.path = path;
        if (unknown) span.dataset.pending = "1";
        span.textContent = path;
        span.title = text("chat.filePathRevealTitle");
        fragment.appendChild(span);
      } else {
        fragment.appendChild(document.createTextNode(path));
      }
      cursor = match.index + path.length;
    }
    if (!found) continue;
    if (cursor < nodeText.length) {
      fragment.appendChild(document.createTextNode(nodeText.slice(cursor)));
    }
    node.replaceWith(fragment);
  }

  // One invoke per rebuild for the paths this pass met for the first time;
  // the cache keeps a streamed rebuild from re-asking about the same file.
  if (unknownPaths.size > 0) {
    const paths = Array.from(unknownPaths);
    statWorkspacePaths(paths)
      .then((exists) => {
        const missing = new Set<string>();
        paths.forEach((path, index) => {
          pathExistsCache.set(path, exists[index] === true);
          if (exists[index] !== true) missing.add(path);
          inFlightPaths.delete(path);
        });
        // Spans painted before the answer arrived are demoted in place; a
        // rebuild that already knows renders plain text from the start.
        root
          .querySelectorAll<HTMLElement>(".file-path-token[data-pending]")
          .forEach((span) => {
            if (missing.has(span.dataset.path ?? "")) {
              span.replaceWith(
                document.createTextNode(span.textContent ?? ""),
              );
            }
          });
      })
      .catch(() => {
        // The sandbox is unreachable: leave the chips optimistically
        // clickable rather than stripping the feature over a transport error.
        paths.forEach((path) => inFlightPaths.delete(path));
      });
  }
}

/** Trailing punctuation belongs to the sentence, not to the file. */
export const FILE_PATH_TRAILING = /[.,;:!?)，。；：！？…）】》」』"']+$/;

/**
 * Whether a candidate run of characters reads as a file path — and the path
 * itself once the wrapping characters and trailing punctuation are off it.
 *
 * `..` climbing is not refused here: whether a path really stays inside the
 * workspace is decided by the Rust sandbox, which canonicalises it. A token
 * that fails there surfaces as a notice on click instead of being guessed at
 * in the webview.
 */
export function filePathToken(raw: string): string | null {
  const cleaned = raw
    .replace(FILE_PATH_TRAILING, "")
    .replace(/^[`"'<(（【]+/, "");
  // markdown-it's typographer turns a leading `..` into the ellipsis glyph,
  // which would fail the head test below — a parent-relative path
  // (`..\data\tmp\notes.txt`) arrives as `…\data\tmp\notes.txt`. Restore it so
  // the click target is the real path, not the glyph.
  const unellipsed = cleaned.startsWith("…")
    ? ".." + cleaned.slice(1)
    : cleaned;
  if (unellipsed.length < 3) return null;
  if (unellipsed.includes("://")) return null;
  const separator = unellipsed.search(/[\\/]/);
  if (separator < 0) return null;
  const head = unellipsed.slice(0, separator);
  // A drive letter (`E:\…`), a relative head (`./src`, `../src`) or a plain
  // name; anything else (`see:src/…`) reads as prose.
  if (head.length > 0 && !/^(?:[A-Za-z]:|[\w.@+-]+)$/.test(head)) return null;
  if (!/\.[A-Za-z0-9][A-Za-z0-9+.-]*$/.test(unellipsed)) return null;
  return unellipsed;
  return cleaned;
}

/**
 * Fill the placeholder `<img>`s a local `![](path)` rendered with data URLs
 * from the Rust sandbox.
 *
 * The webview cannot read a file on its own, so every local image costs one
 * `read_workspace_image` invoke; the cache keeps a streamed rebuild from
 * re-reading the same file, and a refused path stays refused. A refusal is
 * silent — the alt text the markdown carried is better than a broken glyph,
 * and a streaming reply must not interrupt itself to report a missing file.
 *
 * An element carries `data-hydrated` once its picture is in place. Until then
 * it is a 1×1 placeholder, which is what the viewer checks before opening it
 * (`openImagePreview` in `ChatMessage.tsx`).
 */
/** Cap on cached data URLs: a reply references a handful of images, and each
 *  entry can hold ~10 MB of base64, so the cache is bounded FIFO — eviction
 *  only ever costs one re-invoke, never a wrong picture. */
export const LOCAL_IMAGE_CACHE_MAX = 32;

export const localImageDataUrls = new Map<string, string | null>();

export function cacheLocalImage(src: string, dataUrl: string | null) {
  if (localImageDataUrls.size >= LOCAL_IMAGE_CACHE_MAX) {
    const oldest = localImageDataUrls.keys().next().value;
    if (oldest !== undefined) localImageDataUrls.delete(oldest);
  }
  localImageDataUrls.set(src, dataUrl);
}

export function hydrateLocalImages(
  root: HTMLElement,
  scopes: readonly HTMLElement[] = [root],
) {
  scopes
    .flatMap((scope) =>
      Array.from(
        scope.querySelectorAll<HTMLImageElement>(
        "img.message-image-local[data-local-src]",
      ),
      ),
    )
    .forEach((img) => {
      const src = img.dataset.localSrc ?? "";
      if (!src) return;
      const cached = localImageDataUrls.get(src);
      if (cached === undefined) {
        // Reserve the slot so a rebuild mid-flight never re-reads the file.
        cacheLocalImage(src, null);
        readWorkspaceImage(src)
          .then((dataUrl) => {
            cacheLocalImage(src, dataUrl);
            if (img.isConnected && img.dataset.localSrc === src) {
              img.src = dataUrl;
              img.dataset.hydrated = "1";
            }
          })
          .catch(() => {
            cacheLocalImage(src, null);
            if (!img.isConnected || img.dataset.localSrc !== src) return;
            img.replaceWith(document.createTextNode(img.alt || src));
          });
        return;
      }
      if (cached) {
        img.src = cached;
        img.dataset.hydrated = "1";
      } else {
        img.replaceWith(document.createTextNode(img.alt || src));
      }
    });
}

/**
 * Wrap `/skill-name` mentions in the body with the same accent span `@file`
 * mentions wear — a slash token is a reference to a workspace skill, not prose.
 *
 * Mirrors `activeSlashQuery` in `slashMention.ts`: the `/` must open the line or
 * follow whitespace. A token only counts when it names a known skill (see
 * `skillNames`), so paths (`/usr/bin`) and fractions stay untouched, and
 * trailing punctuation is left outside the token.
 */
export function highlightSkillMentions(root: HTMLElement, known: Set<string>) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  while (walker.nextNode()) nodes.push(walker.currentNode as Text);

  const token = /\/([^\s/@#<>]+)/g;

  for (const node of nodes) {
    const text = node.data;
    if (!text.includes("/")) continue;
    // Already wrapped tokens are skipped, which keeps a re-run idempotent.
    if (
      node.parentElement?.closest(
        "pre, code, a, .katex, button, .file-mention-token",
      )
    )
      continue;

    const fragment = document.createDocumentFragment();
    let cursor = 0;
    let found = false;
    token.lastIndex = 0;
    let match: RegExpExecArray | null;
    while ((match = token.exec(text)) !== null) {
      if (match.index > 0 && !/\s/.test(text[match.index - 1])) continue;
      // Punctuation belongs to the sentence, not to the skill name.
      const raw = match[0].replace(/[.,;:!?)\]}"']+$/, "");
      if (!known.has(raw.slice(1))) continue;
      found = true;
      if (match.index > cursor) {
        fragment.appendChild(
          document.createTextNode(text.slice(cursor, match.index)),
        );
      }
      const span = document.createElement("span");
      span.className = "file-mention-token";
      span.textContent = raw;
      fragment.appendChild(span);
      cursor = match.index + raw.length;
    }
    if (!found) continue;
    if (cursor < text.length) {
      fragment.appendChild(document.createTextNode(text.slice(cursor)));
    }
    node.replaceWith(fragment);
  }
}

/**
 * Wrap `+agent` mentions in the body with the same accent span `@file` and
 * `/skill` mentions wear. Only a token naming a known agent is highlighted:
 * `+` is an ordinary character in arithmetic (`2 + 2`) and in `C++`, so an
 * unknown token must stay exactly as typed.
 */
export function highlightAgentMentions(root: HTMLElement, known: Set<string>) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  while (walker.nextNode()) nodes.push(walker.currentNode as Text);

  const token = /\+([^\s+@/<>#]+)/g;

  for (const node of nodes) {
    const text = node.data;
    if (!text.includes("+")) continue;
    // Already wrapped tokens are skipped, which keeps a re-run idempotent.
    if (
      node.parentElement?.closest(
        "pre, code, a, .katex, button, .file-mention-token",
      )
    )
      continue;

    const fragment = document.createDocumentFragment();
    let cursor = 0;
    let found = false;
    token.lastIndex = 0;
    let match: RegExpExecArray | null;
    while ((match = token.exec(text)) !== null) {
      // Only a token that opens the line or follows whitespace is a mention.
      if (match.index > 0 && !/\s/.test(text[match.index - 1])) continue;
      // Punctuation belongs to the sentence, not to the agent token.
      const raw = match[0].replace(/[.,;:!?，。；：！？)\]}"']+$/, "");
      const name = raw.slice(1);
      if (!known.has(name)) continue;
      found = true;
      if (match.index > cursor) {
        fragment.appendChild(
          document.createTextNode(text.slice(cursor, match.index)),
        );
      }
      const span = document.createElement("span");
      span.className = "file-mention-token";
      span.textContent = raw;
      fragment.appendChild(span);
      cursor = match.index + raw.length;
    }
    if (!found) continue;
    if (cursor < text.length) {
      fragment.appendChild(document.createTextNode(text.slice(cursor)));
    }
    node.replaceWith(fragment);
  }
}

/**
 * Wrap `#folder` mentions (the conversation's sub-workspace) with the same
 * accent span `@file`, `/skill` and `+agent` mentions wear.
 *
 * Only a token naming the folder this conversation is pinned to is highlighted:
 * `#` is also a Markdown heading and a line-range marker (`@src/App.tsx#12`),
 * so an unknown token must stay exactly as typed.
 */
export function highlightSubWorkspaceMentions(root: HTMLElement, known: Set<string>) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  while (walker.nextNode()) nodes.push(walker.currentNode as Text);

  const token = /#([^\s@#]+)/g;

  for (const node of nodes) {
    const text = node.data;
    if (!text.includes("#")) continue;
    // Already wrapped tokens are skipped, which keeps a re-run idempotent.
    if (
      node.parentElement?.closest(
        "pre, code, a, .katex, button, .file-mention-token",
      )
    )
      continue;

    const fragment = document.createDocumentFragment();
    let cursor = 0;
    let found = false;
    token.lastIndex = 0;
    let match: RegExpExecArray | null;
    while ((match = token.exec(text)) !== null) {
      // Only a `#` that opens the line or follows whitespace is a mention —
      // the `#` of `@src/App.tsx#12` is a line range, and `C#` is a language.
      if (match.index > 0 && !/\s/.test(text[match.index - 1])) continue;
      // Punctuation belongs to the sentence, not to the folder token.
      const raw = match[0].replace(/[.,;:!?，。；：！？)\]}"']+$/, "");
      const path = raw.slice(1);
      if (!known.has(path)) continue;
      found = true;
      if (match.index > cursor) {
        fragment.appendChild(
          document.createTextNode(text.slice(cursor, match.index)),
        );
      }
      const span = document.createElement("span");
      span.className = "file-mention-token";
      span.textContent = raw;
      fragment.appendChild(span);
      cursor = match.index + raw.length;
    }
    if (!found) continue;
    if (cursor < text.length) {
      fragment.appendChild(document.createTextNode(text.slice(cursor)));
    }
    node.replaceWith(fragment);
  }
}
