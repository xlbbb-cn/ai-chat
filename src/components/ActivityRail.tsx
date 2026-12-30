/**
 * The activity panel's shared pieces (PATCH v2.17; aligned with the standalone
 * demo `assistant-info.html` in PATCH v2.18).
 *
 * `ChatMessage` groups the interaction blocks that are adjacent in the flow
 * (thinking, plan/todos, the plan file, a tool round, background work) into one
 * `.activity` panel. The panel may open with an `ActivityHead` — one line for
 * the whole block: the state glyph, the label with elapsed figure, a summary of
 * what the turn touched, the live timer and the chevron that folds the panel
 * into the demo's one-line "inline" form. Inside, every block is an
 * `.step` in a `<ol class="steps">`: a 24px `.step-rail` holds the state glyph
 * (14px, top of the rail) and the 1px connector hairline down to the next step;
 * the `.step-body` carries a 22px title row (title + optional sub / right-hand
 * time) and the block's content.
 *
 * The glyph states are shared by every kind, the way the reference's
 * thinking-state step list reads: a spinning arc while the step works, a check
 * once it settled, the hue carrying the semantic state. The glyph is chosen by
 * `state` here; its ink comes from the step's `data-status` (ActivityRail.css).
 */
import "./ActivityRail.css";

export type ActivityState = "working" | "done" | "error" | "waiting" | "skipped";

/** The head only ever shows the three states of the turn as a whole. */
export type ActivityHeadState = "working" | "done" | "error";

function GlyphSvg({ state }: { state: ActivityState }) {
  if (state === "working") {
    // The reference's dashed arc (pathLength 1, a 22% arc) turning once per
    // 1.8s. Geometry matches `assistant-info.html` to the stroke width.
    return (
      <svg className="g-spin" viewBox="0 0 24 24" width="14" height="14" fill="none">
        <circle
          cx="12"
          cy="12"
          r="9"
          stroke="currentColor"
          strokeWidth="2.2"
          strokeLinecap="round"
          pathLength={1}
          strokeDasharray="0.22 0.78"
        />
      </svg>
    );
  }
  if (state === "done") {
    return (
      <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor">
        <path
          d="M5 12.5 10 17.5 19 7"
          strokeWidth="2.2"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </svg>
    );
  }
  if (state === "error") {
    return (
      <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor">
        <path d="M6 6 18 18M18 6 6 18" strokeWidth="2.2" strokeLinecap="round" />
      </svg>
    );
  }
  if (state === "waiting") {
    return (
      <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor">
        <circle cx="12" cy="12" r="8" strokeWidth="1.8" />
      </svg>
    );
  }
  // skipped — the demo's "取消 / 未执行" legend glyph: the ring with a dash.
  return (
    <svg
      viewBox="0 0 24 24"
      width="14"
      height="14"
      fill="none"
      stroke="currentColor"
      strokeLinecap="round"
    >
      <circle cx="12" cy="12" r="8" strokeWidth="1.8" />
      <path d="M8 12h8" strokeWidth="1.8" />
    </svg>
  );
}

/**
 * One step's rail: the state glyph and the connector hairline below it.
 *
 * In flow since PATCH v2.18 (the demo's layout): the rail is the first flex
 * column of the `.step`, 24px wide, so the connector runs from below the glyph
 * to the step's bottom whatever the body's height — an always-open trace
 * included — without absolute positioning.
 */
export function ActivityRail({ state }: { state: ActivityState }) {
  return (
    <span className="step-rail" aria-hidden="true">
      <span className="step-glyph">
        <GlyphSvg state={state} />
      </span>
      <span className="step-line" />
    </span>
  );
}

/**
 * The activity panel's one-line head: state glyph in a 24px `--c-surface-2`
 * box, the label (working → done, the reference's "Thinking → Thought for N
 * seconds"), a muted summary of what the turn touched, the live timer (fades
 * once the turn settled) and the chevron that folds the panel to its inline
 * form. The button's `aria-expanded` mirrors the panel's open state.
 */
export function ActivityHead({
  state,
  label,
  summary,
  timer,
  open,
  onToggle,
}: {
  state: ActivityHeadState;
  label: string;
  /** Muted line beside the label (tools · plan · background); omitted when empty. */
  summary?: string;
  /** Tabular seconds figure ("8s"); omitted when the turn's clock is unknown. */
  timer?: string | null;
  open: boolean;
  onToggle: () => void;
}) {
  return (
    <button
      type="button"
      className="activity-head"
      aria-expanded={open}
      onClick={onToggle}
    >
      <span className="activity-glyph-box" aria-hidden="true">
        <span className="activity-glyph">
          <GlyphSvg state={state} />
        </span>
      </span>
      <span className="activity-label">{label}</span>
      {summary ? <span className="activity-summary">{summary}</span> : null}
      <span className="activity-spacer" />
      <span className="activity-timer" aria-hidden="true">
        {timer ?? ""}
      </span>
      <span className="activity-chevron" aria-hidden="true">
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
  );
}
