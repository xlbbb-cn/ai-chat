import type { ChatInjection, Message, MessageContent, ToolCallEntry } from "../types";

/**
 * The empty conversation view (`messages.length === 0`) is the app's home
 * screen: starting voice there creates a fresh session. Any conversation that
 * already has messages keeps its current `sessionId` — voice must not fork it.
 */
export function shouldCreateNewSessionForVoice(messageCount: number): boolean {
  return messageCount <= 0;
}

/**
 * Silence window after the last committed system-dictation update before the
 * capsule ends dictation and sends the turn on its own. Slightly wider than
 * 1.8s so a brief thinking breath inside a long sentence does not cut it.
 */
export const VOICE_PAUSE_MS = 2000;

/** Delay after submit before reopening system dictation for voice barge-in. */
export const VOICE_BARGE_IN_START_DELAY_MS = 950;
/** Guard after (re)starting dictation before speech may interrupt the model. */
export const VOICE_BARGE_IN_ARM_DELAY_MS = 650;
/**
 * Silence window after the last transcript update during model output before
 * the spoken words count as new information and interrupt the turn.
 */
export const VOICE_BARGE_IN_SETTLE_MS = 2000;
/** Pause between model completion and auto-listening for the next turn. */
export const VOICE_CONTINUOUS_RESTART_DELAY_MS = 500;
/** Off-gap between `Win+H` toggles during a clean dictation session restart. */
export const VOICE_DICTATION_TOGGLE_GAP_MS = 240;
/** If a submitted turn never enters `streaming`, give up waiting after this. */
export const VOICE_TURN_START_GRACE_MS = 8000;
/** Tool/action rows the capsule's process panel shows at once. */
export const MAX_VOICE_TOOL_ROWS = 6;

/**
 * Resets on every non-composing text change, ignores empty transcripts, and
 * fires at most once until `reset()` — late OS insertions after a submit never
 * trigger a second turn.
 */
export class DictationPauseWatcher {
  private timer: ReturnType<typeof setTimeout> | null = null;
  private locked = false;
  private readonly onPause: () => void;
  private readonly delayMs: number;

  constructor(onPause: () => void, delayMs: number = VOICE_PAUSE_MS) {
    this.onPause = onPause;
    this.delayMs = delayMs;
  }

  update(text: string, composing = false): void {
    this.clearTimer();
    if (this.locked || composing || text.trim().length === 0) return;
    this.timer = setTimeout(() => {
      this.timer = null;
      if (this.locked) return;
      this.locked = true;
      this.onPause();
    }, this.delayMs);
  }

  lock(): void {
    this.locked = true;
    this.clearTimer();
  }

  reset(): void {
    this.clearTimer();
    this.locked = false;
  }

  dispose(): void {
    this.clearTimer();
  }

  private clearTimer(): void {
    if (this.timer !== null) {
      clearTimeout(this.timer);
      this.timer = null;
    }
  }
}

/**
 * Speech characters — letters and digits in any script. The local SenseVoice
 * decoder can hand back a lone `。` or `，` on a noise burst; punctuation and
 * whitespace do not count as speech.
 */
export function meaningfulCharCount(text: string): number {
  let count = 0;
  for (const ch of text) {
    if (/[\p{L}\p{N}]/u.test(ch)) count += 1;
  }
  return count;
}

/**
 * Whether the words heard during model output are new information: more than
 * one speech token. The 2 s pause that turns them into an interruption
 * (`VOICE_BARGE_IN_SETTLE_MS`) is measured by the `DictationPauseWatcher` in
 * `VoiceInputBar`; a one-token blip never meets it.
 */
export function isBargeInWorthy(text: string): boolean {
  return meaningfulCharCount(text) > 1;
}

/**
 * Whether the voice capsule's status line should read "initializing": the
 * local dictation model is loading while the round listens (`asr-state`).
 */
export function isModelInitializing(phase: VoicePhase, asrInitializing: boolean): boolean {
  return phase === "listening" && asrInitializing;
}

export function messagePlainText(content: MessageContent | undefined): string {
  if (!content) return "";
  if (typeof content === "string") return content;
  return content
    .filter((part) => part.type === "text")
    .map((part) => part.text)
    .join("\n");
}

export interface VoiceTurnProcess {
  answer: string;
  reasoning: string;
  toolCalls: ToolCallEntry[];
  /** Mid-turn additions delivered to this turn (`chat-injected`), background
   *  results filtered out — the same rule ChatMessage's visible row uses. */
  injections: ChatInjection[];
  error?: string;
}

/** The assistant row belonging to the latest user turn (empty defaults kept). */
export function extractLatestTurnProcess(messages: Message[]): VoiceTurnProcess | null {
  let lastUserIdx = -1;
  for (let i = messages.length - 1; i >= 0; i -= 1) {
    if (messages[i].role === "user") {
      lastUserIdx = i;
      break;
    }
  }
  for (let i = messages.length - 1; i > lastUserIdx; i -= 1) {
    const msg = messages[i];
    if (msg.role !== "assistant") continue;
    return {
      answer: messagePlainText(msg.content),
      reasoning: msg.reasoning_content ?? "",
      toolCalls: msg.tool_calls ?? [],
      injections: (msg.injections ?? []).filter((item) => item.kind !== "background_result"),
      ...(msg.error ? { error: msg.error } : {}),
    };
  }
  return null;
}

// ─── Pure multi-turn voice loop reducer ─────────────────────────────────────

export type VoicePhase = "listening" | "paused" | "thinking" | "responding";

export interface VoiceLoopState {
  phase: VoicePhase;
  /** Monotonic token; late timers/callbacks from older rounds are dropped. */
  roundId: number;
  /** Auto-listen after the answer finishes (continuous conversation loop). */
  continuous: boolean;
  /** Prompt shown at the top of the expanded view while a turn runs. */
  submittedText: string;
  /** The user closed the microphone for dictation. Orthogonal to `phase`:
   *  it survives every transition — `turn-finished` stays paused instead of
   *  auto-listening, and turns submitted while muted never schedule barge-in
   *  until the mic is turned back on. */
  micOff: boolean;
}

export type VoiceLoopEvent =
  | { type: "wave-click"; text: string }
  | { type: "enter-press"; text: string }
  | { type: "inject-input"; text: string }
  | { type: "external-turn"; text: string }
  | { type: "stream-phase"; hasAnswer: boolean }
  | { type: "turn-finished" }
  | { type: "set-continuous"; value: boolean }
  | { type: "sync-continuous"; value: boolean }
  // `text` is the composer's content when the shortcut fired: closing the mic
  // with words in the field sends (listening) or appends (output) them.
  | { type: "mic-toggle"; text?: string };

export type VoiceEffect =
  | { type: "stop-dictation" }
  | { type: "restart-dictation"; clearInput: boolean; delayMs: number }
  | { type: "submit-text"; text: string }
  | { type: "schedule-barge-in"; delayMs: number }
  | { type: "interrupt-turn" }
  | { type: "inject-text"; text: string };

export interface VoiceTransition {
  state: VoiceLoopState;
  effects: VoiceEffect[];
}

export function initialVoiceLoopState(): VoiceLoopState {
  return { phase: "listening", roundId: 1, continuous: true, submittedText: "", micOff: false };
}

export type ThinkingStage = "connecting" | "planning" | "deep";

/** Stage hint shown in the live thinking box before reasoning tokens arrive. */
export function thinkingStageForElapsed(seconds: number): ThinkingStage {
  if (seconds < 2) return "connecting";
  if (seconds < 6) return "planning";
  return "deep";
}

function unchanged(state: VoiceLoopState): VoiceTransition {
  return { state, effects: [] };
}

function submitTurn(state: VoiceLoopState, text: string): VoiceTransition {
  const trimmed = text.trim();
  if (!trimmed) return unchanged(state);
  const next: VoiceLoopState = {
    ...state,
    phase: "thinking",
    roundId: state.roundId + 1,
    submittedText: trimmed,
  };
  const effects: VoiceEffect[] = [{ type: "submit-text", text: trimmed }];
  // A muted microphone stays muted through the answer: no barge-in round.
  if (!state.micOff) {
    effects.push({ type: "schedule-barge-in", delayMs: VOICE_BARGE_IN_START_DELAY_MS });
  }
  return { state: next, effects };
}

export function transitionVoiceLoop(
  state: VoiceLoopState,
  event: VoiceLoopEvent,
): VoiceTransition {
  switch (event.type) {
    case "wave-click": {
      const text = event.text.trim();
      if (state.phase === "listening") {
        if (text) return submitTurn(state, text);
        // No words yet: pause the microphone instead of throwing the user out
        // of voice mode. `continuous` is the Settings mode flag, so pausing
        // does not flip it.
        return {
          state: { ...state, phase: "paused", submittedText: "" },
          effects: [{ type: "stop-dictation" }],
        };
      }
      if (state.phase === "paused") {
        if (text) return submitTurn(state, text);
        // Resuming keeps `state.continuous`: a Settings-off capsule pauses
        // again after this round.
        return {
          state: {
            ...state,
            phase: "listening",
            roundId: state.roundId + 1,
            submittedText: "",
            micOff: false,
          },
          effects: [{ type: "restart-dictation", clearInput: true, delayMs: 0 }],
        };
      }
      // thinking / responding — clicking the wave stops the answer; spoken or
      // typed words are additions to the running turn (`inject-input`).
      if (state.micOff) {
        // The wave still stops the answer, but a muted microphone does not
        // reopen: the capsule settles into paused with the mic off.
        return {
          state: {
            ...state,
            phase: "paused",
            roundId: state.roundId + 1,
            submittedText: "",
          },
          effects: [{ type: "interrupt-turn" }, { type: "stop-dictation" }],
        };
      }
      return {
        state: {
          ...state,
          phase: "listening",
          roundId: state.roundId + 1,
          continuous: state.continuous,
          submittedText: "",
        },
        effects: [
          { type: "interrupt-turn" },
          {
            type: "restart-dictation",
            clearInput: true,
            delayMs: VOICE_DICTATION_TOGGLE_GAP_MS + 120,
          },
        ],
      };
    }

    case "enter-press": {
      const text = event.text.trim();
      if (state.phase === "listening" || state.phase === "paused") {
        return text ? submitTurn(state, text) : unchanged(state);
      }
      // Model output: Enter adds the typed text to the running turn (the
      // composer's 追加) — it never stops the answer; the wave button does.
      return text ? transitionVoiceLoop(state, { type: "inject-input", text }) : unchanged(state);
    }

    // Words heard during model output (or typed and confirmed with Enter)
    // become an addition to the running turn — like the composer's 追加. The
    // state is untouched (same round, same prompt); only the `inject-text`
    // effect runs, and the turn carries on.
    case "inject-input": {
      if (state.phase !== "thinking" && state.phase !== "responding") return unchanged(state);
      const text = event.text.trim();
      if (!text) return unchanged(state);
      return { state, effects: [{ type: "inject-text", text }] };
    }

    // A turn started outside the capsule (an auto-sent prompt from the
    // undelivered-injection fallback, a timer, …) becomes the capsule's output
    // round so its status, panel and barge-in stay in step with the stream.
    case "external-turn": {
      if (state.phase !== "listening" && state.phase !== "paused") return unchanged(state);
      return {
        state: {
          ...state,
          phase: "thinking",
          roundId: state.roundId + 1,
          submittedText: event.text.trim(),
        },
        effects: state.micOff
          ? []
          : [{ type: "schedule-barge-in", delayMs: VOICE_BARGE_IN_START_DELAY_MS }],
      };
    }

    case "stream-phase": {
      if (state.phase !== "thinking" && state.phase !== "responding") return unchanged(state);
      const nextPhase: VoicePhase = event.hasAnswer ? "responding" : "thinking";
      if (state.phase === nextPhase) return unchanged(state);
      return { state: { ...state, phase: nextPhase }, effects: [] };
    }

    case "turn-finished": {
      if (state.phase !== "thinking" && state.phase !== "responding") return unchanged(state);
      if (state.continuous && !state.micOff) {
        return {
          state: {
            ...state,
            phase: "listening",
            roundId: state.roundId + 1,
            // `submittedText` stays: the capsule keeps the finished turn's
            // thinking / tools / answer panel on screen until the next submit
            // replaces it — showExpanded in VoiceInputBar keys on it.
          },
          effects: [
            {
              type: "restart-dictation",
              clearInput: true,
              delayMs: VOICE_CONTINUOUS_RESTART_DELAY_MS,
            },
          ],
        };
      }
      // Keep the finished answer on screen when continuous mode is off.
      return {
        state: { ...state, phase: "paused" },
        effects: [{ type: "stop-dictation" }],
      };
    }

    // Microphone toggle (the configurable capsule shortcut; `micOff` is the
    // user's intent and applies across listening / thinking / responding).
    case "mic-toggle": {
      if (state.phase === "paused") {
        // Paused means "not listening" — the shortcut always reopens the mic,
        // keeping whatever was typed/dictated so far (`clearInput: false`).
        return {
          state: {
            ...state,
            micOff: false,
            phase: "listening",
            roundId: state.roundId + 1,
          },
          effects: [{ type: "restart-dictation", clearInput: false, delayMs: 0 }],
        };
      }
      if (state.micOff) {
        // Model output with the mic muted: reopen dictation for barge-in
        // without touching the round (the turn clock keeps counting).
        return {
          state: { ...state, micOff: false },
          effects: [{ type: "restart-dictation", clearInput: false, delayMs: 0 }],
        };
      }
      // Closing the mic. Words sitting in the composer join the conversation:
      // a listening capsule sends them as the turn (and the answer runs with
      // the mic still off), a running turn takes them as an addition. An empty
      // field just pauses listening / keeps streaming.
      const text = (event.text ?? "").trim();
      if (state.phase === "listening") {
        if (text) return submitTurn({ ...state, micOff: true }, text);
        return {
          state: {
            ...state,
            micOff: true,
            phase: "paused",
            roundId: state.roundId + 1,
          },
          effects: [{ type: "stop-dictation" }],
        };
      }
      // thinking / responding: the text becomes an addition (`inject-text`),
      // then the mic closes without touching the running turn.
      return {
        state: { ...state, micOff: true },
        effects: text
          ? [{ type: "stop-dictation" }, { type: "inject-text", text }]
          : [{ type: "stop-dictation" }],
      };
    }

    // Config load: mirror the Settings default onto the loop without the
    // pause/resume side effects of the footer toggle.
    case "sync-continuous": {
      if (state.continuous === event.value) return unchanged(state);
      return { state: { ...state, continuous: event.value }, effects: [] };
    }

    case "set-continuous": {
      if (state.continuous === event.value) return unchanged(state);
      if (event.value && state.phase === "paused" && !state.submittedText && !state.micOff) {
        return {
          state: {
            ...state,
            continuous: true,
            phase: "listening",
            roundId: state.roundId + 1,
          },
          effects: [{ type: "restart-dictation", clearInput: true, delayMs: 0 }],
        };
      }
      if (!event.value && state.phase === "listening") {
        return {
          state: { ...state, continuous: false, phase: "paused" },
          effects: [{ type: "stop-dictation" }],
        };
      }
      return { state: { ...state, continuous: event.value }, effects: [] };
    }
  }
}
