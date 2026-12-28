/**
 * The inspector panel's payload formatter.
 *
 * Tool arguments and results arrive as text, and a JSON payload carries its
 * line breaks as the two characters `\n` — a shell script, a written file, a
 * command all read as one endless line. `JSON.stringify` keeps those escapes
 * (correctly: that is valid JSON), so this lays the object out one member per
 * line *and* decodes the escapes inside strings, so a `\n` in a script reads as
 * the line break it is.
 *
 * The backend stores `input` / `output` clipped at 2000 / 4000 characters and
 * marks the cut with an ellipsis (`clip` in `tools/outcome.rs`), so the text is
 * not always parseable JSON. The layout is therefore a character walk that does
 * not need the closing braces — but it only runs on text that is JSON in the
 * first place (it parses, or it is a clipped object / array), so a plain text
 * result or a C snippet that happens to start with `{` is left alone.
 */

/** Does this text parse as complete JSON? */
function parses(text: string): boolean {
  try {
    JSON.parse(text);
    return true;
  } catch {
    return false;
  }
}

/**
 * Does a clipped text still open like a JSON object / array? `{"content":"…`
 * does; a C snippet (`{\n  int x;`) does not.
 */
function looksLikeJson(text: string): boolean {
  return /^[{[]\s*(?:"|[{[]|[-0-9]|true|false|null)/.test(text);
}

const INDENT = "  ";

/**
 * Decode one escape sequence at `text[i]` (the backslash); `null` when it is
 * not an escape this walker knows — the cut may have landed inside one.
 */
function decodeEscape(text: string, i: number): { text: string; width: number } | null {
  const escape = text[i + 1] ?? "";
  switch (escape) {
    case "n":
      return { text: "\n", width: 2 };
    case "t":
      return { text: "\t", width: 2 };
    case "r":
      // A `\r\n` body is one line break on screen; the `\r` would double it.
      return { text: "", width: 2 };
    case "b":
      return { text: "\b", width: 2 };
    case "f":
      return { text: "\f", width: 2 };
    case '"':
    case "\\":
    case "/":
      return { text: escape, width: 2 };
    case "u": {
      const hex = text.slice(i + 2, i + 6);
      if (!/^[0-9a-fA-F]{4}$/.test(hex)) return null;
      return { text: String.fromCodePoint(parseInt(hex, 16)), width: 6 };
    }
    default:
      return null;
  }
}

/** Lay out JSON-ish text: one member per line, string escapes decoded. */
function layout(text: string): string {
  const out: string[] = [];
  /** The closers of the containers that are open — also the indent depth. */
  const open: string[] = [];
  let inString = false;
  let i = 0;

  const newline = () => out.push("\n" + INDENT.repeat(open.length));

  while (i < text.length) {
    const ch = text[i];

    if (inString) {
      if (ch === "\\") {
        const escape = decodeEscape(text, i);
        if (escape) {
          out.push(escape.text);
          i += escape.width;
          continue;
        }
        // An escape the walker does not know: keep the characters as they are.
        out.push(ch, text[i + 1] ?? "");
        i += 2;
        continue;
      }
      out.push(ch);
      if (ch === '"') inString = false;
      i += 1;
      continue;
    }

    if (ch === '"') {
      inString = true;
      out.push(ch);
      i += 1;
      continue;
    }

    if (ch === "{" || ch === "[") {
      const closer = ch === "{" ? "}" : "]";
      // An empty container stays on one line: `{}` / `[]`.
      let j = i + 1;
      while (j < text.length && /\s/.test(text[j])) j += 1;
      if (text[j] === closer) {
        out.push(ch, closer);
        i = j + 1;
        continue;
      }
      out.push(ch);
      open.push(closer);
      newline();
      i += 1;
      continue;
    }

    if (ch === "}" || ch === "]") {
      open.pop();
      newline();
      out.push(ch);
      i += 1;
      continue;
    }

    if (ch === ",") {
      out.push(ch);
      newline();
      i += 1;
      continue;
    }

    if (ch === ":") {
      out.push(": ");
      i += 1;
      continue;
    }

    // Outside a string the only whitespace worth keeping is what we emit.
    if (!/\s/.test(ch)) out.push(ch);
    i += 1;
  }

  return out.join("").trimEnd();
}

/**
 * Pretty-print a payload for the inspector panel. Returns `text` unchanged when
 * it is not JSON (a text result, a log, a snippet of code).
 */
export function formatPayload(text: string): string {
  const trimmed = text.trim();
  if (trimmed === "") return text;
  const first = trimmed[0];
  if (first !== "{" && first !== "[") return text;

  const complete = parses(trimmed);
  const clipped = trimmed.endsWith("…");
  if (!complete && !(clipped && looksLikeJson(trimmed))) return text;

  return layout(trimmed);
}

/** What one line of a unified diff is, so the inspector can colour it. */
export type DiffLineKind = "file" | "hunk" | "add" | "del" | "context";

export interface DiffLine {
  kind: DiffLineKind;
  text: string;
}

/**
 * Split a unified diff into its lines and name each one.
 *
 * The leading sign is the whole rule: `--- `/`+++ ` name a file, `@@` opens a
 * hunk, `+` adds and `-` removes, anything else is context. Nothing is
 * validated — the text is whatever the model or the diff tool wrote, and a
 * line that does not open like one of those is context rather than a guess.
 */
export function diffLines(text: string): DiffLine[] {
  return text.split("\n").map((line) => {
    let kind: DiffLineKind = "context";
    if (line.startsWith("--- ") || line.startsWith("+++ ")) kind = "file";
    else if (line.startsWith("@@")) kind = "hunk";
    else if (line.startsWith("+")) kind = "add";
    else if (line.startsWith("-")) kind = "del";
    return { kind, text: line };
  });
}
