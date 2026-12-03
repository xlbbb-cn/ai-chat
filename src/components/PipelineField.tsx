/**
 * Pipeline field — the band the start screen is drawn on.
 *
 * Three conveyor lanes run the width of the veil, each a hairline rail with a
 * dotted carrier riding it, and two gates stand across them; the far gate is
 * the line's lit head. Colour keeps its one meaning: the accent marks the head
 * that is working, never decoration.
 *
 * Nothing is measured and nothing animates per frame in JavaScript. The march
 * is one CSS keyframe on `stroke-dashoffset`, so a lane's dots travel as one
 * body, and the whole line speeds up while the launch has database work to do
 * (`is-waiting`) — the machine is visibly busy, which is the point. Geometry is
 * in viewBox units and `preserveAspectRatio="none"` stretches it to any window;
 * `vector-effect: non-scaling-stroke` keeps every hairline 1px while it does.
 *
 * Under `prefers-reduced-motion: reduce` the march stops and the band rests as
 * a still drawing.
 */
import "./PipelineField.css";

/** Lane positions, in viewBox units of the 1200 × 300 box. */
const LANES = [60, 150, 240];

/** Gate positions; the last one is the lit head of the line. */
const STATIONS = [405, 810];

export interface PipelineFieldProps {
  /** The launch-time database pass is working: the line runs faster. */
  waiting: boolean;
}

export function PipelineField({ waiting }: PipelineFieldProps) {
  return (
    <div
      className={waiting ? "pipeline-field is-waiting" : "pipeline-field"}
      aria-hidden="true"
    >
      <svg viewBox="0 0 1200 300" preserveAspectRatio="none" focusable="false">
        {LANES.map((y, index) => (
          // The middle lane runs the other way: a line that feeds and returns,
          // not three stripes moving in step.
          <g
            key={y}
            className={
              index === 1 ? "pipeline-lane pipeline-lane--back" : "pipeline-lane"
            }
          >
            <line className="pipeline-rail" x1="0" y1={y} x2="1200" y2={y} />
            <line className="pipeline-carrier" x1="0" y1={y} x2="1200" y2={y} />
          </g>
        ))}
        {STATIONS.map((x, index) => (
          <line
            key={x}
            className={
              index === STATIONS.length - 1
                ? "pipeline-station pipeline-station--head"
                : "pipeline-station"
            }
            x1={x}
            y1="10"
            x2={x}
            y2="290"
          />
        ))}
      </svg>
    </div>
  );
}
