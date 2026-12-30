/**
 * The activity rail — the assistant flow's working material on one panel
 * (PATCH v2.17).
 *
 * The four interaction blocks (thinking, plan/todos, a tool round, background
 * work) no longer draw a card each: `ChatMessage` groups the blocks that are
 * adjacent in the flow into one `.activity` panel, and each block is a
 * `.activity-step` on a 24px left rail — the state glyph at the top, a 1px
 * hairline down to the next step. Prose stays bare between panels.
 *
 * The glyph states are shared by all four kinds, the way the reference's
 * thinking-state step list reads: a spinning arc while the step is working, a
 * check once it settled, the hue carrying the semantic state.
 */
import "./ActivityRail.css";

export type ActivityState = "working" | "done" | "error" | "waiting" | "skipped";

/**
 * One step's rail: the state glyph and the connector hairline below it.
 *
 * The rail is absolutely positioned in the step's 24px left gutter (see
 * `ActivityRail.css`), so it spans the step's full height — open body
 * included — and stops at the bottom of the run's last step.
 */
export function ActivityRail({
  state,
  tone = "accent",
}: {
  state: ActivityState;
  /**
   * Hue of the working glyph: the accent for the turn's own work (thinking,
   * tools, plan); the success hue for background work, which stays alive
   * after the turn it belongs to.
   */
  tone?: "accent" | "success";
}) {
  return (
    <span className={`activity-rail activity-rail--${tone}`} aria-hidden="true">
      <span className={`activity-glyph activity-glyph--${state}`}>
        {state === "working" && (
          <svg
            className="activity-glyph-spin"
            viewBox="0 0 24 24"
            width="14"
            height="14"
            fill="none"
          >
            <circle
              cx="12"
              cy="12"
              r="9"
              stroke="currentColor"
              strokeWidth="2.4"
              strokeLinecap="round"
              pathLength={1}
              strokeDasharray="0.24 0.76"
            />
          </svg>
        )}
        {state === "done" && (
          <svg
            viewBox="0 0 24 24"
            width="14"
            height="14"
            fill="none"
            stroke="currentColor"
            strokeWidth="2.4"
            strokeLinecap="round"
            strokeLinejoin="round"
          >
            <path d="M4.5 12.6l5 5 10-11" />
          </svg>
        )}
        {state === "error" && (
          <svg
            viewBox="0 0 24 24"
            width="14"
            height="14"
            fill="none"
            stroke="currentColor"
            strokeWidth="2.4"
            strokeLinecap="round"
          >
            <path d="M6.5 6.5l11 11M17.5 6.5l-11 11" />
          </svg>
        )}
        {state === "waiting" && (
          <svg
            viewBox="0 0 24 24"
            width="14"
            height="14"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
          >
            <circle cx="12" cy="12" r="8" />
          </svg>
        )}
        {state === "skipped" && (
          <svg
            viewBox="0 0 24 24"
            width="14"
            height="14"
            fill="none"
            stroke="currentColor"
            strokeWidth="2.4"
            strokeLinecap="round"
          >
            <path d="M7 12h10" />
          </svg>
        )}
      </span>
      <span className="activity-line" />
    </span>
  );
}
