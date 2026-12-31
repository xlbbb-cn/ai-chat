/**
 * One sub-agent thread drawn as a log (PATCH v2.24): the context-summary
 * panel, the compression divider at the watermark (`covered_until_id`) and the
 * message rows. Shared by the Agents panel's 「线程」 block and the meeting
 * room's private thread — both show the same thread, so they draw it with the
 * same component (and the same `agent-conversation-*` styles, hence the
 * AgentsPanel.css import here).
 */
import { Fragment } from "react";
import { useI18n, type MessageKey, type TranslateVars } from "../i18n";
import type { AgentThreadMessage, AgentThreadView } from "../types";
import "./AgentsPanel.css";

type Translate = (key: MessageKey, vars?: TranslateVars) => string;

interface Line {
  cls: string;
  label: string;
  text: string;
}

/**
 * One stored thread message → the compact log rows the log draws: the
 * assistant's text, its tool calls, tool results, and the user-role rows
 * (task brief, chat, mbus delivery). Reasoning text is never persisted.
 */
function threadRows(row: AgentThreadMessage, t: Translate): Line[] {
  const message = row.message ?? {};
  const flatten = (value: unknown): string => {
    if (typeof value === "string") return value;
    if (Array.isArray(value)) {
      return value
        .map((part) =>
          part &&
          typeof part === "object" &&
          typeof (part as { text?: unknown }).text === "string"
            ? (part as { text: string }).text
            : "",
        )
        .join("");
    }
    return "";
  };
  const cut = (text: string, max: number) =>
    text.length > max ? `${text.slice(0, max)}…` : text;
  const content = flatten(message.content).trim();
  if (row.role === "assistant") {
    const out: Line[] = [];
    if (content) {
      out.push({
        cls: "text",
        label:
          row.kind === "final" ? t("agents.threadFinal") : t("agents.threadAssistant"),
        text: cut(content, 6_000),
      });
    }
    for (const call of message.tool_calls ?? []) {
      out.push({
        cls: "tool",
        label: t("agents.conversationTool"),
        text: `${call?.function?.name ?? "tool"}(${cut(call?.function?.arguments ?? "", 200)})`,
      });
    }
    return out;
  }
  if (row.role === "tool") {
    return content
      ? [{ cls: "tool", label: t("agents.threadToolResult"), text: cut(content, 800) }]
      : [];
  }
  const label =
    row.kind === "task"
      ? t("agents.threadTask")
      : row.kind === "chat"
        ? t("agents.threadChat")
        : row.kind === "mbus"
          ? t("agents.threadBus")
          : t("agents.threadUser");
  if (!content) return [];
  return [{ cls: "prompt", label, text: cut(content, row.kind === "task" ? 1_200 : 2_000) }];
}

export function AgentThreadLog({
  view,
  loading = false,
}: {
  /** `null` = not loaded yet; `loading` then decides the placeholder. */
  view: AgentThreadView | null;
  loading?: boolean;
}) {
  const { t } = useI18n();
  const coveredTo = view?.summary?.covered_until_id ?? 0;
  const summaryText = view?.summary?.summary.trim() ?? "";
  const boundary = view
    ? view.messages.findIndex((row) => coveredTo > 0 && row.id > coveredTo)
    : -1;
  return (
    <>
      {summaryText && (
        <div className="agent-conversation-prompt">
          <span className="agent-conversation-kind">{t("agents.threadSummary")}</span>
          {summaryText}
        </div>
      )}
      {view && view.messages.length === 0 && (
        <div className="agent-conversation-empty">{t("agents.threadEmpty")}</div>
      )}
      {!view && (
        <div className="agent-conversation-empty">
          {loading ? t("agents.threadLoading") : t("agents.threadEmpty")}
        </div>
      )}
      {view?.messages.map((row, index) => (
        <Fragment key={row.id}>
          {index === boundary && (
            <div className="agent-thread-mark">
              {t("agents.threadCompressed", { id: coveredTo })}
            </div>
          )}
          {threadRows(row, t).map((line, lineIndex) =>
            line.cls === "prompt" ? (
              <div className="agent-conversation-prompt" key={lineIndex}>
                <span className="agent-conversation-kind">{line.label}</span>
                {line.text}
              </div>
            ) : (
              <div className={`agent-conversation-entry ${line.cls}`} key={lineIndex}>
                <span className="agent-conversation-kind">{line.label}</span>
                <span className="agent-conversation-text">{line.text}</span>
              </div>
            ),
          )}
        </Fragment>
      ))}
    </>
  );
}
