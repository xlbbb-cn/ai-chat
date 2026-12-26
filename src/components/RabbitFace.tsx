/**
 * The app's rabbit face — the one figure the empty state shows (`.rabbit-hop`
 * in `App.css` paints it: head in `currentColor`, the eye and smile holes in
 * the surface behind it, a blink on the eye ellipses). Shared by the
 * interactive / decorative empty-state face (`App.tsx`) and the desktop
 * notification card (`notify.tsx`), so both are the same shape.
 *
 * The round face sits still; its tall ellipses (token cutouts) blink on their
 * own transform, and the eye pair carries the idle actions
 * `hooks/useRabbitIdle.ts` writes (a look around, a smile). The smile has no
 * mouth: it bends the eyes into two upward arcs (`rabbit-hop-eye-smile`, the
 * same hole as the ellipses, hidden until an idle smile cross-fades them in),
 * so the resting face is still the two tall eyes alone.
 *
 * `viewBox` is the one geometry knob: the card crops to the head
 * (`viewBox="10 10 44 44"`) because its box is a 56px band, while the empty
 * state keeps the full 64-unit box the idle offsets were clamped against.
 */
import { useId } from "react";

export function RabbitFace({
  viewBox = "0 0 64 64",
  className,
  sculpted = false,
}: {
  viewBox?: string;
  className?: string;
  /**
   * Home empty state only: add internal sphere shading inside the head
   * ellipse (lit upper-left, shaded lower-right, two soft rim arcs) beneath
   * the eyes. Silhouette, `currentColor` state ink and eye geometry are
   * unchanged; nothing is drawn outside the head and no filter is used.
   * The notification card leaves this off and keeps the flat mark.
   */
  sculpted?: boolean;
}) {
  const uid = useId().replace(/:/g, "");
  const volId = `rabbit-vol-${uid}`;
  const rimHiId = `rabbit-rim-hi-${uid}`;
  const rimShId = `rabbit-rim-sh-${uid}`;
  return (
    <svg className={className} viewBox={viewBox} role="presentation" focusable="false">
      {sculpted ? (
        <defs>
          <radialGradient id={volId} cx="36%" cy="26%" r="80%" fx="31%" fy="22%">
            <stop offset="0%" className="rabbit-stop-hi" />
            <stop offset="36%" className="rabbit-stop-hi-0" />
            <stop offset="64%" className="rabbit-stop-shade-soft" />
            <stop offset="100%" className="rabbit-stop-shade" />
          </radialGradient>
          <linearGradient id={rimHiId} x1="0" y1="1" x2="1" y2="0">
            <stop offset="0%" className="rabbit-stop-hi-0" />
            <stop offset="45%" className="rabbit-stop-rim-hi" />
            <stop offset="100%" className="rabbit-stop-hi-0" />
          </linearGradient>
          <linearGradient id={rimShId} x1="1" y1="0" x2="0" y2="1">
            <stop offset="0%" className="rabbit-stop-shade-0" />
            <stop offset="55%" className="rabbit-stop-rim-shade" />
            <stop offset="100%" className="rabbit-stop-shade-0" />
          </linearGradient>
        </defs>
      ) : null}
      <ellipse className="rabbit-hop-head" cx="32" cy="32" rx="17" ry="16" />
      {sculpted ? (
        <g className="rabbit-hop-volume">
          <ellipse cx="32" cy="32" rx="17" ry="16" fill={`url(#${volId})`} />
          <path
            d="M 16.3 29.0 A 16.2 15.2 0 0 1 31.4 16.8"
            fill="none"
            stroke={`url(#${rimHiId})`}
            strokeWidth="1.2"
            strokeLinecap="round"
          />
          <path
            d="M 48.1 34.2 A 16.2 15.2 0 0 1 33.1 47.2"
            fill="none"
            stroke={`url(#${rimShId})`}
            strokeWidth="1.3"
            strokeLinecap="round"
          />
        </g>
      ) : null}
      <g className="rabbit-hop-eyes">
        <ellipse className="rabbit-hop-eye" cx="25.5" cy="30.5" rx="2.4" ry="4.6" />
        <ellipse className="rabbit-hop-eye" cx="38.5" cy="30.5" rx="2.4" ry="4.6" />
        <path className="rabbit-hop-eye-smile" d="M 22.6 32.1 Q 25.5 23.7 28.4 32.1" />
        <path className="rabbit-hop-eye-smile" d="M 35.6 32.1 Q 38.5 23.7 41.4 32.1" />
      </g>
    </svg>
  );
}
