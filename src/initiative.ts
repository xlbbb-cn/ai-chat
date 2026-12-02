/**
 * Speaking first: when the assistant may open the conversation on its own.
 *
 * The hard half of a proactive assistant is not talking — it is knowing when to
 * shut up. An interface that pipes up every hour is a notification service, and
 * a notification service is the one thing a person never mistakes for a person.
 * So the decision is a **veto chain of local facts**, evaluated in order, with
 * no model in the loop: whether to speak is a property of the screen (is a turn
 * running? is a dialog open? is the user typing? what time is it?), never
 * something the model gets to feel its way into.
 *
 * The chain, first veto wins (`decide` returns its reason, which is what makes
 * "why didn't it say anything?" answerable instead of a mystery):
 *
 *   1. the voice layer is on, and its proactive sub-option is on
 *   2. the hour is not one a person would call at (default 23:00–08:00)
 *   3. nothing is running — no turn here, no turn elsewhere, no dialog, and
 *      the composer is empty (someone typing is someone mid-sentence)
 *   4. the window is visible (speaking into a hidden window is a push
 *      notification, and this is not a push notification)
 *   5. the model had the last word, and it was at least `idleMs` ago
 *   6. the budget allows it: same-session and global cooldowns, a daily cap
 *   7. the last two lines it said went unanswered — then it stops until the
 *      user speaks again
 *
 * **Material is required.** A line with nothing to say is the worst version of
 * this feature: an unfinished todo list ("the plan you left at 3 items") is
 * material, and so is a long silence itself — but a chat with no history and no
 * plan gets nothing at all.
 *
 * State is a handful of counters and lives in `localStorage`: it is pacing
 * state about this window, not user data, and it must survive a reload without
 * a new runtime file in the backend (`timers.json` exists because a timer has
 * to fire with the app closed; this one never fires without a window open).
 */

const STORAGE_KEY = "ai-chat.initiative";

/** Everything the chain needs to know about the moment it is asked. */
export interface InitiativeInput {
  nowMs: number;
  /** `voice.enabled` — the one master switch. */
  enabled: boolean;
  /** `voice.proactive` — the sub-option, only read while `enabled`. */
  proactive: boolean;
  /** A turn is streaming in the visible chat. */
  streaming: boolean;
  /** A turn is streaming in another conversation (background driver). */
  backgroundTurn: boolean;
  /** A confirmation dialog or a `todos ask` form is open. */
  gateOpen: boolean;
  /** The composer holds text: the user is mid-sentence. */
  composing: boolean;
  /** The window is visible (`document.visibilityState`). */
  visible: boolean;
  sessionId: string | null;
  /** When this conversation last changed (a message, a tool result). */
  lastActivityMs: number | null;
  /** Who spoke last; `null` = the transcript is empty. */
  lastRole: "user" | "assistant" | "tool_group" | "system" | null;
  /** Unfinished titles of the session's active todo list. */
  pendingTodos: string[];
  state: InitiativeState;
}

/** The persisted pacing counters. One line of JSON in `localStorage`. */
export interface InitiativeState {
  /** When the layer last spoke, or `null`. */
  lastAtMs: number | null;
  /** Local day of `countToday`, `YYYY-MM-DD`, so the cap resets at midnight. */
  day: string;
  countToday: number;
  /** Consecutive unprompted lines the user has not answered. */
  ignored: number;
  /** The session the last line went to (the same-session cooldown). */
  lastSessionId: string | null;
}

export type InitiativeMaterial = "plan" | "silence";

export type InitiativeDecision =
  | { speak: false; reason: string }
  | { speak: true; reason: "ok"; material: InitiativeMaterial; gapMs: number };

/** The timings, in one object so a test (or a later setting) can move them. */
export const INITIATIVE_RULES = {
  /** Silence before the layer may speak at all. */
  idleMs: 45 * 60_000,
  /** How often the chain is asked. */
  tickMs: 60_000,
  /** No two lines to the same conversation inside this window. */
  sessionCooldownMs: 4 * 60 * 60_000,
  /** And never two lines anywhere inside this window. */
  globalCooldownMs: 90 * 60_000,
  /** Lines per local day, across every conversation. */
  dailyBudget: 2,
  /** Unanswered lines in a row before it stops for the day. */
  ignoreLimit: 2,
  /** Quiet hours, local, `[from, to)` — `23` means "from 23:00 to 08:00". */
  quietFromHour: 23,
  quietToHour: 8,
} as const;

export type InitiativeRules = {
  -readonly [K in keyof typeof INITIATIVE_RULES]: number;
};

/** The local calendar day a timestamp belongs to (`YYYY-MM-DD`). */
export function localDayKey(nowMs: number): string {
  const date = new Date(nowMs);
  const month = `${date.getMonth() + 1}`.padStart(2, "0");
  const day = `${date.getDate()}`.padStart(2, "0");
  return `${date.getFullYear()}-${month}-${day}`;
}

export function emptyInitiativeState(nowMs = Date.now()): InitiativeState {
  return {
    lastAtMs: null,
    day: localDayKey(nowMs),
    countToday: 0,
    ignored: 0,
    lastSessionId: null,
  };
}

export function loadInitiativeState(nowMs = Date.now()): InitiativeState {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return emptyInitiativeState(nowMs);
    const parsed = JSON.parse(raw) as Partial<InitiativeState> | null;
    if (!parsed || typeof parsed !== "object") return emptyInitiativeState(nowMs);
    return {
      lastAtMs: typeof parsed.lastAtMs === "number" ? parsed.lastAtMs : null,
      day: typeof parsed.day === "string" ? parsed.day : localDayKey(nowMs),
      countToday: typeof parsed.countToday === "number" ? parsed.countToday : 0,
      ignored: typeof parsed.ignored === "number" ? parsed.ignored : 0,
      lastSessionId:
        typeof parsed.lastSessionId === "string" ? parsed.lastSessionId : null,
    };
  } catch {
    // A corrupted value costs one cooldown, never a broken window.
    return emptyInitiativeState(nowMs);
  }
}

export function saveInitiativeState(state: InitiativeState): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(state));
  } catch {
    // Private mode / a full quota: the pacing simply forgets, which is the
    // gentle failure — the worst case is one line too many.
  }
}

/**
 * The user spoke (or pressed Stop, or the layer was switched off): the streak
 * is over and the next line may come sooner. Returns the state to persist.
 */
export function noteUserSpoke(state: InitiativeState, nowMs: number): InitiativeState {
  const day = localDayKey(nowMs);
  return {
    ...state,
    // A new day resets the budget without touching the cooldowns.
    day,
    countToday: state.day === day ? state.countToday : 0,
    ignored: 0,
  };
}

/** Fold in what the clock says about the day: a cap that never resets is a bug. */
function rollDay(state: InitiativeState, nowMs: number): InitiativeState {
  const day = localDayKey(nowMs);
  if (state.day === day) return state;
  return { ...state, day, countToday: 0 };
}

/** Is the hour inside the quiet window? Handles a window that wraps midnight. */
export function isQuietHour(nowMs: number, rules: InitiativeRules): boolean {
  const hour = new Date(nowMs).getHours();
  const { quietFromHour: from, quietToHour: to } = rules;
  if (from === to) return false;
  return from < to ? hour >= from && hour < to : hour >= from || hour < to;
}

/**
 * The veto chain. Pure: same input, same answer, no clock read, no storage.
 * The reason string is part of the contract — the app logs it, and a test can
 * assert the order of the rules.
 */
export function decide(
  input: InitiativeInput,
  rules: InitiativeRules = INITIATIVE_RULES,
): InitiativeDecision {
  const no = (reason: string): InitiativeDecision => ({ speak: false, reason });

  if (!input.enabled) return no("voice-off");
  if (!input.proactive) return no("proactive-off");
  if (isQuietHour(input.nowMs, rules)) return no("quiet-hours");
  if (input.streaming) return no("turn-running");
  if (input.backgroundTurn) return no("other-turn-running");
  if (input.gateOpen) return no("dialog-open");
  if (input.composing) return no("user-typing");
  if (!input.visible) return no("window-hidden");
  if (!input.sessionId) return no("no-session");
  // The user has the last word: they said something the turn has not answered
  // (a stop, a failed send). Speaking first there would talk over them.
  if (input.lastRole === "user") return no("user-spoke-last");
  if (input.lastActivityMs === null) return no("empty-transcript");
  if (input.lastRole === null) return no("empty-transcript");

  const gapMs = Math.max(0, input.nowMs - input.lastActivityMs);
  if (gapMs < rules.idleMs) return no("too-soon");

  const state = rollDay(input.state, input.nowMs);
  if (state.ignored >= rules.ignoreLimit) return no("ignored-twice");
  if (state.countToday >= rules.dailyBudget) return no("daily-budget");
  if (state.lastAtMs !== null) {
    const since = input.nowMs - state.lastAtMs;
    if (since < rules.globalCooldownMs) return no("global-cooldown");
    if (
      state.lastSessionId === input.sessionId &&
      since < rules.sessionCooldownMs
    ) {
      return no("session-cooldown");
    }
  }

  // Material: something concrete to say, or nothing at all.
  const material: InitiativeMaterial =
    input.pendingTodos.length > 0 ? "plan" : "silence";
  return { speak: true, reason: "ok", material, gapMs };
}

/** Record that the layer spoke. The caller persists the result. */
export function noteSpoke(input: InitiativeInput): InitiativeState {
  const state = rollDay(input.state, input.nowMs);
  return {
    ...state,
    lastAtMs: input.nowMs,
    lastSessionId: input.sessionId,
    countToday: state.countToday + 1,
    ignored: state.ignored + 1,
  };
}

/** `42m` / `3h` / `2d` — how long the gap has been, for the wording. */
export function humanGap(gapMs: number): { unit: "minute" | "hour" | "day"; value: number } {
  const minutes = Math.round(gapMs / 60_000);
  if (minutes < 60) return { unit: "minute", value: Math.max(1, minutes) };
  const hours = Math.round(minutes / 60);
  if (hours < 24) return { unit: "hour", value: hours };
  return { unit: "day", value: Math.round(hours / 24) };
}
