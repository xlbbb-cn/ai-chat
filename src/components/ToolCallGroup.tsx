/**
 * One tool round of the assistant flow: its calls, as a step of the activity
 * panel (PATCH v2.17; aligned with the demo `assistant-info.html` in PATCH
 * v2.18).
 *
 * The round's title row is its own fold control (PATCH v2.20; folded by
 * default in v2.25): the step rests collapsed to that one line (a settled
 * round states its count and total time, a running one its in-flight count),
 * every round starts folded — a call in flight included — and only the toggle
 * opens it. The panel head still folds the whole run.
 * Opened, the step shows its demo `.tool-rows`: the kind glyph in its own hue
 * on the left, the name plus its mono target, one muted detail line (what the
 * call did or why it broke, then the measured outcome), the status lamp at the
 * right edge. The row is still one click to the inspector, a running
 * background call still carries its cancel button, and a call with a preview
 * still expands its output in place.
 */
import type { ToolCallEntry } from "../types";
import { memo, useEffect, useState } from "react";
import { useI18n, type MessageKey, type TranslateVars } from "../i18n";
import { FontAwesomeIcon } from "../icons";
import { isActiveStatus, toolKind, toolKindLabelKey } from "../toolKinds";
import { formatBytes, formatDuration } from "../utils/format";
import { stripAnsi } from "../utils/ansi";
import { ActivityRail, type ActivityState } from "./ActivityRail";
import { AnsiText } from "./AnsiText";
import { AgentCallCard } from "./AgentCallCard";
import { StatusMark } from "./StatusMark";
import "./ToolCallGroup.css";

type Translate = (key: MessageKey, vars?: TranslateVars) => string;

interface Props {
  /**
   * The tool calls to render — the array, not the message carrying it.
   *
   * A streaming reply rewrites its message object on every flush. Handing that
   * object down made this card re-render with text it never reads, and defeated
   * the `memo` at the bottom of this file. This is the only field used here:
   * `groupToolRounds` memoises the round's array, so the row skips a
   * streamed-token render as long as the calls themselves did not change.
   */
  toolCalls?: ToolCallEntry[];
  /**
   * Fired when the reader expands this round. A transcript page draws rounds
   * from anchored stubs first; the caller uses this to fetch the row's full
   * call list (`loadRowToolCalls`) once per row on first expansion.
   */
  onOpen?: () => void;
  /** Stop a running background tool task (`run_in_background`). */
  onCancelBackground?: (taskId: string) => void;
  /**
   * Open one call in the inspector panel. Absent where the panel cannot be
   * reached (a card without an inspector), and then the rows stay plain text.
   */
  onInspect?: (entry: ToolCallEntry) => void;
  /** The call the inspector is showing, marked on its row. */
  inspectedCallId?: string | null;
  /** `agent_name → emoji` for the sub-agent call cards' avatars. */
  agentEmojis?: Record<string, string>;
  /** Open a sub-agent task's conversation in the agents panel ("对话"). */
  onOpenAgentChat?: (taskId: string) => void;
  /** Open the meeting room of a sub-agent task's mission bus ("会议室"). */
  onOpenAgentRoom?: (taskId: string, busId: string) => void;
}

/**
 * Leading mark: what kind of work this step was, as a glyph in its own hue.
 *
 * Nine kinds share six hues (a hue groups the family, the glyph names the
 * tool), so the colour is a scan aid and the glyph carries the precision. The
 * kind name in the row's first text slot repeats it in words — colour alone is
 * never the only carrier of meaning.
 */
function KindMark({ entry, t }: { entry: ToolCallEntry; t: Translate }) {
  const { kind, icon } = toolKind(entry.tool, entry.action, entry.kind);
  return (
    <span
      className={`tool-kind tool-kind--${kind}`}
      title={t(toolKindLabelKey(kind))}
      aria-hidden="true"
    >
      <FontAwesomeIcon icon={icon} />
    </span>
  );
}

/**
 * The row's `[name]` slot.
 *
 * An ordinary tool row is named by its kind: the backend leaves the raw tool
 * name in a reloaded snapshot's `agent_name` and the frontend used to write
 * "Tool" there, so the same row read differently before and after a reload.
 * A sub-agent / planner row keeps its own name (and its `#1` ordering).
 */
function RowLabel({ entry, t }: { entry: ToolCallEntry; t: Translate }) {
  if (entry.kind === "agent" || entry.kind === "planner") return <AgentLabel entry={entry} />;
  const { kind } = toolKind(entry.tool, entry.action, entry.kind);
  return <>{t(toolKindLabelKey(kind))}</>;
}

/**
 * A sub-agent row carries its appearance-order number (`#1`, `#2`, …) so the
 * tool group can be matched with the planner / mission panel without showing
 * the raw task id. Planner, selector, aggregator and plain tool rows have no
 * `agent_index` and render exactly as before.
 */
function AgentLabel({ entry }: { entry: ToolCallEntry }) {
  if (entry.agent_index == null) return <>{entry.agent_name}</>;
  return (
    <>
      <span className="tool-call-agent-index">#{entry.agent_index}</span>
      {" · "}
      {entry.agent_name}
    </>
  );
}

/**
 * What the call produced, as one muted line under the row:
 * `lines 40–80 · 0.8s`, `18 matches · 3 files`, `+42 −3`.
 *
 * Only what the backend measured is rendered — an absent field shows nothing
 * rather than a zero — and the wording stays here: the Rust side sends numbers,
 * never "40 行". A failure renders its error line instead of these, because a
 * count of the error message says nothing.
 */
function metricsFor(entry: ToolCallEntry, t: Translate): string {
  const outcome = entry.outcome;
  if (!outcome || entry.status === "error") return "";
  const parts: string[] = [];
  // A search's hit count is the interesting figure; the rows it came back as
  // would only repeat it.
  if (outcome.matches != null) {
    parts.push(
      t("toolGroup.metrics.matches", {
        count: outcome.matches,
        files: outcome.files ?? 0,
      }),
    );
  } else if (outcome.lines != null && (outcome.line_from == null || outcome.line_from <= 1)) {
    parts.push(t("toolGroup.metrics.lines", { count: outcome.lines }));
  } else if (
    outcome.line_from != null &&
    outcome.line_to != null &&
    outcome.line_to > outcome.line_from
  ) {
    parts.push(
      t("toolGroup.metrics.linesRange", { from: outcome.line_from, to: outcome.line_to }),
    );
  }
  if (outcome.added != null || outcome.removed != null) {
    parts.push(`+${outcome.added ?? 0} −${outcome.removed ?? 0}`);
  }
  // A size carries the shape of the result when there is no line count to do
  // it — a `write` reports the bytes it wrote, not its one-line reply.
  if (outcome.bytes != null && outcome.lines == null) {
    parts.push(formatBytes(outcome.bytes));
  }
  if (outcome.truncated) parts.push(t("toolGroup.metrics.truncated"));
  if (outcome.duration_ms > 0) parts.push(formatDuration(outcome.duration_ms));
  return parts.join(" · ");
}

/** Longest tail kept on one row, mirroring `LAST_LINE_CHARS` in `outcome.rs`. */
const LAST_LINE_CHARS = 200;

/** The last line of a multi-line text, clipped. */
function lastLineOf(text: string): string {
  const lines = text
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
  if (lines.length === 0) return "";
  let picked = lines[lines.length - 1];
  // A failed process ends with its `Exit code: N` trailer, and that code is
  // already a metric on this row — the line above says what broke.
  if (/^Exit code: [0-9]+$/.test(picked) && lines.length > 1) {
    picked = lines[lines.length - 2];
  }
  return picked.length > LAST_LINE_CHARS ? `${picked.slice(0, LAST_LINE_CHARS)}…` : picked;
}

/**
 * The one line of a result this row shows: its last line, not its head.
 *
 * `outcome.last_line` is measured in Rust. Rows persisted before that field
 * existed kept the whole result head in `summary`, so the tail is taken here
 * as well — an old transcript then reads exactly like a new one.
 */
function resultLine(entry: ToolCallEntry): string {
  // The line arrives with the terminal's own colour codes in it (`[33;1m…`);
  // a one-line preview has no room for a fill, so they are dropped here rather
  // than printed as text.
  const measured = stripAnsi(entry.outcome?.last_line ?? "").trim();
  if (measured) return measured;
  const summary = stripAnsi(entry.summary ?? "").trim();
  return summary ? lastLineOf(summary) : "";
}

function ToolCallGroupRow({
  toolCalls,
  onOpen,
  onCancelBackground,
  onInspect,
  inspectedCallId,
  agentEmojis,
  onOpenAgentChat,
  onOpenAgentRoom,
}: Props) {
  const { t } = useI18n();
  const entries = toolCalls ?? [];
  // One-second tick while anything runs: "waiting 12s" / "thinking · 320 chars"
  // must keep counting even when the backend sends no tokens for a minute.
  // Queued and waiting calls tick too: the elapsed time of a call stuck behind
  // its siblings (or behind an approval) is exactly what a reader watches.
  const hasRunning = entries.some((entry) => isActiveStatus(entry.status));
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!hasRunning) return;
    setNow(Date.now());
    const id = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, [hasRunning]);
  // The round's own disclosure (PATCH v2.20; folded by default in v2.25): every
  // round starts folded — a call in flight included — and only the title-row
  // toggle opens it. `.tool-rows` mounts only while open, so a folded round
  // renders its one title line and no row DOM.
  const [open, setOpen] = useState(false);
  if (entries.length === 0) return null;
  const runningEntry = entries.find((e) => isActiveStatus(e.status));
  const isRunning = runningEntry !== undefined;
  const doneCount = entries.filter((e) => e.status === "done").length;
  const activeCount = entries.filter((e) => isActiveStatus(e.status)).length;
  const waitingCount = entries.filter((e) => e.status === "waiting").length;
  const errorCount = entries.filter((e) => e.status === "error").length;
  const blockedCount = entries.filter((e) => e.status === "blocked").length;
  const cancelledCount = entries.filter((e) => e.status === "cancelled").length;
  const skippedCount = entries.filter((e) => e.status === "skipped").length;
  /** Sub-agent rows draw as cards (PATCH v2.21) and need a slightly wider gap. */
  const hasAgentCards = entries.some((entry) => entry.kind === "agent");
  /**
   * The call's live / result line.
   *
   * While a task runs, what is happening *now* wins: a live reasoning counter,
   * then the tool it is executing. Streamed output stays visible between rounds
   * (it accumulates), and a plain wait timer covers the gaps before the first
   * signal. A sub-agent often emits no content for a whole round — without the
   * live signals the row looks frozen while the model is actually working.
   */
  const detailFor = (entry: ToolCallEntry): string => {
    // An approval is a state of its own: the row is not working, it is stuck on
    // a decision, and saying so is the only way the row explains a silence.
    if (entry.status === "waiting") return t("toolGroup.state.waiting");
    if (entry.status === "running") {
      if (entry.thinking && entry.thinking.chars > 0) {
        return t("toolGroup.thinkingLive", {
          count: entry.thinking.chars,
          seconds: Math.max(0, Math.round((now - entry.thinking.started_at) / 1000)),
        });
      }
      const activity = stripAnsi(entry.activity ?? "").trim();
      if (activity) return activity;
    }
    // A finished failure states its reason first: what it attempted is already
    // on the name line, and the reason it broke is what a reader needs.
    const failure = stripAnsi(entry.error ?? "").trim();
    if (failure) return failure;
    // An ordinary tool row shows the last line of what the call returned — the
    // result is the model's context, and its head was never the point. A
    // sub-agent row keeps its accumulated output: that is its narration, not
    // a tool result.
    const text =
      entry.kind === "agent" ? stripAnsi(entry.summary ?? "").trim() : resultLine(entry);
    if (text) return text;
    if (entry.status === "running" && entry.started_at) {
      return t("toolGroup.waitingOutput", {
        seconds: Math.max(0, Math.round((now - entry.started_at) / 1000)),
      });
    }
    return stripAnsi(entry.activity ?? "").trim();
  };

  // The round's own figure for the title row (the demo's step time): the sum
  // of the calls' measured durations, once the round has settled. A running
  // round shows none — a round that never settled has no total to state.
  const roundMs = entries.reduce(
    (sum, e) => (isActiveStatus(e.status) ? sum : sum + (e.outcome?.duration_ms ?? 0)),
    0,
  );
  const roundSeconds = !isRunning && roundMs > 0 ? formatDuration(roundMs) : null;

  // Title row. A group with work in flight must say so — reporting "completed"
  // while a task is still working was half of the frozen-row bug. After that
  // failures dominate, then the two ways a call can end without failing
  // (refused, cancelled), then skipped steps (they explain a report smaller
  // than the plan).
  const titleLabel =
    activeCount > 0
      ? t("toolGroup.running", {
          active: activeCount,
          done: doneCount,
          count: entries.length,
        })
      : errorCount > 0
        ? t("toolGroup.completedWithErrors", { count: entries.length, done: doneCount, errors: errorCount })
        : blockedCount > 0
          ? t("toolGroup.completedWithBlocked", {
              count: entries.length,
              done: doneCount,
              blocked: blockedCount,
            })
          : cancelledCount > 0
            ? t("toolGroup.completedWithCancelled", {
                count: entries.length,
                done: doneCount,
                cancelled: cancelledCount,
              })
            : skippedCount > 0
              ? t("toolGroup.completedWithSkipped", {
                  count: entries.length,
                  done: doneCount,
                  skipped: skippedCount,
                })
              : t("toolGroup.completed", { count: doneCount });

  // A pending approval disappears inside "N in progress": the dialog may even
  // belong to another conversation (a background turn keeps its badge), so the
  // title says outright what the group is waiting on.
  const titleText =
    waitingCount > 0
      ? `${titleLabel} · ${t("toolGroup.waitingApproval", { count: waitingCount })}`
      : titleLabel;

  // The step's rail glyph: spinning while a call is working, the hollow ring
  // while the round only waits (an approval, a queued call), a red x if a call
  // broke, the cancelled ring-dash when calls were refused / cancelled /
  // skipped — otherwise the settled check.
  const railState: ActivityState = isRunning
    ? activeCount === waitingCount
      ? "waiting"
      : "working"
    : errorCount > 0
      ? "error"
      : blockedCount + cancelledCount + skippedCount > 0
        ? "skipped"
        : "done";

  return (
    <li className="step tool-call-group" data-status={railState}>
      <ActivityRail state={railState} />
      <div className="step-body">
        <button
          type="button"
          className="step-title-row tool-call-toggle"
          aria-expanded={open}
          onClick={() => {
            if (!open) onOpen?.();
            setOpen((value) => !value);
          }}
        >
          <span className="step-title">{titleText}</span>
          {roundSeconds && <span className="step-time">{roundSeconds}</span>}
          <span className="tool-call-chevron" aria-hidden="true">
            <svg
              viewBox="0 0 24 24"
              width="14"
              height="14"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.6"
              strokeLinecap="round"
              strokeLinejoin="round"
            >
              <path d="M6 9.5 12 15.5 18 9.5" />
            </svg>
          </span>
        </button>
        {open && (
          <ul className={`tool-rows${hasAgentCards ? " tool-rows--agents" : ""}`}>
            {entries.map((entry, index) => {
              const inspected = inspectedCallId === entry.task_id;
              // A sub-agent call is a card of its own — the seat the agent
              // holds while it works (PATCH v2.21), not a tool row.
              if (entry.kind === "agent") {
                return (
                  <AgentCallCard
                    key={entry.task_id || `agent-${index}`}
                    entry={entry}
                    now={now}
                    emoji={agentEmojis?.[entry.agent_name]}
                    inspected={inspected}
                    onInspect={onInspect}
                    onOpenChat={onOpenAgentChat}
                    onOpenRoom={onOpenAgentRoom}
                  />
                );
              }
              // A digest stub has no id yet (the real list is one fetch away,
              // `loadRowToolCalls`): there is nothing to inspect until it
              // arrives, so the row stays plain text.
              const inspectable = Boolean(onInspect) && entry.task_id !== "";
              const detail = detailFor(entry);
              const metrics = metricsFor(entry, t);
              // The demo's one muted detail line: what the call did (or why it
              // broke), then what was measured (`第 543–640 行 · 0.8s`).
              const detailText = [
                entry.cwd ? `in ${entry.cwd}` : "",
                detail,
                metrics,
              ]
                .filter(Boolean)
                .join(" · ");
              return (
                <li
                  // A digest stub carries no id (every stub is ""): using it as
                  // the key collides, so the real list that arrives a moment
                  // later reconciles against the wrong rows and leaves stale
                  // stubs behind. The index keeps stubs distinct until then.
                  key={entry.task_id || `stub-${index}`}
                  className={`tool-row${inspectable ? " tool-row--inspectable" : ""}${
                    inspected ? " tool-row--inspected" : ""
                  }`}
                  data-status={entry.status}
                  tabIndex={inspectable ? 0 : undefined}
                  aria-current={inspected ? "true" : undefined}
                  onClick={
                    inspectable
                      ? (event) => {
                          // The row owns its own controls: the output expander
                          // and the cancel button keep their clicks.
                          const row = event.currentTarget as HTMLElement;
                          const control = (event.target as HTMLElement).closest(
                            "details, summary, button, a",
                          );
                          if (control && row.contains(control)) return;
                          onInspect?.(entry);
                        }
                      : undefined
                  }
                  onKeyDown={
                    inspectable
                      ? (event) => {
                          // Keys inside the row's own controls are theirs.
                          if (event.target !== event.currentTarget) return;
                          if (event.key !== "Enter" && event.key !== " ") return;
                          event.preventDefault();
                          onInspect?.(entry);
                        }
                      : undefined
                  }
                >
                  <KindMark entry={entry} t={t} />
                  <div className="tool-text">
                    <div className="tool-name">
                      <span title={entry.task_id}>
                        <RowLabel entry={entry} t={t} />
                      </span>
                      {entry.description && (
                        <span className="tool-target">{entry.description}</span>
                      )}
                    </div>
                    {detailText && (
                      <div
                        className={`tool-detail${entry.error ? " tool-detail--error" : ""}`}
                        title={entry.error ? stripAnsi(entry.error) : undefined}
                      >
                        {detailText}
                      </div>
                    )}
                    {entry.mbus && (entry.mbus.sent > 0 || entry.mbus.received > 0) && (
                      <div className="tool-call-entry-mbus">
                        <span className="tool-call-entry-mbus-count">
                          {t("toolGroup.mbusCounts", {
                            sent: entry.mbus.sent,
                            received: entry.mbus.received,
                          })}
                        </span>
                        {entry.mbus.last && (
                          <span className="tool-call-entry-mbus-last">
                            {entry.mbus.last.direction === "out" ? "→ " : "← "}
                            {entry.mbus.last.label}: {entry.mbus.last.body}
                          </span>
                        )}
                      </div>
                    )}
                    {/* The head of the result, on demand: the row stays one line,
                        and the full error / output is one click away instead of
                        in the transcript. */}
                    {(() => {
                      const output = entry.outcome?.preview ?? entry.outcome?.error;
                      if (!output) return null;
                      return (
                        <details
                          className="tool-call-entry-output"
                          onClick={(event) => event.stopPropagation()}
                        >
                          <summary>
                            {t(
                              entry.status === "error"
                                ? "toolGroup.output.showError"
                                : "toolGroup.output.show",
                            )}
                          </summary>
                          <pre>
                            <AnsiText text={output} />
                          </pre>
                        </details>
                      );
                    })()}
                  </div>
                  <span className="tool-state" aria-hidden="true">
                    <StatusMark
                      status={entry.status}
                      thinking={(entry.thinking?.chars ?? 0) > 0}
                      t={t}
                    />
                  </span>
                  {entry.background && entry.status === "running" && onCancelBackground && (
                    <button
                      type="button"
                      className="inline-edit-btn tool-call-entry-cancel"
                      title={t("app.background.cancel")}
                      onClick={(event) => {
                        event.stopPropagation();
                        onCancelBackground(entry.task_id);
                      }}
                    >
                      {t("app.background.cancel")}
                    </button>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </div>
    </li>
  );
}

/**
 * Memoised on purpose: the card hangs off a message row that re-renders on
 * every streamed token, while the calls it draws change only when a tool
 * actually starts, streams or settles.
 */
export const ToolCallGroup = memo(ToolCallGroupRow);
