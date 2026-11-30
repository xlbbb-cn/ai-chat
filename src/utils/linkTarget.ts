/**
 * Where a `webbrowse` / `webfile` card sends the user.
 *
 * The destination is written by the model, so it is untrusted input that ends
 * up in the OS shell: a link must be plain `http(s)` with a host and without
 * credentials, and a file path must stay inside the workspace. The same rules
 * live in `src-tauri/src/open_target.rs`, which is the copy that *decides* —
 * this one exists so a card can say "this is not a link" instead of drawing a
 * button that fails when it is clicked.
 */

/** Longest accepted destination: a card is a one-line address. */
export const MAX_TARGET_LENGTH = 2048;

export type WebTarget =
  | { ok: true; url: string; host: string }
  | { ok: false; reason: "empty" | "scheme" | "format" };

export type FileTarget =
  | { ok: true; path: string; name: string; folder: string }
  | { ok: false; reason: "empty" | "escape" };

/**
 * The destination is the first non-empty line: a fence body that carries one
 * address never carries two, and a model that explains itself on line 2 should
 * not turn the whole paragraph into a URL.
 */
export function firstLine(source: string): string {
  for (const line of source.split("\n")) {
    const trimmed = line.trim();
    if (trimmed) return trimmed;
  }
  return "";
}

/**
 * Accept only a plain `http(s)` URL.
 *
 * `javascript:`, `data:`, `file:` and `vbscript:` are what make an "open this
 * link" button dangerous, so the scheme is a whitelist rather than a blacklist.
 * Credentials (`https://github.com@evil.example`) are refused too: the card
 * shows the host, and a URL that reads as one host while opening another has no
 * legitimate use here.
 */
export function parseWebTarget(source: string): WebTarget {
  const raw = firstLine(source);
  if (!raw) return { ok: false, reason: "empty" };
  if (raw.length > MAX_TARGET_LENGTH) return { ok: false, reason: "format" };
  // A space or control character means this is not an address; the OS opener
  // would either refuse it or split it at the first space.
  if (/[\s\u0000-\u001f\u007f]/.test(raw)) return { ok: false, reason: "format" };
  let parsed: URL;
  try {
    parsed = new URL(raw);
  } catch {
    return { ok: false, reason: "format" };
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    return { ok: false, reason: "scheme" };
  }
  if (!parsed.hostname) return { ok: false, reason: "format" };
  if (parsed.username || parsed.password) return { ok: false, reason: "format" };
  // `raw`, not `parsed.href`: what the user reads on the card is exactly what
  // the backend is asked to open.
  return { ok: true, url: raw, host: parsed.host };
}

/** Quotes and backticks a model wraps around a path by habit. */
const WRAPPING = /^[`"'<>]+|[`"'>]+$/g;

/**
 * Split a workspace path into the name and the folder it sits in.
 *
 * Only the lexical escape is refused here (`..` climbing out): whether the path
 * really stays inside the workspace is decided by the Rust sandbox, which
 * canonicalises it — a lexical check in the webview would be guesswork.
 */
export function parseFileTarget(source: string): FileTarget {
  const raw = firstLine(source).replace(WRAPPING, "").trim();
  if (!raw) return { ok: false, reason: "empty" };
  if (raw.length > MAX_TARGET_LENGTH) return { ok: false, reason: "empty" };
  if (/(^|[\\/])\.\.([\\/]|$)/.test(raw)) return { ok: false, reason: "escape" };
  const parts = raw.split(/[\\/]/).filter((part) => part.length > 0);
  const name = parts[parts.length - 1] ?? raw;
  return { ok: true, path: raw, name, folder: parts.slice(0, -1).join("/") };
}

/**
 * What a link card shows under the destination: the host is the headline, so
 * the rest is the path — and for a path with no folder, its root.
 */
export function pathOf(url: string): string {
  try {
    const parsed = new URL(url);
    const rest = `${parsed.pathname}${parsed.search}${parsed.hash}`;
    return rest === "/" ? "" : rest;
  } catch {
    return "";
  }
}
