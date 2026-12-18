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
export function RabbitFace({
  viewBox = "0 0 64 64",
  className,
}: {
  viewBox?: string;
  className?: string;
}) {
  return (
    <svg className={className} viewBox={viewBox} role="presentation" focusable="false">
      <ellipse className="rabbit-hop-head" cx="32" cy="32" rx="17" ry="16" />
      <g className="rabbit-hop-eyes">
        <ellipse className="rabbit-hop-eye" cx="25.5" cy="30.5" rx="2.4" ry="4.6" />
        <ellipse className="rabbit-hop-eye" cx="38.5" cy="30.5" rx="2.4" ry="4.6" />
        <path className="rabbit-hop-eye-smile" d="M 22.6 32.1 Q 25.5 23.7 28.4 32.1" />
        <path className="rabbit-hop-eye-smile" d="M 35.6 32.1 Q 38.5 23.7 41.4 32.1" />
      </g>
    </svg>
  );
}
