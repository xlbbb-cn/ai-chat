/**
 * A link the model wrote into a reply — `[text](https://…)` or
 * `[text](file:…)`.
 *
 * The destination is written by the model, so it is untrusted input that ends
 * up in the OS shell — the same rule as a card (`linkTarget.ts`). A web link
 * is vetted by `parseWebTarget` (http(s), host, no credentials); a file link is
 * stripped to a path and still has to pass the Rust workspace sandbox before
 * anything opens. `parseMessageLink` is also markdown-it's `validateLink`, so a
 * destination it refuses never becomes an anchor at all.
 */
import { openWebTarget, openWorkspaceTarget } from "../api";
import { parseWebTarget } from "./linkTarget";

export type MessageLink =
  | { kind: "web"; url: string }
  | { kind: "file"; path: string };

/**
 * `file:` URL → the path the sandbox reads.
 *
 * `file:///abs/path` (unix), `file:///C:/x` (windows), `file://rel/path` and
 * `file:rel/path` are the shapes a model writes; strip what the scheme adds
 * and decode what markdown-it percent-encoded.
 */
function fileUrlPath(source: string): string | null {
  let rest = source.slice("file:".length);
  if (rest.startsWith("//")) rest = rest.slice(2);
  if (!rest) return null;
  try {
    rest = decodeURIComponent(rest);
  } catch {
    return null;
  }
  if (/[\u0000-\u001f\u007f]/.test(rest)) return null;
  // `/C:/x` is a drive letter, not a folder (Windows `file:///C:/x`).
  if (/^\/[A-Za-z]:/.test(rest)) rest = rest.slice(1);
  return rest.trim() || null;
}

/**
 * The link an `href` names, or `null` when it is not one we open.
 *
 * Only `http(s)` and `file:` are links: `javascript:`, `data:`, `mailto:` and
 * relative destinations stay the literal text the model wrote, because a
 * destination `validateLink` refuses never becomes a markdown link token.
 */
export function parseMessageLink(source: string): MessageLink | null {
  const raw = source.trim();
  if (!raw) return null;
  if (/^https?:\/\//i.test(raw)) {
    const target = parseWebTarget(raw);
    return target.ok ? { kind: "web", url: target.url } : null;
  }
  if (/^file:/i.test(raw)) {
    const path = fileUrlPath(raw);
    return path ? { kind: "file", path } : null;
  }
  return null;
}

/**
 * Open a link the user clicked.
 *
 * A web link goes to the OS browser through the Rust whitelist. A file link is
 * opened by its default program — the same `open` whitelist a card uses — and
 * a type outside it (source code, an unknown extension) falls back to revealing
 * the file in the file manager. A path that is missing or outside the workspace
 * fails both ways, and the first error is the one reported.
 */
export async function openMessageLink(link: MessageLink): Promise<void> {
  if (link.kind === "web") return openWebTarget(link.url);
  try {
    await openWorkspaceTarget(link.path, "open");
  } catch (error) {
    try {
      await openWorkspaceTarget(link.path, "reveal");
    } catch {
      throw error;
    }
  }
}

/** The `.message-link` a click landed in, read back from its data attributes. */
export function messageLinkFrom(target: EventTarget | null): MessageLink | null {
  const element = target as HTMLElement | null;
  const anchor = element?.closest?.("a.message-link") as HTMLElement | null;
  if (!anchor) return null;
  const { linkKind, linkUrl, linkPath } = anchor.dataset;
  if (linkKind === "web" && linkUrl) return { kind: "web", url: linkUrl };
  if (linkKind === "file" && linkPath) return { kind: "file", path: linkPath };
  return null;
}

/** The i18n key for a failed open (the caller passes `t` and the tone). */
export function messageLinkFailedKey(
  link: MessageLink,
): "chat.linkOpenFailed" | "chat.fileLinkOpenFailed" {
  return link.kind === "web" ? "chat.linkOpenFailed" : "chat.fileLinkOpenFailed";
}
