/**
 * Human typing rhythm for streamed reply text.
 *
 * A provider hands us the whole answer in a burst — the meter climbs, then the
 * turn is over. A person does not do that: they start fast, hesitate at the
 * full stop, throw in a short clause, then rattle off a burst again. Words are
 * *what* is said; this cadence is a large part of *who* is saying it, and it is
 * the cheapest part of the "voice" layer to get wrong or right.
 *
 * So `TokenPacer` sits between the `chat-token` event and the transcript:
 * tokens are buffered, then released in small chunks on a timer with jitter and
 * a longer pause after punctuation. Two hard rules keep it honest —
 *
 * - **Never fall behind for long.** While tokens arrive the chunk grows with the
 *   backlog; after the provider stops, `drain` fills a ~1.1 s budget. Measured on
 *   a 432-character reply whose provider finished in 0.66 s: the turn ends at
 *   1.73 s and no single chunk exceeds 9 characters — pasting the tail instead
 *   would be one 304-character block.
 * - **Never lose text.** A failure or a retry `flush()` synchronously before the
 *   callback (the retry subtracts the failed attempt's exact tail from the
 *   accumulator, so a buffered character would make that suffix miss). A normal
 *   completion calls `drain()` instead: the tail is revealed at a rate that
 *   fills a ~1.1 s budget, and `onDone` — which persists the accumulator —
 *   only runs when the last character is on screen. A cancelled handle
 *   *discards* what is left and drops the pending drain, so the row always keeps
 *   exactly the prefix the transcript showed.
 *
 * One switch drives it: `voice.enabled` ("Humanization", Settings → System)
 * turns on the prompt block and this rhythm together. There is no second
 * toggle, because a reply with the rules and the provider's burst is the same
 * tell the rules exist to remove.
 *
 * The flag lives here rather than in the callback signature so the one sink
 * that needs it (`api.ts`, every foreground turn) reads it without a boolean
 * threaded through `StreamCallbacks`. A turn re-attached through the background
 * driver still streams at provider speed: it keeps its own listener, and the
 * transcript is rebuilt from the backend when you switch back, so pacing there
 * would only delay a view that is about to be resynced anyway.
 */

let enabled = false;

/** Turn the rhythm on / off for every sink. Called whenever the config changes. */
export function configurePacing(next: boolean): void {
  enabled = next;
}

export function isPacingEnabled(): boolean {
  return enabled;
}

/** ~38 ticks per second before jitter: fast enough to read as typing. */
const TICK_MS = 26;
/** Chars per tick at rest (~75 chars/sec). */
const BASE_CHARS = 2;
/** A backlog of N chars is released over at most ~N/40 -> 40 ticks. */
const CATCH_UP_DIVISOR = 40;
/** Below this backlog a full stop is allowed to cost a human hesitation. */
const HESITATION_BACKLOG = 80;
/** Characters a full stop / comma should sit behind. */
const STOP_PUNCTUATION = /[。！？…；：，、,.!?;:]/;
/**
 * The tail may take this long after the provider is done. A provider hands over
 * a 400-character answer in half a second, and a human cadence cannot show it
 * that fast — without a budget the only options are "type it for four seconds"
 * (sluggish) or "paste the rest at once" (the jump that makes the whole cadence
 * pointless). One second is the compromise: it reads as typing, and nobody
 * waits for the turn to end.
 */
const DRAIN_MS = 1100;

function jitter(base: number): number {
  return base * (0.75 + Math.random() * 0.5);
}

export class TokenPacer {
  private buffer = "";
  private timer: ReturnType<typeof setTimeout> | null = null;
  private closed = false;
  /** Set while the tail is being revealed after the provider finished. */
  private drainDone: (() => void) | null = null;
  /** Wall-clock deadline for that reveal; `tick` divides the rest by it. */
  private drainDeadline = 0;

  constructor(private readonly emit: (text: string) => void) {}

  /** Buffer more text. Emits immediately once the pacer is closed. */
  push(text: string): void {
    if (!text) return;
    if (this.closed) {
      this.emit(text);
      return;
    }
    this.buffer += text;
    if (this.timer === null) this.tick();
  }

  /** Release everything buffered right now (a terminal event is arriving). */
  flush(): void {
    if (this.timer !== null) {
      clearTimeout(this.timer);
      this.timer = null;
    }
    // A pending `drain` is *superseded*, not fired: the text it described is on
    // screen already, and the caller that flushes has its own terminal path
    // (error / retry) which settles the turn itself. Leaving the callback here
    // would fire it on the next `push` — during the retry's stream — so a turn
    // would be settled early and half of it persisted.
    this.drainDone = null;
    if (!this.buffer) return;
    const text = this.buffer;
    this.buffer = "";
    this.emit(text);
  }

  /**
   * The provider is done but text is still buffered. Reveal the rest at an
   * accelerated cadence — bounded by `DRAIN_MS` no matter how much is left —
   * and call `done` when the last character is on screen.
   *
   * An error or a retry must use `flush()` instead: those need the text *now*,
   * before the next attempt's tail subtraction. Afterwards the same thing
   * happens twice: Stop calls `discard()`, the pending `done` is dropped and the
   * prefix that was shown is what the turn keeps — exactly like a stop
   * mid-stream.
   */
  drain(done: () => void): void {
    if (this.closed || !this.buffer) {
      done();
      return;
    }
    this.drainDone = done;
    this.drainDeadline = Date.now() + DRAIN_MS;
    if (this.timer === null) this.tick();
  }

  /**
   * The turn was cancelled before its text was shown (Stop, unmount, cleanup).
   * Drop what is still buffered, and drop a pending `drain` callback with it:
   * the caller persists the prefix the transcript shows a moment later, so
   * revealing one more sentence and saving a different one is worse than
   * stopping a beat early.
   */
  discard(): void {
    this.closed = true;
    this.drainDone = null;
    if (this.timer !== null) {
      clearTimeout(this.timer);
      this.timer = null;
    }
    this.buffer = "";
  }

  private tick(): void {
    this.timer = null;
    if (this.closed) return;
    if (!this.buffer) return;

    const backlog = this.buffer.length;
    // Never fall behind: the take grows with the backlog.
    // While draining the tail the divisor is the remaining budget instead, so
    // whatever is left is on screen within `DRAIN_MS`.
    // Dividing by the *remaining* ticks keeps the chunk size constant instead of
    // shrinking with the backlog — a geometric decay never reaches the end, it
    // just crawls the last few characters.
    const take = this.drainDone
      ? Math.max(
          BASE_CHARS,
          Math.ceil(backlog / Math.max(1, Math.round((this.drainDeadline - Date.now()) / TICK_MS)))
        )
      : Math.max(BASE_CHARS, Math.ceil(backlog / CATCH_UP_DIVISOR));
    const chunk = this.buffer.slice(0, take);
    this.buffer = this.buffer.slice(take);
    this.emit(chunk);

    if (!this.buffer) {
      const done = this.drainDone;
      this.drainDone = null;
      if (done) done();
      return;
    }
    // A pause only when there is nothing waiting: with a backlog to clear, a
    // hesitation would just add lag on top of lag.
    const last = chunk[chunk.length - 1] ?? "";
    const hesitate =
      !this.drainDone &&
      this.buffer.length < HESITATION_BACKLOG &&
      STOP_PUNCTUATION.test(last);
    const delay = jitter(TICK_MS) + (hesitate ? jitter(150) : 0);
    this.timer = setTimeout(() => this.tick(), delay);
  }
}
