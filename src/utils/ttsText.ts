/**
 * Text preparation for MOSS-TTS-Nano spoken replies on the voice capsule:
 * strip Markdown/code/URLs (pure-code answers never get read aloud), split
 * on CJK / English sentence boundaries during streaming, and cap chunk size
 * so synthesis latency per request stays small.
 */

const DEFAULT_MAX_CHARS = 110;

/** Same-length string where code blocks and URLs are blanked so sentence
 * boundary detection ignores dots/newlines inside them without moving indices. */
function boundaryMask(text: string): string {
  const out = text.split("");
  const blankRange = (from: number, to: number) => {
    for (let k = from; k < to; k += 1) out[k] = " ";
  };

  // Fenced code blocks (closed or still open during streaming).
  const fenceRe = /```[\s\S]*?(?:```|$)/g;
  let m: RegExpExecArray | null;
  while ((m = fenceRe.exec(text)) !== null) {
    blankRange(m.index, m.index + m[0].length);
  }
  // Inline code spans.
  const inlineRe = /`[^`]*`/g;
  while ((m = inlineRe.exec(text)) !== null) {
    blankRange(m.index, m.index + m[0].length);
  }
  // Markdown link destinations: `[label](https://...)`.
  const linkRe = /(\]\()[^)]*(\))/g;
  while ((m = linkRe.exec(text)) !== null) {
    blankRange(m.index + 1, m.index + m[0].length - 1);
  }
  // Bare URLs.
  const urlRe = /https?:\/\/[^\s<>"'”。！？，；）】]+/gi;
  while ((m = urlRe.exec(text)) !== null) {
    blankRange(m.index, m.index + m[0].length);
  }
  return out.join("");
}

function stripEmojiAndPictographs(s: string): string {
  let out = "";
  for (const ch of s) {
    const cp = ch.codePointAt(0) ?? 0;
    if (
      (cp >= 0x1f000 && cp <= 0x1faff) ||
      (cp >= 0x2600 && cp <= 0x27bf) ||
      (cp >= 0xfe00 && cp <= 0xfe0f) ||
      cp === 0x200d
    ) {
      out += " ";
    } else {
      out += ch;
    }
  }
  return out;
}

/** Convert Markdown assistant text into clean speakable plain text. */
export function cleanForSpeech(raw: string): string {
  let s = raw;
  s = s.replace(/```[\s\S]*?(?:```|$)/g, " ");
  s = s.replace(/`([^`]*)`/g, "$1");
  s = s.replace(/!\[([^\]]*)\]\([^)]*\)/g, "$1");
  s = s.replace(/\[([^\]]*)\]\([^)]*\)/g, "$1");
  s = s.replace(/https?:\/\/[^\s<>"'”。！？，；）】]+/gi, " ");
  s = s.replace(/<\/?[a-zA-Z][^>]*>/g, " ");
  // Line-leading headings / list markers and horizontal rules.
  s = s.replace(/^\s*[-—=]{3,}\s*$/gm, " ");
  s = s.replace(/^\s*#{1,6}\s+/gm, "");
  s = s.replace(/^\s*(?:[-*+>]+|\d+[.)、])\s+/gm, "");
  s = s.replace(/(\*\*|__|~~)/g, "").replace(/\*/g, "");
  s = s.replace(/\|/g, " ");
  s = stripEmojiAndPictographs(s);
  return s.replace(/\s+/g, " ").replace(/\s+([，。！？、；：])/g, "$1").trim();
}

/** True when text has at least one letter / digit / CJK character to read. */
export function hasSpeakableContent(text: string): boolean {
  return /[A-Za-z0-9\u3400-\u9fff]/.test(cleanForSpeech(text));
}

const CLOSERS = new Set(['"', "”", "’", "'", ")", "）", "】", "]"]);
const ENDERS = new Set(["。", "！", "？", ".", "!", "?", "；", ";", "\n"]);

/** Break one long cleaned sentence into bounded synthesis chunks. */
function splitLongChunk(sentence: string, maxChars: number): string[] {
  if (sentence.length <= maxChars) return [sentence];
  const parts: string[] = [];
  let rest = sentence;
  const softBreaks = [",", "，", "、", "；", ";", " "];
  while (rest.length > maxChars) {
    const window = rest.slice(0, maxChars);
    let cut = -1;
    for (const ch of softBreaks) {
      const idx = window.lastIndexOf(ch);
      if (idx > cut) cut = idx;
    }
    const end = cut >= Math.floor(maxChars * 0.35) ? cut + 1 : maxChars;
    const piece = rest.slice(0, end).trim();
    if (piece) parts.push(piece);
    rest = rest.slice(end).trim();
  }
  if (rest) {
    // Merge a tiny tail (e.g. "吗？") onto the previous chunk when reasonable.
    const last = parts[parts.length - 1];
    if (last && rest.length < 4 && last.length + rest.length <= maxChars + 8) {
      parts[parts.length - 1] = `${last}${rest}`;
    } else {
      parts.push(rest);
    }
  }
  return parts.filter(hasSpeakableContent);
}

/**
 * Extract complete sentences from a streaming answer prefix. Only text up to
 * `consumedChars` was consumed; `rest` is the untouched remainder to carry
 * over to the next chunk (`answer.slice(cursor + consumedChars)`).
 */
export function takeCompleteSentences(
  input: string,
  maxChars: number = DEFAULT_MAX_CHARS,
): { sentences: string[]; rest: string; consumedChars: number } {
  const mask = boundaryMask(input);
  const sentences: string[] = [];
  let start = 0;
  let i = 0;

  const emitRange = (from: number, to: number) => {
    const cleaned = cleanForSpeech(input.slice(from, to));
    if (hasSpeakableContent(cleaned)) {
      sentences.push(...splitLongChunk(cleaned, maxChars));
    }
  };

  while (i < input.length) {
    const ch = mask[i];
    if (!ENDERS.has(ch)) {
      i += 1;
      continue;
    }
    if (ch === "." && /[0-9]/.test(input[i + 1] ?? "")) {
      i += 1;
      continue;
    }
    let j = i + 1;
    while (j < input.length && CLOSERS.has(input[j])) j += 1;
    emitRange(start, j);
    while (j < input.length && /\s/.test(input[j])) j += 1;
    start = j;
    i = j;
  }

  return {
    sentences,
    rest: input.slice(start),
    consumedChars: start,
  };
}

/** Flush the final leftover text at end-of-turn (may not end in punctuation). */
export function flushSpeechTail(
  input: string,
  maxChars: number = DEFAULT_MAX_CHARS,
): string[] {
  const { sentences, rest } = takeCompleteSentences(input, maxChars);
  const tail = cleanForSpeech(rest);
  if (hasSpeakableContent(tail)) {
    sentences.push(...splitLongChunk(tail, maxChars));
  }
  return sentences;
}
