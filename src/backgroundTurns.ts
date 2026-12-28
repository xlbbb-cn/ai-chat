/**
 * Background turn driver: the frontend mirror of the backend `LlmTurn` base.
 *
 * When the user opens a new chat (or switches history) while a reply is still
 * streaming, the foreground turn machinery hands the running turn to a driver
 * here. The driver keeps listening to that turn's events, accumulates the
 * transcript, and persists the assistant row when the turn settles — exactly
 * like the foreground would — so a background conversation never loses its
 * reply. When the user switches back, the driver's live transcript is shown
 * and can be stopped or injected into; once it settles, the foreground takes
 * over the session again.
 *
 * Ownership rule: a session is owned by EITHER the foreground machinery OR a
 * driver, never both. The global App listeners skip any session that has a
 * driver (see `hasDriver`), and the driver only processes its own session's
 * events. Handoff subscribes the driver unarmed, then arms it and tears down
 * the foreground listeners in one synchronous step, so no event is lost or
 * double-processed across the boundary.
 */
import { listen, UnlistenFn } from "@tauri-apps/api/event";
import {
  injectUserMessage,
  saveHistory,
  stopChatCompletion,
} from "./api";
import type { TurnSnapshot } from "./api";
import type {
  BackgroundTaskState,
  ChatInjection,
  ConfirmRequest,
  Message,
  ToolCallEntry,
  TurnUsageMeta,
} from "./types";
import { stripControlMarkers, stripTrailingControlMarkers } from "./turnMarkers";
import { isActiveStatus, settleInFlight } from "./toolKinds";
import { notifyTitle } from "./turnSettle";
import { confirmCard } from "./notifyGate";
import type { GateCard } from "./notifyGate";

/**
 * Longest gap between two transcript notifications of one driver.
 *
 * A background turn deliberately bypasses the foreground's `TokenPacer` (it
 * streams at provider speed — see `pacing.ts`), so a fast endpoint hands it
 * hundreds of patches a second and every patch used to notify the App, which
 * re-rendered the whole window. Three conversations streaming at once meant
 * hundreds of full renders per second and typing in the composer stalled behind
 * them. ~30 notifications a second still reads as live text.
 */
const EMIT_INTERVAL_MS = 33;

export interface TurnStats {
  started_at: number;
  prompt: number;
  completion: number;
  total: number;
  cached: number;
  cache_reported: boolean;
  /** Thinking phase summed over the rounds this driver watched. */
  reasoning_ms: number;
  /** True once any of those rounds reported a thinking phase. */
  reasoning_reported: boolean;
}

/** Everything the foreground captured at the handoff instant. */
export interface TurnSeed {
  sessionId: string;
  turnId: string;
  assistantId: string;
  messages: Message[];
  content: string;
  reasoning: string;
  toolCalls: ToolCallEntry[];
  injections: ChatInjection[];
  pendingInjections: ChatInjection[];
  stats: TurnStats | null;
}

/** App-provided hooks; the driver stays free of React and global state. */
export interface DriverHost {
  translate: (key: string, vars?: Record<string, unknown>) => string;
  /** The conversation is passed along: the desktop card records whose turn it
   *  reports, and clicking it opens that conversation — the driver's own is
   *  never the one on screen. */
  notifySettled: (sessionId: string, ok: boolean, body: string) => void;
  /** `card` carries the gate the card answers and its buttons, when the ask
   *  has any (see `notifyGate.ts`). */
  notifyBlocked: (
    sessionId: string,
    title: string,
    body: string,
    kind: string,
    card?: GateCard,
  ) => void;
  /** Undelivered injections become the session's next user turn. */
  onUndelivered: (sessionId: string, items: { text: string }[]) => void;
  /** A risky command awaiting the user (badge + dialog when visible). */
  onConfirm: (sessionId: string, payload: ConfirmRequest | null) => void;
}

type TranscriptListener = (messages: Message[]) => void;

export class BackgroundTurnDriver {
  readonly sessionId: string;
  readonly turnId: string;

  private host: DriverHost;
  private armed = false;
  private settled = false;
  private stopping = false;

  private assistantId = "";
  private messages: Message[] = [];
  private content = "";
  private reasoning = "";
  private toolCalls: ToolCallEntry[] = [];
  private injections: ChatInjection[] = [];
  private pendingInjections: ChatInjection[] = [];
  private stats: TurnStats | null = null;
  private hasRunningTool = false;
  /** `request_id → call_id` of this turn's open approvals: `confirm-closed`
   *  carries only the request, and the row that stops saying "waiting" is found
   *  through this map. */
  private confirmCallIds = new Map<string, string>();
  /** A terminal event that arrived before `arm` — kept, never dropped. */
  private pendingTerminal: { status: "done" | "error" | "stopped"; err?: string } | null = null;
  /** When this driver last consumed an event of its turn (0 = never). */
  private lastEventAt = 0;
  /** Pending coalesced transcript notification (see `EMIT_INTERVAL_MS`). */
  private emitTimer: number | null = null;

  private unlisteners: UnlistenFn[] = [];
  private transcriptListeners = new Set<TranscriptListener>();
  private settledListeners = new Set<(messages: Message[]) => void>();

  constructor(host: DriverHost, sessionId: string, turnId: string) {
    this.host = host;
    this.sessionId = sessionId;
    this.turnId = turnId;
  }

  /**
   * Re-attach to a turn that kept running through a webview reload: rebuild the
   * live assistant row from the backend snapshot plus the persisted messages,
   * subscribe unarmed, then arm in one step. The caller only wires up its own
   * transcript/settled callbacks — the snapshot → transcript mapping lives
   * here, next to the driver that consumes it.
   */
  static async attach(
    host: DriverHost,
    sessionId: string,
    snapshot: TurnSnapshot,
    persisted: Message[],
  ): Promise<BackgroundTurnDriver> {
    const assistantId = crypto.randomUUID();
    const toolCalls: ToolCallEntry[] = snapshot.tool_calls.map((tc) => ({
      task_id: tc.task_id,
      agent_name: host.translate("app.agents.tool"),
      ...(tc.kind ? { kind: tc.kind } : { kind: "tool" as const }),
      description: tc.description,
      status: tc.status,
      summary: tc.summary,
      // A re-attached row must not lose what it measured: the snapshot carries
      // the same outcome the live `tool-call` event did.
      ...(tc.error ? { error: tc.error } : {}),
      ...(tc.outcome ? { outcome: tc.outcome } : {}),
      started_at: snapshot.started_at_ms,
    }));
    const injections: ChatInjection[] = snapshot.injections.map((item) => ({
      id: item.id,
      text: item.text,
      created_at_ms: item.created_at_ms,
      ...(item.kind === "background_result"
        ? { kind: "background_result" as const }
        : item.kind === "peer_message"
          ? { kind: "peer_message" as const }
          : {}),
    }));
    const assistantRow: Message = {
      id: assistantId,
      role: "assistant",
      content: snapshot.content,
      streaming: true,
      ...(snapshot.reasoning ? { reasoning_content: snapshot.reasoning } : {}),
      ...(toolCalls.length ? { tool_calls: toolCalls } : {}),
      ...(injections.length ? { injections } : {}),
    };
    const driver = new BackgroundTurnDriver(host, sessionId, snapshot.turn_id);
    await driver.subscribe();
    driver.arm({
      sessionId,
      turnId: snapshot.turn_id,
      assistantId,
      messages: [...persisted, assistantRow],
      content: snapshot.content,
      reasoning: snapshot.reasoning,
      toolCalls,
      injections,
      pendingInjections: [],
      stats: {
        started_at: snapshot.started_at_ms,
        prompt: snapshot.usage.prompt_tokens,
        completion: snapshot.usage.completion_tokens,
        total: snapshot.usage.prompt_tokens + snapshot.usage.completion_tokens,
        cached: snapshot.usage.cached_tokens,
        cache_reported: snapshot.usage.cache_reported,
        // The driver measures the rounds it sees; anything the foreground
        // watched before the handoff is not in the snapshot, so this starts
        // empty rather than claiming a number it cannot know.
        reasoning_ms: 0,
        reasoning_reported: false,
      },
    });
    return driver;
  }

  // ── Lifecycle ─────────────────────────────────────────────────────────────

  /** Register the event listeners (unarmed: they ignore everything until arm). */
  async subscribe(): Promise<void> {
    const mine = (payload: { turn_id?: string } | null | undefined) =>
      payload?.turn_id === this.turnId;
    const forSession = (payload: { session_id?: string | null }) =>
      !payload.session_id || payload.session_id === this.sessionId;
    // Every consumed event stamps `lastEventAt`: a driver that hears nothing
    // for a while may still be waiting on a tool, and only the reconcile sweep
    // (which knows the backend's authoritative list) may settle it.
    const guard = () => {
      if (!this.armed || this.settled) return false;
      this.lastEventAt = Date.now();
      return true;
    };

    const un = await Promise.all([
      listen<{ turn_id?: string; text: string }>("chat-token", (e) => {
        if (!guard() || !mine(e.payload)) return;
        this.onToken(e.payload.text);
      }),
      listen<{ turn_id?: string; text: string }>("chat-reasoning-token", (e) => {
        if (!guard() || !mine(e.payload)) return;
        this.reasoning += e.payload.text;
        this.patchAssistant({ reasoning_content: this.reasoning });
      }),
      listen<{ turn_id?: string; content: string; reasoning: string }>("chat-retry", (e) => {
        if (!guard() || !mine(e.payload)) return;
        this.onRetry(e.payload.content, e.payload.reasoning);
      }),
      listen<{ turn_id?: string }>("chat-done", (e) => {
        if (!mine(e.payload) || this.settled) return;
        // Between `subscribe()` and `arm()` the driver is deliberately deaf to
        // tokens, but a terminal event is not a token: dropping it left the
        // driver waiting for an end that had already happened (a Stop button
        // that cancelled nothing, and no output ever again). Keep it and let
        // `arm` replay it.
        if (!this.armed) {
          this.pendingTerminal = { status: this.stopping ? "stopped" : "done" };
          return;
        }
        this.settle(this.stopping ? "stopped" : "done");
      }),
      listen<{ turn_id?: string; error: string }>("chat-error", (e) => {
        if (!mine(e.payload) || this.settled) return;
        const err = e.payload.error || "the turn failed";
        if (!this.armed) {
          this.pendingTerminal = { status: "error", err };
          return;
        }
        this.settle("error", err);
      }),
      listen<{
        prompt_tokens: number;
        completion_tokens: number;
        total_tokens?: number;
        cached_tokens?: number;
        reasoning_ms?: number;
        session_id?: string | null;
      }>("chat-usage", (e) => {
        if (!guard() || !forSession(e.payload)) return;
        if (!this.stats) return;
        this.stats.prompt += e.payload.prompt_tokens;
        this.stats.completion += e.payload.completion_tokens;
        this.stats.total +=
          e.payload.total_tokens ?? e.payload.prompt_tokens + e.payload.completion_tokens;
        if (e.payload.cached_tokens !== undefined) {
          this.stats.cached += e.payload.cached_tokens;
          this.stats.cache_reported = true;
        }
        if (e.payload.reasoning_ms !== undefined) {
          this.stats.reasoning_ms += e.payload.reasoning_ms;
          this.stats.reasoning_reported = true;
        }
      }),
      listen<{
        session_id?: string | null;
        call_id?: string | null;
        phase?: "queued" | "start" | "progress" | "done";
        ok?: boolean;
        tool?: string | null;
        action?: string | null;
        blocked?: boolean | null;
        blocked_reason?: string | null;
        text: string;
      }>("tool-call", (e) => {
        if (!guard() || !forSession(e.payload)) return;
        this.onToolCall(e.payload);
      }),
      listen<{ session_id?: string | null; skill_name: string; call_id?: string | null }>(
        "skill-loaded",
        (e) => {
          if (!guard() || !forSession(e.payload)) return;
          this.onSkillLoaded(e.payload.skill_name, e.payload.call_id ?? undefined);
        }
      ),
      listen<{ items: ChatInjection[]; session_id?: string }>("chat-injected", (e) => {
        if (!guard() || !forSession(e.payload)) return;
        this.onInjected(e.payload.items ?? []);
      }),
      // A `run_in_background` row of this turn. The App's own listener paints
      // the visible copy while the user watches this session; this one keeps
      // the driver's transcript in step, so switching back to a turn that is
      // still running shows the work it started instead of forgetting it.
      listen<BackgroundTaskState>("background-task-state", (e) => {
        if (!guard() || !forSession(e.payload)) return;
        this.onBackgroundTask(e.payload);
      }),
      // Sub-agent mission rows: terminal states + activity. Token streams are
      // appended to the row summary (capped) so a background mission still
      // shows progress without the foreground's 400 ms buffer machinery.
      listen<{ session_id?: string | null; task_id: string; agent_id?: string; agent_name?: string; description?: string }>(
        "agent-task-start",
        (e) => {
          if (!guard() || !forSession(e.payload)) return;
          this.upsertAgentRow(e.payload.task_id, {
            agent_name: e.payload.agent_name || e.payload.agent_id || "agent",
            description: e.payload.description || e.payload.task_id,
            status: "running",
          });
        }
      ),
      listen<{ session_id?: string | null; task_id: string; status?: string }>(
        "agent-task-done",
        (e) => {
          if (!guard() || !forSession(e.payload)) return;
          this.upsertAgentRow(e.payload.task_id, {
            status: e.payload.status === "stopped" ? "skipped" : "done",
          });
        }
      ),
      listen<{ session_id?: string | null; task_id: string; error?: string }>(
        "agent-task-error",
        (e) => {
          if (!guard() || !forSession(e.payload)) return;
          this.upsertAgentRow(e.payload.task_id, { status: "error", error: e.payload.error });
        }
      ),
      listen<{ session_id?: string | null; task_id: string }>(
        "agent-task-skipped",
        (e) => {
          if (!guard() || !forSession(e.payload)) return;
          this.upsertAgentRow(e.payload.task_id, { status: "skipped" });
        }
      ),
      listen<{ session_id?: string | null; task_id: string; phase?: string; tool?: string; detail?: string; text?: string }>(
        "agent-task-tool",
        (e) => {
          if (!guard() || !forSession(e.payload)) return;
          const label = [e.payload.tool, e.payload.detail].filter(Boolean).join(" · ").trim();
          const activity = (e.payload.text || label).trim().slice(0, 200);
          if (activity) this.upsertAgentRow(e.payload.task_id, { activity });
        }
      ),
      listen<{ session_id?: string | null; task_id: string; token?: string }>(
        "agent-task-token",
        (e) => {
          if (!guard() || !forSession(e.payload)) return;
          if (!e.payload.token) return;
          this.appendAgentSummary(e.payload.task_id, e.payload.token);
        }
      ),
      listen<ConfirmRequest>("confirm-required", (e) => {
        if (!this.armed || this.settled) return;
        if (e.payload.session_id && e.payload.session_id !== this.sessionId) return;
        // The calling row is blocked on this card, not busy.
        const waitingCall = e.payload.call_id ?? undefined;
        if (waitingCall) {
          this.confirmCallIds.set(e.payload.request_id, waitingCall);
          this.markToolStatus(waitingCall, "waiting");
        }
        this.host.onConfirm(this.sessionId, e.payload);
        this.host.notifyBlocked(
          this.sessionId,
          this.host.translate("app.notify.confirmTitle"),
          e.payload.reason || e.payload.code.split("\n")[0] || "",
          "confirm",
          confirmCard(e.payload, {
            allow: this.host.translate("app.confirm.allow"),
            deny: this.host.translate("app.confirm.deny"),
          }),
        );
      }),
      listen<{ request_id: string }>("confirm-closed", (e) => {
        if (!this.armed || this.settled) return;
        const callId = this.confirmCallIds.get(e.payload.request_id);
        if (!callId) return;
        this.confirmCallIds.delete(e.payload.request_id);
        this.markToolStatus(callId, "running", "waiting");
      }),
    ]);
    this.unlisteners = un;
  }

  /** Seed the captured state and start processing. Synchronous: the caller
   *  tears down the foreground listeners in the same task. */
  arm(seed: TurnSeed): void {
    this.assistantId = seed.assistantId;
    this.messages = seed.messages;
    this.content = seed.content;
    this.reasoning = seed.reasoning;
    this.toolCalls = seed.toolCalls;
    this.injections = seed.injections;
    this.pendingInjections = seed.pendingInjections;
    this.stats = seed.stats;
    this.hasRunningTool = this.toolCalls.some(
      (tc) => isActiveStatus(tc.status) && tc.kind !== "agent" && tc.kind !== "planner"
    );
    // Arming is evidence of life: the snapshot was read a moment ago (attach)
    // or the request is about to fire (a background resume). Without this
    // stamp a driver that has not heard a token yet reports an infinite idle
    // gap, and the reconcile sweep settles it the instant it looks — for a
    // resume that is before the turn it is about to own exists in the registry.
    this.lastEventAt = Date.now();
    this.armed = true;
    this.emit();
    // Replay a terminal event that arrived before we were armed.
    const terminal = this.pendingTerminal;
    if (terminal) {
      this.pendingTerminal = null;
      this.settle(terminal.status, terminal.err);
    }
  }

  /**
   * Stop this turn — for the interface, at the click.
   *
   * The backend's cancel only raises a flag its turn loop polls at the next
   * boundary, and the boundary it can sit in is minutes wide: a provider
   * response to a large request, a foreground tool call. Waiting for the
   * terminal event therefore kept the Stop button, the composer and (through
   * the running entry) the History badge with its running clock alive for that
   * whole stretch, though the user had already ended the turn. So this settles
   * here and keeps the reply it accumulated, marked `stopped`. The backend's own
   * terminal row for this turn is keyed by `turn_id`, which the row stored here
   * already owns.
   */
  async stop(): Promise<void> {
    this.stopping = true;
    try {
      await stopChatCompletion(this.sessionId);
    } catch {
      // The click is the user's answer whatever the invoke says: settle below.
    }
    if (!this.settled) this.settle("stopped");
  }

  /** How long this driver has been without an event from its turn. */
  idleFor(): number {
    return this.lastEventAt === 0 ? Number.POSITIVE_INFINITY : Date.now() - this.lastEventAt;
  }

  /**
   * Settle a driver whose turn the backend no longer runs (the reconcile sweep
   * proved it): its terminal event can never arrive, so the reply is persisted
   * from what the driver accumulated instead of being lost with the badge.
   */
  settleExternally(status: "interrupted" | "error" = "interrupted", err?: string): void {
    if (this.settled) return;
    // A driver the user pressed Stop on is not an app-side loss. `stop` settles
    // on the click, so this is nearly unreachable — but if a sweep gets here
    // first, the verdict must not contradict the click.
    this.settle(this.stopping ? "stopped" : status, err);
  }

  /** Push a user message into the running turn (the composer's Enter path). */
  async inject(text: string): Promise<void> {
    const trimmed = text.trim();
    if (!trimmed || this.settled) return;
    const item: ChatInjection = {
      id: crypto.randomUUID(),
      text: trimmed,
      created_at_ms: Date.now(),
    };
    this.pendingInjections = [...this.pendingInjections, item];
    this.emit();
    try {
      const res = await injectUserMessage(this.sessionId, item.id, trimmed);
      if (!res.accepted) {
        this.pendingInjections = this.pendingInjections.filter((i) => i.id !== item.id);
        this.host.onUndelivered(this.sessionId, [{ text: trimmed }]);
        this.emit();
      }
    } catch {
      this.pendingInjections = this.pendingInjections.filter((i) => i.id !== item.id);
      this.host.onUndelivered(this.sessionId, [{ text: trimmed }]);
      this.emit();
    }
  }

  dispose(): void {
    this.settled = true;
    this.cancelEmit();
    this.unlisteners.forEach((fn) => fn());
    this.unlisteners = [];
    this.transcriptListeners.clear();
  }

  // ── Views ─────────────────────────────────────────────────────────────────

  getMessages(): Message[] {
    return this.messages;
  }

  getPendingInjections(): ChatInjection[] {
    return this.pendingInjections;
  }

  isSettled(): boolean {
    return this.settled;
  }

  onTranscript(cb: TranscriptListener): () => void {
    this.transcriptListeners.add(cb);
    return () => this.transcriptListeners.delete(cb);
  }

  onSettled(cb: (messages: Message[]) => void): () => void {
    this.settledListeners.add(cb);
    return () => this.settledListeners.delete(cb);
  }

  private emit(): void {
    // An immediate notification supersedes a queued one: listeners always get
    // the current transcript, so the timer has nothing left to say.
    this.cancelEmit();
    for (const cb of this.transcriptListeners) cb(this.messages);
  }

  /**
   * Notify listeners at most once per `EMIT_INTERVAL_MS`.
   *
   * The transcript is state on this object, not a rendering event, so dropping
   * the in-between notifications loses nothing: a listener attached later reads
   * `getMessages()`, and the one attached now gets the newest array when the
   * timer fires.
   */
  private emitSoon(): void {
    if (this.emitTimer !== null || this.transcriptListeners.size === 0) return;
    this.emitTimer = window.setTimeout(() => {
      this.emitTimer = null;
      if (this.settled) return;
      for (const cb of this.transcriptListeners) cb(this.messages);
    }, EMIT_INTERVAL_MS);
  }

  private cancelEmit(): void {
    if (this.emitTimer === null) return;
    window.clearTimeout(this.emitTimer);
    this.emitTimer = null;
  }

  // ── Transcript mutations ──────────────────────────────────────────────────

  private patchAssistant(patch: Partial<Message>): void {
    this.messages = this.messages.map((m) =>
      m.id === this.assistantId ? { ...m, ...patch } : m
    );
    this.emitSoon();
  }

  private setToolCalls(next: ToolCallEntry[]): void {
    // A row opened now is anchored at the body text this turn has accumulated
    // so far: that is where the transcript's flow slots its round
    // (`utils/turnFlow.ts`). Rows that already carry an anchor keep it.
    const anchor = this.content.length;
    const stamped = next.some((tc) => tc.text_at === undefined)
      ? next.map((tc) =>
          tc.text_at === undefined ? { ...tc, text_at: anchor } : tc
        )
      : next;
    this.toolCalls = stamped;
    // A background task is not the step the model is blocked on — it runs on
    // its own and reports back through an injection — so it must never make
    // the next token close its row.
    this.hasRunningTool = stamped.some(
      (tc) =>
        isActiveStatus(tc.status) &&
        tc.kind !== "agent" &&
        tc.kind !== "planner" &&
        !tc.background
    );
    this.patchAssistant({ tool_calls: stamped });
  }

  /**
   * Mark one row's state without disturbing the rest of it.
   *
   * `onlyFrom` is the guard the approval gate needs: a `done` for a refused
   * call can overtake `confirm-closed`, and reverting a settled row to running
   * would undo it.
   */
  private markToolStatus(
    callId: string,
    status: ToolCallEntry["status"],
    onlyFrom?: ToolCallEntry["status"],
  ): void {
    const target = this.toolCalls.find((tc) => tc.task_id === callId);
    if (!target || (onlyFrom && target.status !== onlyFrom)) return;
    this.setToolCalls(
      this.toolCalls.map((tc) => (tc.task_id === callId ? { ...tc, status } : tc))
    );
  }

  private onToken(token: string): void {
    this.content = stripTrailingControlMarkers(this.content + token);
    let toolCalls = this.toolCalls;
    if (this.hasRunningTool) {
      toolCalls = toolCalls.map((e) =>
        isActiveStatus(e.status) && e.kind !== "agent" && e.kind !== "planner" && !e.background
          ? settleInFlight(e, "done")
          : e
      );
      this.hasRunningTool = false;
      this.toolCalls = toolCalls;
    }
    this.messages = this.messages.map((m) =>
      m.id === this.assistantId
        ? { ...m, content: this.content, tool_calls: toolCalls }
        : m
    );
    this.emitSoon();
  }

  private onRetry(content: string, reasoning: string): void {
    const tail = stripControlMarkers(content);
    if (tail && this.content.endsWith(tail)) {
      this.content = this.content.slice(0, this.content.length - tail.length);
    }
    if (reasoning && this.reasoning.endsWith(reasoning)) {
      this.reasoning = this.reasoning.slice(0, this.reasoning.length - reasoning.length);
    }
    this.patchAssistant({ content: this.content, reasoning_content: this.reasoning });
  }

  private onToolCall(payload: {
    call_id?: string | null;
    phase?: "queued" | "start" | "progress" | "done";
    ok?: boolean;
    tool?: string | null;
    action?: string | null;
    blocked?: boolean | null;
    blocked_reason?: string | null;
    text: string;
  }): void {
    const text = payload.text ?? "";
    const firstLine = text.split("\n")[0];
    const labelMatch = firstLine.match(/^(.*?)\*(.+?)\*$/);
    let label: string;
    if (labelMatch) {
      const emoji = labelMatch[1].trim();
      label = emoji ? `${emoji} ${labelMatch[2]}` : labelMatch[2];
    } else {
      label = firstLine.replace(/[*]/g, "").trim();
    }
    const codeMatch = text.match(/```(?:\w+)?\n([\s\S]+?)\n```/);
    const detail = codeMatch ? codeMatch[1].trim() : undefined;
    const toolName = this.host.translate("app.agents.tool");
    const callId = payload.call_id ?? undefined;

    if (callId) {
      const existing = this.toolCalls.some((tc) => tc.task_id === callId);
      const tool = payload.tool ?? undefined;
      const action = payload.action ?? undefined;
      // A blocked call never ran: the reason replaces its metrics, and the
      // wording comes from the frontend (the backend sends a code).
      const blockedNote =
        payload.blocked === true
          ? this.host.translate(
              payload.blocked_reason === "budget"
                ? "toolGroup.blocked.budget"
                : "toolGroup.blocked.disabled",
            )
          : undefined;
      if (payload.phase === "done") {
        const status: ToolCallEntry["status"] =
          payload.blocked === true ? "blocked" : payload.ok === false ? "error" : "done";
        this.setToolCalls(
          existing
            ? this.toolCalls.map((tc) =>
                tc.task_id === callId
                  ? {
                      ...tc,
                      status,
                      tool: tool ?? tc.tool,
                      action: action ?? tc.action,
                      summary: blockedNote ?? tc.summary ?? detail,
                    }
                  : tc
              )
            : [
                ...this.toolCalls,
                {
                  task_id: callId,
                  agent_name: toolName,
                  kind: "tool" as const,
                  tool,
                  action,
                  description: label,
                  status,
                  summary: blockedNote ?? detail,
                },
              ]
        );
      } else if (payload.phase === "queued") {
        // The call exists but has not started: open its row so the round's
        // shape is visible, and say so instead of pretending it is running.
        this.setToolCalls(
          existing
            ? this.toolCalls.map((tc) =>
                tc.task_id === callId
                  ? {
                      ...tc,
                      tool: tool ?? tc.tool,
                      action: action ?? tc.action,
                      description: label || tc.description,
                    }
                  : tc
              )
            : [
                ...this.toolCalls,
                {
                  task_id: callId,
                  agent_name: toolName,
                  kind: "tool" as const,
                  tool,
                  action,
                  description: label,
                  status: "queued" as const,
                },
              ]
        );
      } else {
        // `start` and `progress` both mean "running now"; the clock starts at
        // `start`, not when the round opened the row.
        this.setToolCalls(
          existing
            ? this.toolCalls.map((tc) =>
                tc.task_id === callId
                  ? {
                      ...tc,
                      tool: tool ?? tc.tool,
                      action: action ?? tc.action,
                      description: label || tc.description,
                      summary: detail ?? tc.summary,
                      status: isActiveStatus(tc.status) ? ("running" as const) : tc.status,
                      started_at: tc.started_at ?? Date.now(),
                    }
                  : tc
              )
            : [
                ...this.toolCalls,
                {
                  task_id: callId,
                  agent_name: toolName,
                  kind: "tool" as const,
                  tool,
                  action,
                  description: label,
                  status: "running" as const,
                  summary: detail,
                  started_at: Date.now(),
                },
              ]
        );
      }
      return;
    }

    const entry: ToolCallEntry = {
      task_id: crypto.randomUUID(),
      agent_name: toolName,
      kind: "tool",
      description: label,
      status: "running",
      summary: detail,
    };
    this.setToolCalls([
      ...this.toolCalls.map((tc) =>
        isActiveStatus(tc.status) && tc.kind !== "agent" && tc.kind !== "planner"
          ? settleInFlight(tc, "done")
          : tc
      ),
      entry,
    ]);
  }

  private onSkillLoaded(skillName: string, callId?: string): void {
    if (!skillName) return;
    const description = this.host.translate("app.agents.loadingSkill", { name: skillName });
    const toolName = this.host.translate("app.agents.tool");
    if (callId) {
      const existing = this.toolCalls.some((tc) => tc.task_id === callId);
      this.setToolCalls(
        existing
          ? this.toolCalls.map((tc) =>
              tc.task_id === callId
                ? { ...tc, description, skill_name: skillName, status: "running" as const }
                : tc
            )
          : [
              ...this.toolCalls,
              { task_id: callId, agent_name: toolName, kind: "tool", description, status: "running", skill_name: skillName },
            ]
      );
      return;
    }
    this.setToolCalls([
      ...this.toolCalls.map((tc) =>
        isActiveStatus(tc.status) && tc.kind !== "agent" && tc.kind !== "planner"
          ? settleInFlight(tc, "done")
          : tc
      ),
      { task_id: crypto.randomUUID(), agent_name: toolName, kind: "tool", description, status: "running", skill_name: skillName },
    ]);
  }

  private onInjected(items: ChatInjection[]): void {
    if (items.length === 0) return;
    const delivered = new Set(items.map((i) => i.id));
    this.pendingInjections = this.pendingInjections.filter((i) => !delivered.has(i.id));
    this.injections = [...this.injections, ...items];
    this.messages = this.messages.map((m) =>
      m.id === this.assistantId
        ? { ...m, injections: [...(m.injections ?? []), ...items] }
        : m
    );
    this.emit();
  }

  /**
   * Upsert a `run_in_background` row, keyed by the `bg-…` task id like the
   * foreground's listener does, so a task keeps one row from start to finish.
   */
  private onBackgroundTask(task: BackgroundTaskState): void {
    if (!task?.id) return;
    const status: ToolCallEntry["status"] =
      task.status === "running"
        ? "running"
        : task.status === "failed"
          ? "error"
          : task.status === "cancelled"
            ? "cancelled"
            : "done";
    const entry: ToolCallEntry = {
      task_id: task.id,
      agent_name: this.host.translate("app.background.toolName"),
      kind: "tool",
      tool: task.tool,
      description: task.label,
      status,
      summary: task.preview,
      background: true,
    };
    const exists = this.toolCalls.some((tc) => tc.task_id === task.id);
    this.setToolCalls(
      exists
        ? this.toolCalls.map((tc) => (tc.task_id === task.id ? { ...tc, ...entry } : tc))
        : [...this.toolCalls, entry]
    );
  }

  private upsertAgentRow(taskId: string, patch: Partial<ToolCallEntry>): void {
    if (!taskId) return;
    const existing = this.toolCalls.some((tc) => tc.task_id === taskId);
    if (existing) {
      this.setToolCalls(
        this.toolCalls.map((tc) => (tc.task_id === taskId ? { ...tc, ...patch } : tc))
      );
    } else {
      this.setToolCalls([
        ...this.toolCalls,
        {
          task_id: taskId,
          agent_name: patch.agent_name || "agent",
          kind: "agent",
          description: patch.description || taskId,
          status: "running",
          ...patch,
        },
      ]);
    }
  }

  private appendAgentSummary(taskId: string, token: string): void {
    this.setToolCalls(
      this.toolCalls.map((tc) => {
        if (tc.task_id !== taskId || tc.kind !== "agent") return tc;
        const summary = ((tc.summary ?? "") + token).slice(-1200);
        return { ...tc, summary, thinking: undefined };
      })
    );
  }

  // ── Settlement ────────────────────────────────────────────────────────────

  private settleTurnStats(): TurnUsageMeta | undefined {
    const stats = this.stats;
    this.stats = null;
    if (!stats || stats.prompt + stats.completion <= 0) return undefined;
    const meta: TurnUsageMeta = {
      duration_ms: Math.max(0, Date.now() - stats.started_at),
      prompt_tokens: stats.prompt,
      completion_tokens: stats.completion,
      total_tokens: stats.total,
    };
    if (stats.cache_reported && stats.prompt > 0) {
      meta.cached_tokens = stats.cached;
      meta.hit_ratio = Math.min(1, Math.max(0, stats.cached / stats.prompt));
    }
    if (stats.reasoning_reported) {
      meta.reasoning_ms = stats.reasoning_ms;
    }
    return meta;
  }

  private settle(
    status: "done" | "error" | "stopped" | "interrupted",
    err?: string
  ): void {
    if (this.settled) return;
    this.settled = true;

    const turnUsage = this.settleTurnStats();
    const isError = status === "error";
    // An interrupted turn is neither the model failing nor the user pressing
    // Stop: it is the app losing the turn (a terminal event that never arrived,
    // a process that went away). It is its own word in the transcript, and it
    // still notifies — nothing else would tell the user the reply they left
    // running has stopped.
    const failed = isError || status === "interrupted";
    // The same rules as the foreground (`settleInFlight`): a stopped turn
    // cancels what it was doing, a step that never started stays skipped, and a
    // sub-agent torn down by Stop is not a failed sub-agent.
    const finalToolCalls = this.toolCalls.map((e) =>
      settleInFlight(e, isError ? "error" : status === "done" ? "done" : "cancelled")
    );
    this.content = stripControlMarkers(this.content);
    if (status === "stopped") {
      const suffix = "\n\n" + this.host.translate("app.generationStopped");
      if (!this.content.endsWith(this.host.translate("app.generationStopped"))) {
        this.content = this.content ? this.content + suffix : this.content;
      }
    }

    // A stopped turn notifies nothing — the user pressed Stop themselves.
    // Done / error settle with the desktop card, like the foreground does —
    // carrying this driver's session, so the click lands on this conversation
    // even though it is the one the user has left.
    if (status !== "stopped") {
      const notifyLine = notifyTitle(this.content);
      const detail = isError
        ? err ?? ""
        : status === "interrupted"
          ? err ?? this.host.translate("chat.interruptedNote")
          : notifyLine;
      // `detail` already *is* the line for each outcome: the error, the
      // interruption note, or the first line of the answer.
      this.host.notifySettled(this.sessionId, !failed, detail);
    }

    const deliveredInjections = this.injections;
    // Mirror the foreground: a completed turn always persists; a stopped or
    // failed one only when it produced something (content, reasoning or
    // settled tool rows) — an empty failure leaves no phantom row behind.
    const shouldPersist =
      status === "done" ||
      this.content.trim() ||
      this.reasoning.trim() ||
      finalToolCalls.length > 0;
    if (shouldPersist) {
      saveHistory(
        this.sessionId,
        "assistant",
        this.content,
        finalToolCalls.length > 0 ? JSON.stringify(finalToolCalls) : undefined,
        this.reasoning || undefined,
        undefined,
        deliveredInjections.length > 0 ? JSON.stringify(deliveredInjections) : undefined,
        isError ? err : undefined,
        // The row's status is the settle reason itself: `done` carries none, and
        // the other three are the distinct words the transcript renders.
        status === "done" ? undefined : status,
        turnUsage,
        // The backend stored this turn's row when it ended; this one replaces it.
        this.turnId
      )
        .then((dbId) => {
          this.messages = this.messages.map((m) =>
            m.id === this.assistantId ? { ...m, dbId } : m
          );
          this.emit();
        })
        .catch(console.error);
    }

    this.messages = this.messages
      .filter((m) => !m.id.startsWith("agent-progress-"))
      .map((m) =>
        m.id === this.assistantId
          ? {
              ...m,
              content: this.content,
              streaming: false,
              ...(isError ? { error: err, status: "error" as const } : {}),
              ...(status === "stopped" ? { status: "stopped" as const } : {}),
              ...(status === "interrupted" ? { status: "interrupted" as const } : {}),
              ...(finalToolCalls.length ? { tool_calls: finalToolCalls } : {}),
              ...(turnUsage ? { usage_meta: turnUsage } : {}),
            }
          : m
      );
    this.toolCalls = finalToolCalls;
    this.host.onConfirm(this.sessionId, null);

    // Whatever never reached a request is sent as the next user turn.
    if (this.pendingInjections.length > 0) {
      this.host.onUndelivered(
        this.sessionId,
        this.pendingInjections.map((i) => ({ text: i.text }))
      );
      this.pendingInjections = [];
    }

    this.unlisteners.forEach((fn) => fn());
    this.unlisteners = [];
    this.emit();
    for (const cb of this.settledListeners) cb(this.messages);
    this.transcriptListeners.clear();
    this.settledListeners.clear();
  }
}
