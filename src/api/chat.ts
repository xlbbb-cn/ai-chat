import {
  invoke,
} from "@tauri-apps/api/core";
import {
  listen,
  UnlistenFn,
} from "@tauri-apps/api/event";
import {
  isPacingEnabled,
  TokenPacer,
} from "../pacing";
import type {
  Message,
  MessageContent,
  InjectionProbe,
  UserInjectionReport,
  AgentTaskEvent,
  ToolCallOutcome,
  RequestHeader,
  EmbeddedRole,
} from "../types";

export interface StreamCallbacks {
  onToken: (token: string) => void;
  onReasoningToken?: (token: string) => void;
  /**
   * The backend's answer about **whether** the turn started, delivered before
   * anything can arrive on it. An admission refusal produces no event at all,
   * so a caller that retries (an automatic continuation) reads the decision
   * here instead of inferring it from an empty transcript.
   */
  onStart?: (outcome: StartOutcome) => void;
  /**
   * The backend retried a failed streaming attempt. The payload is the exact
   * text the failed attempt had streamed — drop it from the running
   * accumulator so the retry's regenerated tokens are not appended after the
   * partial text of the dead attempt.
   */
  onRetry?: (payload: { content: string; reasoning: string }) => void;
  onDone: () => void;
  /**
   * The turn produced no answer. `refused` marks the one case where nothing
   * ever started: no token, no row and no terminal event belong to it, so a
   * caller that retries must not settle what it opened as a failed reply.
   */
  onError: (err: string, refused?: boolean) => void;
  onAgentTaskStart?: (e: AgentTaskEvent) => void;
  onAgentTaskDone?: (e: AgentTaskEvent) => void;
  onAgentTaskError?: (e: AgentTaskEvent) => void;
  onAgentPlanStart?: (taskCount: number) => void;
  /** The mission report was assembled — the step is already complete. */
  onAgentAggregateDone?: (taskCount: number) => void;
}

/** The `#` sub-workspace a conversation is pinned to, or `null` when it uses
 * the whole workspace. A reopened conversation has no other way to learn its
 * own folder — the composer's choice is per-window state.
 */
export async function getSessionSubWorkspace(
  sessionId: string,
): Promise<string | null> {
  return invoke("get_session_sub_workspace", { sessionId });
}

/**
 * The `+agent` roles embedded into a conversation (the snapshot its first send
 * froze), empty when it embedded none. The transcript states them above the
 * thinking card; a reopened conversation has no other way to learn them.
 */
export async function getSessionEmbeddedRoles(
  sessionId: string,
): Promise<EmbeddedRole[]> {
  return invoke("get_session_embedded_roles", { sessionId });
}

export async function chatCompletion(
  messages: {
    role: Message["role"];
    content: MessageContent;
    reasoning_content?: string;
    /** Skills loaded earlier in the session (assistant messages only). */
    loaded_skills?: string[];
  }[],
  skillIds: string[],
  sessionId: string,
  modelOverride: string | undefined,
  callbacks: StreamCallbacks,
  useAgents?: boolean,
  /**
   * Automatic planning pass (selection + task plan) before the answer. Separate
   * from `useAgents`: off means the main agent delegates with `call_subagent`
   * on its own instead of every turn running a mission first.
   */
  autoPlan?: boolean,
  /**
   * Composer `+agent` selections for a session's FIRST turn. The backend
   * snapshots their system prompts into `session_meta.embedded_roles`; later
   * turns pass nothing and read the snapshot instead.
   */
  embeddedAgentIds?: string[],
  /**
   * Set to the minted turn id when provided. The multi-session handoff needs
   * the id BEFORE `chatCompletion` resolves: switching away must publish it
   * into the background driver so the running turn can be re-attached later.
   */
  turnIdHolder?: { current: string | null },
  /**
   * The caller owns the transcript (a background driver does): the typing
   * cadence is skipped, because a turn nobody watches must not spend its
   * humanising timers on characters no live bubble shows. Everything else
   * stays wired — `done` / `error` are what close this handle.
   */
  headless?: boolean,
  /**
   * The stored row this turn's context ends at: the user message that was just
   * written. Passing it means the backend reads the conversation from the
   * database instead of receiving it here (`messages` is then ignored), which
   * is what a long conversation needs — sending a few thousand rows over the
   * IPC on every turn is the cost this removes.
   */
  contextRowId?: number,
  /**
   * Composer `#` sub-workspace for a session's FIRST turn: the folder this
   * conversation's file tools are confined to. The backend freezes it into
   * `session_meta.sub_workspace` by first write; later turns pass nothing and
   * the stored folder confines them instead. Last parameter on purpose — the
   * positional callers above keep their argument order.
   */
  subWorkspace?: string,
  /**
   * The turn was dictated in the voice capsule (`sendMessage(..., { voiceUser:
   * true })`). The backend applies the humanization layer by default for it
   * and asks the model for a short, speakable reply. Same rule as
   * `subWorkspace`: appended last so positional callers keep their order.
   */
  voiceInput?: boolean,
): Promise<TurnHandle> {
  const unlisteners: UnlistenFn[] = [];

  // One id for this turn: the backend echoes it on every `chat-*` payload, so
  // a turn that is still winding down after Stop (a foreground tool returning,
  // a sub-agent tearing down) can no longer drive *this* turn's transcript.
  // A caller may pre-fill the holder with an id it already published: the
  // background resume arms its driver BEFORE the request fires, and the driver
  // keys on exactly this id, so minting another one here would orphan it.
  const turnId = turnIdHolder?.current ?? newTurnId();
  if (turnIdHolder) turnIdHolder.current = turnId;
  /** Only a payload carrying our own id belongs to this turn. */
  const mine = (payload: { turn_id?: string } | null | undefined) =>
    payload?.turn_id === turnId;

  const cleanup = () => {
    unlisteners.forEach((fn) => fn());
    unlisteners.length = 0;
    // A turn that closes here is over: whatever the pacer still holds must not
    // reach the transcript after the row was saved. `finish` flushes first, so
    // this normally finds an empty buffer; the Stop path is the one that
    // really drops text, and dropping is what Stop means.
    pacer?.discard();
  };

  // Human typing rhythm — the second half of the one "Humanization" switch
  // (`voice.enabled`, Settings → System). The provider hands the whole reply
  // over in one burst and a burst is what a machine does; the pacer releases it
  // in small jittered chunks with a hesitation behind the full stop. Reasoning
  // tokens stay unpaced — that block renders as thinking, not as speech.
  const pacer = !headless && isPacingEnabled() ? new TokenPacer(callbacks.onToken) : null;

  // `chat_completion` can both emit `chat-error` and reject the invoke promise
  // (the same failure travels through both paths). Callbacks must run once per
  // turn — a doubled `onError` would persist the partial assistant row twice.
  let settled = false;
  const finish = (error?: string, refused?: boolean) => {
    if (settled) return;
    settled = true;
    if (error !== undefined) {
      // A failure must not wait for the cadence: the next attempt and the
      // persisted row both need the received text *now*.
      pacer?.flush();
      callbacks.onError(error, refused);
      cleanup();
      return;
    }
    // A normal completion still has a tail in the buffer — a provider hands
    // over 400 characters in half a second, and no human cadence shows that
    // fast. `drain` reveals the rest at an accelerated, bounded rate and calls
    // `onDone` when the last character is on screen, so `onDone` still sees the
    // whole reply (it persists the accumulator) and the transcript never gets
    // the second half pasted in one block. Stop during that window drops the
    // rest exactly like a stop mid-stream.
    const done = () => {
      callbacks.onDone();
      cleanup();
    };
    if (pacer) {
      pacer.drain(done);
    } else {
      done();
    }
  };

  const unToken = await listen<{ turn_id?: string; text: string }>(
    "chat-token",
    (e) => {
      if (!mine(e.payload)) return;
      if (pacer) pacer.push(e.payload.text);
      else callbacks.onToken(e.payload.text);
    },
  );
  const unReasoning = await listen<{ turn_id?: string; text: string }>(
    "chat-reasoning-token",
    (e) => {
      if (!mine(e.payload)) return;
      callbacks.onReasoningToken?.(e.payload.text);
    },
  );
  const unRetry = await listen<{
    turn_id?: string;
    content: string;
    reasoning: string;
  }>("chat-retry", (e) => {
    if (!mine(e.payload)) return;
    // Release the buffered tokens of the dead attempt first: `onRetry` drops
    // the attempt's exact tail from the accumulator, and a character still
    // sitting in the pacer would make that suffix miss — the retry's text
    // would then be appended after a fragment of the failed one.
    pacer?.flush();
    callbacks.onRetry?.(e.payload);
  });
  const unDone = await listen<{ turn_id?: string }>("chat-done", (e) => {
    if (!mine(e.payload)) return;
    finish();
  });
  const unError = await listen<{ turn_id?: string; error: string }>(
    "chat-error",
    (e) => {
      if (!mine(e.payload)) return;
      finish(e.payload.error || "the turn failed");
    },
  );
  const unTaskStart = await listen<AgentTaskEvent>("agent-task-start", (e) => {
    callbacks.onAgentTaskStart?.(e.payload);
  });
  const unTaskDone = await listen<AgentTaskEvent>("agent-task-done", (e) => {
    callbacks.onAgentTaskDone?.(e.payload);
  });
  const unTaskError = await listen<AgentTaskEvent>("agent-task-error", (e) => {
    callbacks.onAgentTaskError?.(e.payload);
  });
  const unPlanStart = await listen<{ task_count: number }>(
    "agent-plan-start",
    (e) => {
      callbacks.onAgentPlanStart?.(e.payload.task_count);
    },
  );
  const unAggDone = await listen<{ task_count: number }>(
    "agent-aggregate-done",
    (e) => {
      callbacks.onAgentAggregateDone?.(e.payload?.task_count ?? 0);
    },
  );

  unlisteners.push(
    unToken,
    unReasoning,
    unRetry,
    unDone,
    unError,
    unTaskStart,
    unTaskDone,
    unTaskError,
    unPlanStart,
    unAggDone,
  );

  // The start is its own answer now: the turn runs detached on the backend, so
  // this resolves as soon as the turn is published (or refused) and every
  // `chat-*` event carries `turnId`. Awaiting it here is what makes "did it
  // start?" a fact the caller can act on instead of something to infer from a
  // transcript that stayed empty.
  let started: StartOutcome | null = null;
  try {
    started = await invoke<StartOutcome>("chat_completion", {
      messages: messages.map((m) => ({
        role: m.role,
        content: m.content,
        reasoning_content: m.reasoning_content,
        loaded_skills: m.loaded_skills,
      })),
      skillIds,
      sessionId,
      modelOverride,
      useAgents: useAgents ?? false,
      autoPlan: autoPlan ?? true,
      embeddedAgentIds: embeddedAgentIds ?? [],
      subWorkspace: subWorkspace ?? null,
      turnId,
      contextRowId: contextRowId ?? null,
      voiceInput: voiceInput === true,
    });
  } catch (err) {
    finish(String(err));
  }
  if (started) {
    callbacks.onStart?.(started);
    // Every slot taken: nothing ran and nothing was superseded, so this is the
    // same sentence a rejected invoke used to carry — reported on the error
    // path, flagged so a caller that retries can tell it from a reply that
    // died mid-stream.
    if (started.kind === "admission") finish(started.message, true);
  }

  // Mark the turn closed before removing listeners: a late invoke rejection
  // after Stop must not run the error path (and persist a second partial row).
  const handle = (() => {
    settled = true;
    cleanup();
  }) as TurnHandle;
  // Settles the foreground from outside the event stream: the reconcile sweep
  // calls it when the backend has no turn with this id any more, because in
  // that case `chat-done` / `chat-error` is never going to arrive.
  handle.abandon = (err: string) => finish(err);
  return handle;
}

/**
 * Stop the session's running turn.
 *
 * Resolves `false` when the backend had no turn published for that session:
 * the caller must then drop its own bookkeeping (a badge whose turn is already
 * gone) instead of waiting for a terminal event that can never arrive.
 */
export async function stopChatCompletion(sessionId: string): Promise<boolean> {
  return invoke("stop_chat_completion", { sessionId });
}

/**
 * The graceful half of Stop: end the session's turn at its next request
 * boundary with a progress summary (plan / done / not done) instead of tearing
 * it down where it stands.
 *
 * Resolves `true` when the turn will end that way. `false` means there is no
 * turn to stop, or it is already being cancelled — the caller must then settle
 * the turn the way a plain Stop does, because no summary can arrive.
 */
export async function requestTurnStopSummary(
  sessionId: string,
): Promise<boolean> {
  return invoke("request_turn_stop_summary", { sessionId });
}

/**
 * Push a message into the assistant turn that is currently running.
 *
 * Returns `accepted: false` when no turn is running for this session — the
 * caller must then send the text as a normal next-turn message, because a turn
 * that already made its last request will never read the queue.
 */
export async function injectUserMessage(
  sessionId: string,
  id: string,
  text: string,
): Promise<{ accepted: boolean }> {
  return invoke("inject_user_message", { sessionId, id, text });
}

/**
 * Fresh id for one chat turn.
 *
 * The backend echoes it on every `chat-*` event and the frontend drops any
 * payload carrying a different id: a turn the user stopped can keep emitting
 * for seconds while its tools and sub-agents unwind, and without this it ended
 * the turn that had replaced it (empty reply, dead transcript).
 */
export function newTurnId(): string {
  const uuid = globalThis.crypto?.randomUUID?.();
  if (uuid) return uuid;
  // Uniqueness, not cryptographic strength, is what matters here.
  return `turn-${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
}

/**
 * Handle for one foreground turn.
 *
 * Callable exactly like the old unlisten cleanup: it marks the turn closed and
 * drops the listeners, so a late event or invoke rejection cannot settle it a
 * second time. `abandon` is for the case the caller is stuck in — the backend
 * no longer owns the turn, so no terminal event will ever arrive, and the
 * foreground has to settle its own state instead of waiting forever.
 */
export type TurnHandle = (() => void) & {
  /** Settle the turn locally as failed. No-op once it already settled. */
  abandon: (err: string) => void;
};

/**
 * The backend's answer to "did this turn start?" — `chat_completion` resolves
 * with it in milliseconds instead of staying pending for the whole turn.
 *
 * Two shapes only, because the question has two useful answers: the turn is
 * running (and this is its id), or every concurrency slot was taken, so
 * nothing ran and nothing was superseded — the caller waits and tries again.
 * A permanent refusal (a broken configuration) is still a rejected invoke.
 */
export type StartOutcome =
  | { kind: "started"; turn_id: string }
  | { kind: "admission"; running: number; limit: number; message: string };

/** One running turn of this window — the History panel's "running" badge. */
export interface ActiveTurnInfo {
  session_id: string;
  turn_id: string;
  model: string;
  /** Thinking depth the turn runs with (frozen at its start); absent =
   *  provider default. */
  reasoning_effort?: string | null;
  started_at_ms: number;
  phase: string;
}

/** Live snapshot of a running turn, used to re-attach after a session switch. */
export interface TurnSnapshot {
  session_id: string;
  turn_id: string;
  model: string;
  /** Thinking depth the turn runs with (frozen at its start); absent =
   *  provider default. */
  reasoning_effort?: string | null;
  started_at_ms: number;
  /** The user pressed Stop and chose "summarize, then stop": this turn is
   *  ending with a progress summary instead of being torn down, so the composer
   *  restores that button state when the conversation comes back. */
  stop_summary_requested?: boolean;
  phase: string;
  content: string;
  reasoning: string;
  /** Settled tool rows in the same `ToolCallEntry` shape the transcript uses. */
  tool_calls: Array<{
    task_id: string;
    agent_name: string;
    kind?: "tool";
    description: string;
    status: "done" | "error";
    summary: string;
    /** Failure line, measured when the call settled. */
    error?: string;
    /** Result metrics, so a re-attached row shows them like a live one. */
    outcome?: ToolCallOutcome;
  }>;
  injections: Array<{
    id: string;
    text: string;
    created_at_ms: number;
    kind?: string | null;
  }>;
  usage: {
    prompt_tokens: number;
    completion_tokens: number;
    cached_tokens: number;
    requests: number;
    cache_reported: boolean;
  };
}

/** One file another conversation holds (or touched a moment ago). */
export interface FileTouchView {
  path: string;
  /** The `file_actions` verb that touched it — `read`, `write`, `patch`, … */
  action: string;
  at_ms: number;
  /** Held right now: the write guard is inside this path. */
  in_flight: boolean;
}

export async function listActiveTurns(): Promise<ActiveTurnInfo[]> {
  return invoke("list_active_turns");
}

/**
 * What one conversation of this workspace is doing right now.
 *
 * Observable facts only — the running turn, the paths it holds or touched, and
 * its background / timer / todo load. Another session's messages are never
 * part of this: a peer is visible through the shared workspace, not by reading
 * its transcript.
 */
export interface SessionActivityView {
  session_id: string;
  title: string;
  running: boolean;
  phase?: string | null;
  model?: string | null;
  started_at_ms?: number | null;
  editing: FileTouchView[];
  recent_files: FileTouchView[];
  background_tasks: number;
  pending_timers: number;
  todo_completed: number;
  todo_total: number;
  updated_at_ms: number;
}

/**
 * Every conversation with recent activity, running ones first. `viewer` is
 * this window's session id, so the caller can mark "you" instead of showing a
 * session its own badge.
 */
export async function listSessionActivity(
  viewer?: string,
): Promise<SessionActivityView[]> {
  return invoke("list_session_activity", { viewer });
}

export async function getTurnSnapshot(
  sessionId: string,
): Promise<TurnSnapshot | null> {
  return invoke("get_turn_snapshot", { sessionId });
}

// ─── Evolution maintenance (the empty-state "nap face") ─────────────────────

/**
 * Probe an endpoint for a hidden system prompt / tool list.
 *
 * Sends one `hello` request with no system message and no tools, `max_tokens:
 * 1`, and reads the reported `prompt_tokens`. When the count deviates (or
 * `includeDump` is set) a second request asks the model to repeat, verbatim,
 * the instructions it received and to name every tool it can call — both
 * requests declare zero tools, so a non-empty list is injected.
 *
 * The settings panel passes the values currently in its form, so unsaved
 * fields can be checked; omitting them falls back to the saved config.
 */
export async function runInjectionProbe(endpoint?: {
  apiBaseUrl?: string;
  apiKey?: string;
  model?: string;
  customHeaders?: RequestHeader[];
  includeDump?: boolean;
}): Promise<InjectionProbe> {
  return invoke("run_injection_probe", {
    apiBaseUrl: endpoint?.apiBaseUrl ?? null,
    apiKey: endpoint?.apiKey ?? null,
    model: endpoint?.model ?? null,
    customHeaders: endpoint?.customHeaders ?? null,
    includeDump: endpoint?.includeDump ?? false,
  });
}

/**
 * Per-request injection accounting of one conversation: the last `limit`
 * requests with their user-character counts, local estimates and the residual
 * between the provider's reported prompt-token growth and the estimate.
 */
export async function getUserInjectionReport(
  sessionId: string,
  options?: { limit?: number; threshold?: number },
): Promise<UserInjectionReport> {
  return invoke("get_user_injection_report", {
    sessionId,
    limit: options?.limit ?? null,
    threshold: options?.threshold ?? null,
  });
}
