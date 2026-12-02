/**
 * Multi-bubble replies: one turn, several messages.
 *
 * A person does not answer a question in one 800-word wall — they send a line,
 * then another, then a short correction. The voice block (`prompt::voice_block`)
 * asks the model for a line containing only `¶` where it would have pressed
 * send, and this module is the only thing that reads that marker:
 *
 * - `splitBubbles` cuts a reply into the blocks the transcript draws as
 *   separate bubbles. It runs on every render (streaming included), so the
 *   marker never survives to the screen, not even for one frame of typing.
 *
 * Two rules keep it honest. **The marker is a line of its own** (`¶`, optionally
 * with the rest of the line starting the next message), so a `¶` inside prose
 * never splits anything. **A fenced code block is frozen**: a model that puts a
 * marker inside a code fence gets it rendered as code, because cutting there
 * would break the snippet the user is about to copy.
 */

/** The split marker. A line that starts with it ends the current bubble. */
export const BUBBLE_MARKER = "\u00b6";

/**
 * At most this many bubbles per turn. The prompt asks for three; a runaway
 * reply that sends nine one-word lines is merged rather than drawn as a wall of
 * separate bubbles — the shape is meant to read as speech, not as a metronome.
 */
const MAX_BUBBLES = 3;

function isFence(line: string): boolean {
  const trimmed = line.trimStart();
  return trimmed.startsWith("```") || trimmed.startsWith("~~~");
}

/**
 * The reply cut into the blocks the transcript draws one under another. A reply
 * without a marker comes back as a single block, so callers never special-case
 * the common case; empty blocks are dropped.
 */
export function splitBubbles(source: string): string[] {
  if (!source.includes(BUBBLE_MARKER)) {
    return source.trim() ? [source] : [];
  }
  const blocks: string[] = [];
  let current: string[] = [];
  let fenced = false;
  const flush = () => {
    const text = current.join("\n").trim();
    if (text) blocks.push(text);
    current = [];
  };
  for (const line of source.split(/\r?\n/)) {
    if (isFence(line)) {
      fenced = !fenced;
      current.push(line);
      continue;
    }
    const trimmed = line.trim();
    if (!fenced && trimmed.startsWith(BUBBLE_MARKER)) {
      flush();
      // `¶ 就这样` ends the previous message *and* opens the next one.
      const rest = trimmed.slice(BUBBLE_MARKER.length).trim();
      if (rest) current.push(rest);
      continue;
    }
    current.push(line);
  }
  flush();

  if (blocks.length > MAX_BUBBLES) {
    const head = blocks.slice(0, MAX_BUBBLES - 1);
    const tail = blocks.slice(MAX_BUBBLES - 1).join("\n\n");
    return [...head, tail];
  }
  return blocks;
}

