import type { Message, MessageContent, ToolCallEntry } from "../types";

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
/** Extra tail silence after TTS playback finishes before reopening the mic. */
export const VOICE_SPEECH_TAIL_DELAY_MS = 300;
/** Off-gap between `Win+H` toggles during a clean dictation session restart. */
export const VOICE_DICTATION_TOGGLE_GAP_MS = 240;
/** If a submitted turn never enters `streaming`, give up waiting after this. */
export const VOICE_TURN_START_GRACE_MS = 8000;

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
 * local dictation model is loading while the round listens (`asr-state`), or
 * the speech-synthesis model is loading while the answer is due to be spoken
 * (`tts-state`).
 */
export function isModelInitializing(
  phase: VoicePhase,
  asrInitializing: boolean,
  ttsInitializing: boolean,
): boolean {
  return (phase === "listening" && asrInitializing) || (phase === "speaking" && ttsInitializing);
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
      ...(msg.error ? { error: msg.error } : {}),
    };
  }
  return null;
}

// ─── Pure multi-turn voice loop reducer ─────────────────────────────────────

export type VoicePhase = "listening" | "paused" | "thinking" | "responding" | "speaking";

export interface VoiceLoopState {
  phase: VoicePhase;
  /** Monotonic token; late timers/callbacks from older rounds are dropped. */
  roundId: number;
  /** Auto-listen after the answer finishes (continuous conversation loop). */
  continuous: boolean;
  /** Prompt shown at the top of the expanded view while a turn runs. */
  submittedText: string;
}

export type VoiceLoopEvent =
  | { type: "wave-click"; text: string }
  | { type: "enter-press"; text: string }
  | { type: "stream-phase"; hasAnswer: boolean }
  | { type: "turn-finished"; hasSpeech?: boolean }
  | { type: "speech-finished" }
  | { type: "set-continuous"; value: boolean }
  | { type: "sync-continuous"; value: boolean };

export type VoiceEffect =
  | { type: "stop-dictation" }
  | { type: "restart-dictation"; clearInput: boolean; delayMs: number }
  | { type: "submit-text"; text: string }
  | { type: "schedule-barge-in"; delayMs: number }
  | { type: "interrupt-turn" }
  | { type: "interrupt-and-submit"; text: string };

export interface VoiceTransition {
  state: VoiceLoopState;
  effects: VoiceEffect[];
}

export function initialVoiceLoopState(): VoiceLoopState {
  return { phase: "listening", roundId: 1, continuous: true, submittedText: "" };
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

function submitTurn(
  state: VoiceLoopState,
  text: string,
  interruptAndSend: boolean,
): VoiceTransition {
  const trimmed = text.trim();
  if (!trimmed) return unchanged(state);
  const next: VoiceLoopState = {
    ...state,
    phase: "thinking",
    roundId: state.roundId + 1,
    submittedText: trimmed,
  };
  const effects: VoiceEffect[] = interruptAndSend
    ? [
        { type: "interrupt-and-submit", text: trimmed },
        { type: "schedule-barge-in", delayMs: VOICE_BARGE_IN_START_DELAY_MS },
      ]
    : [
        { type: "submit-text", text: trimmed },
        { type: "schedule-barge-in", delayMs: VOICE_BARGE_IN_START_DELAY_MS },
      ];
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
        if (text) return submitTurn(state, text, false);
        // No words yet: pause the microphone instead of throwing the user out
        // of voice mode. `continuous` is the Settings mode flag, so pausing
        // does not flip it.
        return {
          state: { ...state, phase: "paused", submittedText: "" },
          effects: [{ type: "stop-dictation" }],
        };
      }
      if (state.phase === "paused") {
        if (text) return submitTurn(state, text, false);
        // Resuming keeps `state.continuous`: a Settings-off capsule pauses
        // again after this round.
        return {
          state: { ...state, phase: "listening", roundId: state.roundId + 1, submittedText: "" },
          effects: [{ type: "restart-dictation", clearInput: true, delayMs: 0 }],
        };
      }
      if (state.phase === "speaking") {
        if (text) return submitTurn(state, text, true);
        return {
          state: { ...state, phase: "listening", roundId: state.roundId + 1, continuous: state.continuous, submittedText: "" },
          effects: [{ type: "restart-dictation", clearInput: true, delayMs: VOICE_DICTATION_TOGGLE_GAP_MS + 120 }],
        };
      }
      // thinking / responding — answer is interruptible.
      if (text) return submitTurn(state, text, true);
      return {
        state: { ...state, phase: "listening", roundId: state.roundId + 1, continuous: state.continuous, submittedText: "" },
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
        return text ? submitTurn(state, text, false) : unchanged(state);
      }
      return transitionVoiceLoop(state, { type: "wave-click", text });
    }

    case "stream-phase": {
      if (state.phase !== "thinking" && state.phase !== "responding") return unchanged(state);
      const nextPhase: VoicePhase = event.hasAnswer ? "responding" : "thinking";
      if (state.phase === nextPhase) return unchanged(state);
      return { state: { ...state, phase: nextPhase }, effects: [] };
    }

    case "turn-finished": {
      if (state.phase !== "thinking" && state.phase !== "responding") return unchanged(state);
      if (event.hasSpeech) {
        // Mic closes while the remaining queued speech plays out; `speech-finished`
        // reopens continuous listening once Web Audio drains.
        return {
          state: { ...state, phase: "speaking" },
          effects: [{ type: "stop-dictation" }],
        };
      }
      if (state.continuous) {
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

    case "speech-finished": {
      if (state.phase !== "speaking") return unchanged(state);
      if (state.continuous) {
        return {
          state: { ...state, phase: "listening", roundId: state.roundId + 1 },
          effects: [
            {
              type: "restart-dictation",
              clearInput: true,
              delayMs: VOICE_CONTINUOUS_RESTART_DELAY_MS + VOICE_SPEECH_TAIL_DELAY_MS,
            },
          ],
        };
      }
      return { state: { ...state, phase: "paused" }, effects: [{ type: "stop-dictation" }] };
    }

    // Config load: mirror the Settings default onto the loop without the
    // pause/resume side effects of the footer toggle.
    case "sync-continuous": {
      if (state.continuous === event.value) return unchanged(state);
      return { state: { ...state, continuous: event.value }, effects: [] };
    }

    case "set-continuous": {
      if (state.continuous === event.value) return unchanged(state);
      if (event.value && state.phase === "paused" && !state.submittedText) {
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
