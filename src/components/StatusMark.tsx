/**
 * Trailing mark on a call row: how far the call got, or why it stopped short —
 * a traffic light, one lamp per state.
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
 *
 * Shared by the ordinary tool row (`ToolCallGroup.tsx`) and the sub-agent
 * card (`AgentCallCard.tsx`, PATCH v2.21) — one lamp vocabulary for both.
 */
import type { ToolCallStatus } from "../types";
import type { MessageKey, TranslateVars } from "../i18n";
import { FontAwesomeIcon, faBan, faTriangleExclamation } from "../icons";

type Translate = (key: MessageKey, vars?: TranslateVars) => string;

export function StatusMark({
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
