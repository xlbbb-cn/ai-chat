/**
 * One sub-agent call as a card (PATCH v2.21) — the seat the agent holds in the
 * activity panel, and the mark the meeting room reuses.
 *
 * The tool row answered "what ran"; a sub-agent is an actor with a name, a
 * brief, a live state and an answer, so it gets a card: its emoji (or the robot
 * glyph when the roster knows none), the name and `#index`, the elapsed clock
 * and the lamp; then the brief; while it runs, what it is doing now and how
 * much it has been thinking; once it has said anything, the answer; the last
 * mbus message it sent or received (the voice line, styled with the arrow and
 * the channel label); and the actions — "对话" opens the agent's conversation
 * in the agents panel, and "会议室" (`onOpenRoom`, PATCH v2.24) opens the
 * meeting room of this task's bus — it renders only when the callback is
 * handed in and the row carries a `bus_id`.
 *
 * The card is still one click to the inspector (buttons keep their own clicks),
 * and keyboard-reachable the same way an inspectable tool row is.
 */
import type { ToolCallEntry } from "../types";
import { memo } from "react";
import { useI18n } from "../i18n";
import { FontAwesomeIcon, faRobot } from "../icons";
import { isActiveStatus } from "../toolKinds";
import { formatDuration } from "../utils/format";
import { stripAnsi } from "../utils/ansi";
import { StatusMark } from "./StatusMark";
import "./AgentCallCard.css";

interface Props {
  entry: ToolCallEntry;
  /** One-second tick from the round; the running elapsed clock counts on it. */
  now: number;
  /** Roster emoji for this agent's name (`SubAgent.emoji`), when known. */
  emoji?: string;
  /** The inspector is showing this call. */
  inspected?: boolean;
  onInspect?: (entry: ToolCallEntry) => void;
  /** Open the sub-agent's conversation in the agents panel ("对话"). */
  onOpenChat?: (taskId: string) => void;
  /** Open the meeting room of this task's mission bus ("会议室"). */
  onOpenRoom?: (taskId: string, busId: string) => void;
}

function AgentCallCardRow({
  entry,
  now,
  emoji,
  inspected = false,
  onInspect,
  onOpenChat,
  onOpenRoom,
}: Props) {
  const { t } = useI18n();
  const running = isActiveStatus(entry.status);
  const skipped = entry.status === "skipped";
  const inspectable = Boolean(onInspect) && entry.task_id !== "";

  // Elapsed: a running task counts from its start; a settled one states the
  // wall time stamped when `agent-task-done` / `-error` arrived (`elapsed_ms`,
  // App.tsx). Rows from before that field existed simply show no time.
  const elapsedMs = running
    ? Math.max(0, now - (entry.started_at ?? now))
    : (entry.elapsed_ms ?? 0);
  const showElapsed = running ? Boolean(entry.started_at) : elapsedMs > 0;
  const elapsed = showElapsed ? formatDuration(elapsedMs) : "";

  const brief = stripAnsi(entry.description ?? "").trim();
  const cwd = (entry.cwd ?? "").trim();
  const activity = stripAnsi(entry.activity ?? "").trim();
  const thinkingChars = entry.thinking?.chars ?? 0;
  const summary = stripAnsi(entry.summary ?? "").trim();
  const error = stripAnsi(entry.error ?? "").trim();

  // The live line exists only while the task is in flight: what it is running
  // (or the wait timer before the first signal); thinking is the right-hand
  // count, the way the tool row's live detail used to phrase it.
  let liveText = "";
  if (entry.status === "waiting") {
    liveText = t("toolGroup.state.waiting");
  } else if (entry.status === "running") {
    liveText =
      activity ||
      (entry.started_at
        ? t("toolGroup.waitingOutput", {
            seconds: Math.max(0, Math.round((now - entry.started_at) / 1000)),
          })
        : "");
  }
  const thinkingText =
    entry.status === "running" && thinkingChars > 0
      ? t("toolGroup.agent.thinkingChars", { count: thinkingChars })
      : "";

  // The voice line: the last mbus message on the row — arrow for direction,
  // the channel label in body ink, the (clipped) body in quotes, counts right.
  const mbus = entry.mbus;
  const hasBus = Boolean(mbus && (mbus.sent > 0 || mbus.received > 0));
  const voice = hasBus ? mbus?.last : undefined;
  const countText = hasBus
    ? [
        (mbus?.sent ?? 0) > 0 ? t("toolGroup.agent.sent", { count: mbus?.sent ?? 0 }) : "",
        (mbus?.received ?? 0) > 0
          ? t("toolGroup.agent.received", { count: mbus?.received ?? 0 })
          : "",
      ]
        .filter(Boolean)
        .join(" · ")
    : "";

  const canOpenChat = !skipped && Boolean(onOpenChat) && entry.task_id !== "";
  const canOpenRoom = !skipped && Boolean(onOpenRoom) && Boolean(entry.bus_id);
  const showFoot = canOpenChat || canOpenRoom || (hasBus && !voice);

  return (
    <li
      className={`agent-call${inspectable ? " agent-call--inspectable" : ""}${
        inspected ? " agent-call--inspected" : ""
      }`}
      data-status={entry.status}
      tabIndex={inspectable ? 0 : undefined}
      aria-current={inspected ? "true" : undefined}
      onClick={
        inspectable
          ? (event) => {
              // The card owns its own controls: the action buttons keep their
              // clicks, and only the card body reaches the inspector.
              const card = event.currentTarget as HTMLElement;
              const control = (event.target as HTMLElement).closest(
                "button, a, details, summary",
              );
              if (control && card.contains(control)) return;
              onInspect?.(entry);
            }
          : undefined
      }
      onKeyDown={
        inspectable
          ? (event) => {
              if (event.target !== event.currentTarget) return;
              if (event.key !== "Enter" && event.key !== " ") return;
              event.preventDefault();
              onInspect?.(entry);
            }
          : undefined
      }
    >
      <span className="agent-call-mark" aria-hidden="true">
        {emoji ? emoji : <FontAwesomeIcon icon={faRobot} />}
      </span>
      <div className="agent-call-body">
        <div className="agent-call-head">
          <span className="agent-call-name" title={entry.agent_name}>
            {entry.agent_name}
          </span>
          {entry.agent_index != null && (
            <span className="card-count">#{entry.agent_index}</span>
          )}
          {elapsed && <span className="agent-call-time">{elapsed}</span>}
          <span className="agent-call-state" aria-hidden="true">
            <StatusMark status={entry.status} thinking={thinkingChars > 0} t={t} />
          </span>
        </div>
        {brief && (
          <p className="agent-call-brief" title={brief}>
            {brief}
            {cwd && <span className="agent-call-cwd"> · in {cwd}</span>}
          </p>
        )}
        {(liveText || thinkingText) && (
          <p className="agent-call-live">
            <span className="agent-call-live-text">{liveText}</span>
            {thinkingText && <span className="agent-call-meta">{thinkingText}</span>}
          </p>
        )}
        {error && (
          <p className="agent-call-error" title={error}>
            {error}
          </p>
        )}
        {summary && (
          <p className="agent-call-result" title={summary}>
            {summary}
          </p>
        )}
        {voice && (
          <p className="agent-call-voice">
            <span className="agent-call-voice-arrow" aria-hidden="true">
              {voice.direction === "out" ? "→" : "←"}
            </span>
            <span className="agent-call-voice-text" title={`${voice.label}: ${voice.body}`}>
              <b>{voice.label}</b> ·{" "}
              {t("toolGroup.agent.voiceBody", { body: voice.body })}
            </span>
            {countText && <span className="agent-call-count">{countText}</span>}
          </p>
        )}
        {showFoot && (
          <div className="agent-call-foot">
            {canOpenChat && (
              <button
                type="button"
                className="text-btn agent-call-open"
                onClick={(event) => {
                  event.stopPropagation();
                  onOpenChat?.(entry.task_id);
                }}
              >
                {t("toolGroup.agent.openChat")}
              </button>
            )}
            {canOpenRoom && (
              <button
                type="button"
                className="text-btn agent-call-open"
                onClick={(event) => {
                  event.stopPropagation();
                  onOpenRoom?.(entry.task_id, entry.bus_id ?? "");
                }}
              >
                {t("toolGroup.agent.room")}
              </button>
            )}
            {hasBus && !voice && countText && (
              <span className="agent-call-count">{countText}</span>
            )}
          </div>
        )}
      </div>
    </li>
  );
}

/**
 * Memoised on purpose, like the tool row: the round re-renders each second the
 * timer ticks, and a settled card must not redraw for a sibling's clock.
 */
export const AgentCallCard = memo(AgentCallCardRow);
