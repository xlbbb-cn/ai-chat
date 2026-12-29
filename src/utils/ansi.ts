/**
 * Shell colour, read out of the escape sequences instead of printed.
 *
 * A `run_shell` result arrives carrying the colouring the terminal would have
 * shown: SGR sequences such as `ESC [ 7 m` or `ESC [ 32;1 m`, which PowerShell
 * and the tools it runs write for a console. Dropped into a `<pre>` they cannot
 * be read — the ESC vanishes and the `[7m` is left standing in the middle of
 * the words. `ansiRuns` splits the text into runs and names the style each run
 * was written in, so `AnsiText` can draw it the way the terminal would have.
 *
 * Only SGR (`… m`) is read: it is the one sequence that says how the text
 * looks. Everything else — a cursor move, an erase-line, a window title, the
 * half sequence a clipped head ends on — is terminal furniture and is dropped.
 */

export type AnsiColor =
  | "black"
  | "red"
  | "green"
  | "yellow"
  | "blue"
  | "magenta"
  | "cyan"
  | "white";

/** What one run of text was written in. Only the set attributes are present. */
export interface AnsiStyle {
  fg?: AnsiColor;
  fgBright?: boolean;
  bg?: AnsiColor;
  bgBright?: boolean;
  bold?: boolean;
  dim?: boolean;
  italic?: boolean;
  underline?: boolean;
  reverse?: boolean;
}

export interface AnsiRun {
  /** The text itself, with no escape sequence left in it. */
  text: string;
  /** The style in force while it was written; `null` when nothing was set. */
  style: AnsiStyle | null;
}

const ESC = 0x1b;
const BEL = 0x07;
const COLORS: AnsiColor[] = [
  "black",
  "red",
  "green",
  "yellow",
  "blue",
  "magenta",
  "cyan",
  "white",
];

function resetStyle(style: AnsiStyle) {
  for (const key of Object.keys(style) as (keyof AnsiStyle)[]) delete style[key];
}

function setColor(style: AnsiStyle, target: "fg" | "bg", color: AnsiColor, bright: boolean) {
  if (target === "fg") {
    style.fg = color;
    if (bright) style.fgBright = true;
    else delete style.fgBright;
  } else {
    style.bg = color;
    if (bright) style.bgBright = true;
    else delete style.bgBright;
  }
}

function clearColor(style: AnsiStyle, target: "fg" | "bg") {
  if (target === "fg") {
    delete style.fg;
    delete style.fgBright;
  } else {
    delete style.bg;
    delete style.bgBright;
  }
}

function isPlain(style: AnsiStyle): boolean {
  return (
    style.fg === undefined &&
    style.bg === undefined &&
    !style.bold &&
    !style.dim &&
    !style.italic &&
    !style.underline &&
    !style.reverse
  );
}

function sameStyle(a: AnsiStyle | null, b: AnsiStyle | null): boolean {
  if (a === null || b === null) return a === b;
  return (
    a.fg === b.fg &&
    !!a.fgBright === !!b.fgBright &&
    a.bg === b.bg &&
    !!a.bgBright === !!b.bgBright &&
    !!a.bold === !!b.bold &&
    !!a.dim === !!b.dim &&
    !!a.italic === !!b.italic &&
    !!a.underline === !!b.underline &&
    !!a.reverse === !!b.reverse
  );
}

/**
 * Apply one SGR parameter list (`32;1`, `0`, `38;5;9` …) to the style in
 * force. A colon-separated list (`38:2::r:g:b`) is not read — the semicolon
 * form is what PowerShell and the tools behind it write.
 */
function applySgr(style: AnsiStyle, params: string) {
  // `?25`, `>0` …: a private sequence that happens to end in `m`, not a colour.
  if (params !== "" && !/^[0-9;]+$/.test(params)) return;
  const codes =
    params === "" ? [0] : params.split(";").map((part) => (part === "" ? 0 : Number(part)));
  for (let index = 0; index < codes.length; index += 1) {
    const code = codes[index];
    if (code === 0) resetStyle(style);
    else if (code === 1) style.bold = true;
    else if (code === 2) style.dim = true;
    else if (code === 3) style.italic = true;
    else if (code === 4) style.underline = true;
    else if (code === 7) style.reverse = true;
    else if (code === 21 || code === 22) {
      delete style.bold;
      delete style.dim;
    } else if (code === 23) delete style.italic;
    else if (code === 24) delete style.underline;
    else if (code === 27) delete style.reverse;
    else if (code >= 30 && code <= 37) setColor(style, "fg", COLORS[code - 30], false);
    else if (code === 39) clearColor(style, "fg");
    else if (code >= 40 && code <= 47) setColor(style, "bg", COLORS[code - 40], false);
    else if (code === 49) clearColor(style, "bg");
    else if (code >= 90 && code <= 97) setColor(style, "fg", COLORS[code - 90], true);
    else if (code >= 100 && code <= 107) setColor(style, "bg", COLORS[code - 100], true);
    else if (code === 38 || code === 48) {
      // An extended colour: `5;n` is the 256-colour palette, `2;r;g;b` is
      // truecolour. The named sixteen below 16 map onto the palette; anything
      // past them is not a colour this app has a token for, so it leaves the
      // ink it found rather than inventing one.
      const target = code === 38 ? "fg" : "bg";
      const kind = codes[index + 1];
      if (kind === 5) {
        const n = codes[index + 2];
        if (n !== undefined && n < COLORS.length * 2) {
          setColor(style, target, COLORS[n % COLORS.length], n >= COLORS.length);
        }
        index += 2;
      } else if (kind === 2) {
        index += 4;
      } else if (kind !== undefined) {
        index += 1;
      }
    }
    // Any other code is ignored — a terminal would not know it either.
  }
}

/** Whether a code can sit inside a CSI sequence before its final byte. */
function isCsiBody(code: number): boolean {
  return code >= 0x20 && code <= 0x3f;
}

export function ansiRuns(text: string): AnsiRun[] {
  if (text === "") return [];
  // The fast path: a result without a single ESC — every `file_actions`
  // payload, every plain sentence — is one run of itself, nothing to split.
  if (!text.includes("\u001b")) return [{ text, style: null }];

  const runs: AnsiRun[] = [];
  const style: AnsiStyle = {};
  let buffer = "";
  let index = 0;

  function flush() {
    if (buffer === "") return;
    const snapshot = isPlain(style) ? null : { ...style };
    const last = runs[runs.length - 1];
    // Two stretches that ended up with the same style read as one run: a
    // sequence that merely set what was already set must not split a word.
    if (last && sameStyle(last.style, snapshot)) last.text += buffer;
    else runs.push({ text: buffer, style: snapshot });
    buffer = "";
  }

  while (index < text.length) {
    const ch = text[index];
    if (ch !== "\u001b") {
      buffer += ch;
      index += 1;
      continue;
    }
    flush();
    const next = text[index + 1];
    if (next === undefined) {
      // A lone ESC at the very end: the clip cut the sequence after its intro.
      index += 1;
      continue;
    }
    if (next === "[") {
      // CSI: parameter / intermediate bytes, then one final byte. A sequence
      // that runs off the end of the text is the clip's cut — drop the rest.
      let end = index + 2;
      while (end < text.length && isCsiBody(text.charCodeAt(end))) end += 1;
      if (end >= text.length) break;
      const final = text.charCodeAt(end);
      if (final >= 0x40 && final <= 0x7e) {
        if (final === 0x6d) applySgr(style, text.slice(index + 2, end));
        index = end + 1;
        continue;
      }
      // Not a well-formed sequence: drop what was read, keep the character.
      index = end;
      continue;
    }
    if (next === "]") {
      // OSC — a window title or a hyperlink — ends at BEL or ST (`ESC \`).
      let end = index + 2;
      while (end < text.length) {
        const code = text.charCodeAt(end);
        if (code === BEL) {
          end += 1;
          break;
        }
        if (code === ESC && text[end + 1] === "\\") {
          end += 2;
          break;
        }
        end += 1;
      }
      index = end;
      continue;
    }
    // Every other escape — charset designation `ESC ( B`, saved cursor, … — is
    // intermediates (0x20–0x2F) and one final byte (0x30–0x7E): furniture.
    let end = index + 1;
    while (
      end < text.length &&
      text.charCodeAt(end) >= 0x20 &&
      text.charCodeAt(end) <= 0x2f
    ) {
      end += 1;
    }
    if (end < text.length) {
      const final = text.charCodeAt(end);
      if (final >= 0x30 && final <= 0x7e) end += 1;
    }
    index = end;
  }
  flush();
  return runs;
}

/**
 * The same text with every escape sequence taken out. A one-line preview (a
 * tool row's tail, a task's last line) has no room for a fill or a colour of
 * its own, so it reads the words without the sequences.
 */
export function stripAnsi(text: string): string {
  return ansiRuns(text)
    .map((run) => run.text)
    .join("");
}

type Tone = { name: AnsiColor | "ink" | "canvas"; bright: boolean };

/**
 * The class names `AnsiText.css` paints a run with. Pure, so the mapping is
 * testable without a DOM: `ansi-fg-*` / `ansi-bg-*` (with a `bright-` infix for
 * the 90–97 / 100–107 half), `ansi-bold`, `ansi-dim`, `ansi-italic`,
 * `ansi-underline`.
 */
export function ansiClasses(style: AnsiStyle): string {
  const classes: string[] = [];
  // Reverse video swaps ink and fill: what `ESC [ 7 m` draws is the fill
  // painted with the colour that would have been the text. A colour that was
  // not set is that default — so a lone `ESC [ 7 m` reads as a bar of ink
  // (`--c-text`) carrying the canvas colour as its text (`--c-bg`).
  const fg: Tone | null = style.reverse
    ? style.bg
      ? { name: style.bg, bright: !!style.bgBright }
      : { name: "canvas", bright: false }
    : style.fg
      ? { name: style.fg, bright: !!style.fgBright }
      : null;
  const bg: Tone | null = style.reverse
    ? style.fg
      ? { name: style.fg, bright: !!style.fgBright }
      : { name: "ink", bright: false }
    : style.bg
      ? { name: style.bg, bright: !!style.bgBright }
      : null;

  if (style.dim) classes.push("ansi-dim");
  if (fg) classes.push(`ansi-fg-${fg.bright ? "bright-" : ""}${fg.name}`);
  if (bg) {
    classes.push(`ansi-bg-${bg.bright ? "bright-" : ""}${bg.name}`);
    // A fill with no colour named for the text: the text goes to the canvas
    // colour, or the ink would sit on a fill as dark as itself.
    if (!fg) classes.push("ansi-on-fill");
  }
  if (style.bold) classes.push("ansi-bold");
  if (style.italic) classes.push("ansi-italic");
  if (style.underline) classes.push("ansi-underline");
  return classes.join(" ");
}
