/**
 * One tool round of the assistant flow: its calls behind a frameless
 * disclosure, collapsed by default.
 *
 * The turn reads as a flow now (`utils/turnFlow.ts`) — the round sits between
 * the prose that preceded it and the prose that follows — and the chrome that
 * used to box it (fill, outline, radius) is gone: the collapsed state is one
 * quiet summary line on the transcript's text axis with the newest call as a
 * two-line preview, and opening it shows the round's rows under a hairline.
 * The rows themselves are unchanged — kind glyph in its own hue, status lamp,
 * description, detail line, measured outcome, one click to the inspector.
 */
import type { ToolCallEntry, ToolCallStatus } from "../types";
import { memo, useEffect, useState } from "react";
import { useI18n, type MessageKey, type TranslateVars } from "../i18n";
import { FontAwesomeIcon, faBan, faChevronDown, faTriangleExclamation } from "../icons";
import { isActiveStatus, toolKind, toolKindLabelKey, type ToolKind } from "../toolKinds";
import { formatBytes, formatDuration } from "../utils/format";
import { stripAnsi } from "../utils/ansi";
import { DotMatrix } from "./DotMatrix";
import { AnsiText } from "./AnsiText";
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
  /** Stop a running background tool task (`run_in_background`). */
  onCancelBackground?: (taskId: string) => void;
  /**
   * Open one call in the inspector panel. Absent where the panel cannot be
   * reached (a card without an inspector), and then the rows stay plain text.
   */
  onInspect?: (entry: ToolCallEntry) => void;
  /** The call the inspector is showing, marked on its row. */
  inspectedCallId?: string | null;
}

/**
 * Trailing mark: how far the call got, or why it stopped short — a traffic
 * light, one lamp per state.
 *
 * Dots describe the process (queued, waiting, running, skipped) and nothing at
 * all is drawn for `done` — success stays the quiet default. A glyph states a
 * reason instead (`blocked`, `cancelled`): those rows must not be mistaken for
 * a failure, which is the red dot and is kept for a call that really broke.
 *
 * The running light is the green lamp, and it blinks because it is the one
 * state that is still *working*: a fast blink while a tool executes, a slower
 * one while the model is still reasoning behind the row. Inside a row it is
 * the only moving ink, so "something is happening here" is one glance away.
 */
function StatusMark({
  status,
  thinking = false,
  t,
}: {
  status: ToolCallStatus;
  thinking?: boolean;
  t: Translate;
}) {
  if (status === "done") return null;
  if (status === "blocked" || status === "cancelled") {
    return (
      <span
        className={`tool-call-state tool-call-state--${status}`}
        title={t(`toolGroup.state.${status}`)}
      >
        <FontAwesomeIcon icon={status === "blocked" ? faTriangleExclamation : faBan} />
      </span>
    );
  }
  if (status === "running") {
    return (
      <span
        className={`tool-call-light tool-call-light--running${
          thinking ? " tool-call-light--thinking" : ""
        }`}
        aria-hidden="true"
      />
    );
  }
  return <span className={`tool-call-light tool-call-light--${status}`} aria-hidden="true" />;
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
      className={`tool-call-entry-kind tool-kind--${kind}`}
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
  onCancelBackground,
  onInspect,
  inspectedCallId,
}: Props) {
  const { t } = useI18n();
  const entries = toolCalls ?? [];
  const [open, setOpen] = useState(false);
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
  // The kinds this group touched, deduplicated and in the order they first
  // appeared: the collapsed card then says "read, search, shell" without a
  // click, which is the whole point of giving a kind a colour.
  const kindStrip: ToolKind[] = [];
  for (const entry of entries) {
    const { kind, icon } = toolKind(entry.tool, entry.action, entry.kind);
    if (!kindStrip.some((item) => item.kind === kind)) kindStrip.push({ kind, icon });
  }
  /**
   * Row 3 text for one entry.
   *
   * While a task runs, what is happening *now* wins: a live reasoning counter,
   * then the tool it is executing. Streamed output stays visible between rounds
   * (it accumulates), and a plain wait timer covers the gaps before the first
   * signal. A sub-agent often emits no content for a whole round — without the
   * live signals the row looks frozen while the model is actually working.
   */
  const detailFor = (entry: ToolCallEntry): string => {
    // An approval is a state of its own: the row is not working, it is stuck on
    // a decision, and saying so is the only way the card explains a silence.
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
    // on row 1, and the reason it broke is what a reader needs.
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

  // Rows 2–3 preview the running tool call; once nothing is running the last
  // entry stays put, so the next call replaces it instead of leaving a gap.
  // A running sub-agent always wins: with parallel tasks the first running row
  // would otherwise hide the task that actually has progress to show.
  const previewEntry =
    entries.find((e) => isActiveStatus(e.status) && e.kind === "agent") ??
    runningEntry ??
    entries[entries.length - 1];
  // The collapsed card reports the outcome too (`✓ lines 40–80 · 0.8s`): the
  // row that just finished is the one the user is waiting to hear about, and
  // opening the group to check it would defeat the preview.
  const previewResult = isActiveStatus(previewEntry.status) ? "" : metricsFor(previewEntry, t);
  const previewKind = toolKind(previewEntry.tool, previewEntry.action, previewEntry.kind);
  const previewSub = [detailFor(previewEntry), previewResult].filter(Boolean).join(" · ");
  const previewSubClass = previewSub
    ? "tool-call-preview-row tool-call-preview-sub"
    : "tool-call-preview-row tool-call-preview-sub tool-call-preview-sub--empty";

  // Row 1 of the collapsed state. A group with work in flight must say so —
  // reporting "completed" while a task is still working was half of the
  // frozen-row bug. After that failures dominate, then the two ways a call can
  // end without failing (refused, cancelled), then skipped steps (they explain
  // a report smaller than the plan).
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

  // Only four kind glyphs fit before the count: past that the strip becomes
  // confetti, and "+n" says the rest without pretending to name them.
  const kindStripShown = kindStrip.slice(0, 4);
  const kindStripMore = kindStrip.length - kindStripShown.length;

  return (
    <div className={`tool-call-group${isRunning ? " tool-call-group--running" : ""}`}>
      <details
        className="tool-call-group-details"
        open={open}
        onToggle={(e) => {
          const nowOpen = (e.target as HTMLDetailsElement).open;
          setOpen(nowOpen);
        }}
      >
        <summary className="tool-call-group-summary">
          <span className="tool-call-group-head">
            {/* The card's kind mark, before the title: the wrench. It breathes
                while the group runs (0.4→1.0, the whole wrench always readable
                — `scan` only lights the band's slice, `blink` drops the shape
                to nothing for part of its cycle) and is `static`, fully lit,
                once the group is a record. 16px rather than 14: a picture needs
                the extra dot pitch to stay a wrench instead of a lit field. */}
            <DotMatrix
              className="tool-call-group-mark"
              mask="wrench"
              size={16}
              pattern={isRunning ? "breathe" : "static"}
              glow={0.7}
              speed={0.9}
              paused={!isRunning}
            />
            <span className="tool-call-group-label">{titleText}</span>
            {/* The group's kinds at a glance: four glyphs, each in its own hue,
                then a "+n" for the rest. Collapsed only — open, every row
                already carries its own. */}
            {!open && (
              <span className="tool-call-group-kinds" aria-hidden="true">
                {kindStripShown.map((item) => (
                  <span key={item.kind} className={`tool-call-group-kind tool-kind--${item.kind}`}>
                    <FontAwesomeIcon icon={item.icon} />
                  </span>
                ))}
                {kindStripMore > 0 && (
                  <span className="tool-call-group-kinds-more">+{kindStripMore}</span>
                )}
              </span>
            )}
            <span className="card-count">{t("toolGroup.steps", { count: entries.length })}</span>
            <span className="tool-call-group-chevron">
              <FontAwesomeIcon icon={faChevronDown} />
            </span>
          </span>
          {!open && (
            <span className="tool-call-group-preview" aria-hidden="true">
              <span className="tool-call-preview-line">
                <span className="tool-call-preview-row tool-call-preview-main">
                  <span className={`tool-call-preview-kind tool-kind--${previewKind.kind}`}>
                    <FontAwesomeIcon icon={previewKind.icon} />
                  </span>
                  <span className="tool-call-preview-name" title={previewEntry.task_id}>
                    [<RowLabel entry={previewEntry} t={t} />]
                  </span>
                  <span className="tool-call-preview-desc">{previewEntry.description}</span>
                </span>
                {/* Outside the masked text row so the fade does not dim the
                    status light; sits at the right edge like the expanded rows. */}
                <span className="tool-call-preview-icon">
                  <StatusMark
                    status={previewEntry.status}
                    thinking={(previewEntry.thinking?.chars ?? 0) > 0}
                    t={t}
                  />
                </span>
              </span>
              {/* The row simply re-renders on a content swap — no transition. */}
              <span className={previewSubClass}>{previewSub}</span>
            </span>
          )}
        </summary>
        {/* Rows mount only while the group is open. A closed `<details>` keeps
            its children in the DOM, so a turn with fifty calls used to pay for
            fifty rows nobody was looking at — the collapsed card already
            carries the count, the kind strip and the newest row. */}
        {open && (
          <ul className="tool-call-group-list">
            {entries.map((entry, index) => {
              const inspected = inspectedCallId === entry.task_id;
              // A digest stub has no id yet (the real list is one open away,
              // `loadRowToolCalls`): there is nothing to inspect until it
              // arrives, so the row stays plain text.
              const inspectable = Boolean(onInspect) && entry.task_id !== "";
              return (
                <li
                  // A digest stub carries no id (every stub is ""): using it as
                  // the key collides, so the real list that arrives a moment
                  // later reconciles against the wrong rows and leaves stale
                  // stubs behind. The index keeps stubs distinct until then.
                  key={entry.task_id || `stub-${index}`}
                  className={`tool-call-entry tool-call-entry--${entry.status}${
                    inspectable ? " tool-call-entry--inspectable" : ""
                  }${inspected ? " tool-call-entry--inspected" : ""}`}
                  tabIndex={inspectable ? 0 : undefined}
                  aria-current={inspected ? "true" : undefined}
                  onClick={
                    inspectable
                      ? (event) => {
                          // The row owns its own controls: the output expander
                          // and the cancel button keep their clicks.
                          // Only controls *inside this row* count: the group
                          // card is itself a `<details>`, so a plain `closest`
                          // matched the ancestor and swallowed every click.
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
                  <span className="tool-call-entry-icon">
                    <StatusMark
                      status={entry.status}
                      thinking={(entry.thinking?.chars ?? 0) > 0}
                      t={t}
                    />
                  </span>
                  <span className="tool-call-entry-name" title={entry.task_id}>
                    <RowLabel entry={entry} t={t} />
                  </span>
                  <span className="tool-call-entry-desc">{entry.description}</span>
                  {/* Row 2 is either the reason a call failed or what it was
                      doing. Both at once would fight for the same grid cell, and
                      the failure text is the one a reader came for. */}
                  {entry.error ? (
                    <span className="tool-call-entry-error" title={stripAnsi(entry.error)}>
                      {stripAnsi(entry.error)}
                    </span>
                  ) : (
                    (() => {
                      const detail = detailFor(entry);
                      if (!entry.cwd && !detail) return null;
                      return (
                        <span className="tool-call-entry-summary">
                          {entry.cwd ? `in ${entry.cwd}` : ""}
                          {entry.cwd && detail ? " · " : ""}
                          {detail}
                        </span>
                      );
                    })()
                  )}
                  {(() => {
                    const metrics = metricsFor(entry, t);
                    if (!metrics) return null;
                    return <span className="tool-call-entry-meta">{metrics}</span>;
                  })()}
                  {entry.mbus && (entry.mbus.sent > 0 || entry.mbus.received > 0) && (
                    <span className="tool-call-entry-mbus">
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
                    </span>
                  )}
                  {/* The head of the result, on demand: the row stays one line, and
                      the full error / output is one click away instead of in the
                      transcript. */}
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
      </details>
    </div>
  );
}

/**
 * Memoised on purpose: the card hangs off a message row that re-renders on
 * every streamed token, while the calls it draws change only when a tool
 * actually starts, streams or settles.
 */
export const ToolCallGroup = memo(ToolCallGroupRow);
