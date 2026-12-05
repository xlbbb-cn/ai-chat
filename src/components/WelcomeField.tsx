/**
 * Welcome field — the dynamic background of an empty chat.
 *
 * Three layers, and each one says something different about an idle screen:
 * a pale halo of the palette's own accent gathered behind the face, a family of
 * **hyperbolae** whose waist sits on that face and whose branches sweep out to
 * the window edges, and a sparse dust of stars over them. Particles march along
 * the curves, so the field reads as one wave travelling outward through a still
 * drawing rather than as weather behind text. Nothing here measures the pointer
 * and nothing is clickable: it is background, never a second focus target.
 *
 * Why hyperbolae. A ring says "a point expanding"; a hyperbola family says "a
 * field with a focus", and it says it with the *same* waist for every band, so
 * the drawing is anchored where the face is and its branches thin out toward
 * the edges on their own. That is the composition an empty chat needs: one
 * centre, and everything leaving it.
 *
 * Why SVG and CSS, with no JavaScript per frame. The march is one
 * `stroke-dashoffset` keyframe per branch — the technique the start screen's
 * pipeline already ships — so the browser walks the dashes along the path for
 * us, an idle field costs nothing, and `prefers-reduced-motion` leaves a still
 * drawing. The geometry below is computed once at module load from constants,
 * never from `Math.random`, so a re-render cannot reshuffle the field and a
 * screenshot is reproducible.
 */
import "./WelcomeField.css";

/** The viewBox the geometry is authored in; `slice` stretches it to the window. */
const VIEW_W = 1200;
const VIEW_H = 760;

/**
 * The focus of the family: the face's centre, in viewBox units. The empty state
 * is centred in the transcript and the face sits a little above that centre
 * (its caption hangs below it), which is what the offset from the box's middle
 * encodes. `WelcomeField.css` centres the halo with the same 34px bias.
 */
const CORE_X = VIEW_W / 2;
const CORE_Y = 340;

/** Parameter range of one branch. Past this the box clips, which is intended. */
const T_MAX = 2.6;
/** Samples per branch — enough for the dashes to follow the curve, not a chord. */
const STEPS = 88;

/**
 * The bands, innermost first: semi-transverse `a` and semi-conjugate `b` of
 * x²/a² − y²/b² = 1. `b < a` keeps the branches shallow, so they leave through
 * the sides of the window instead of its corners.
 */
const BANDS = [
  { a: 76, b: 68, tone: "near" },
  { a: 168, b: 150, tone: "near" },
  { a: 282, b: 250, tone: "far" },
  { a: 420, b: 372, tone: "far" },
] as const;

const cosh = (t: number) => (Math.exp(t) + Math.exp(-t)) / 2;
const sinh = (t: number) => (Math.exp(t) - Math.exp(-t)) / 2;

/**
 * One branch, walked from the lower asymptote upward. The left branch is the
 * same walk mirrored in x, so both sides of a band carry their particles in the
 * same screen direction — the field is symmetric, not merely similar.
 */
const branch = (a: number, b: number, side: 1 | -1) => {
  const points: string[] = [];
  for (let index = 0; index <= STEPS; index += 1) {
    const t = -T_MAX + (2 * T_MAX * index) / STEPS;
    const x = CORE_X + side * a * cosh(t);
    const y = CORE_Y + b * sinh(t);
    points.push(`${x.toFixed(1)} ${y.toFixed(1)}`);
  }
  return `M${points.join("L")}`;
};

const WAVES = BANDS.flatMap((band, index) =>
  ([1, -1] as const).map((side) => ({
    key: `${index}-${side}`,
    tone: band.tone as "near" | "far",
    d: branch(band.a, band.b, side),
  })),
);

/**
 * The dust. A fixed LCG — seeded once, walked at module load — scatters the
 * stars deterministically: the same screen every session, never a fresh
 * arrangement on a re-render. Their twinkle periods and phases are deliberately
 * *not* here: a duration belongs to the stylesheet, which staggers them with
 * `:nth-child` rules.
 */
const makeStars = () => {
  let seed = 0x9e3779b9;
  const next = () => {
    seed = (seed * 1664525 + 1013904223) >>> 0;
    return seed / 0x1_0000_0000;
  };
  return Array.from({ length: 22 }, () => ({
    x: Number((40 + next() * (VIEW_W - 80)).toFixed(1)),
    y: Number((24 + next() * (VIEW_H - 48)).toFixed(1)),
    r: Number((0.75 + next() * 0.95).toFixed(2)),
  }));
};

const STARS = makeStars();

/**
 * The field itself. Decorative in full: one `aria-hidden` box, no text, no
 * focus target, `pointer-events: none` on the layer. It is mounted by an empty
 * transcript only, and scrolled/unmounted with it.
 */
export function WelcomeField() {
  return (
    <div className="welcome-field" aria-hidden="true">
      <div className="welcome-field-glow" />
      <svg
        className="welcome-field-waves"
        viewBox={`0 0 ${VIEW_W} ${VIEW_H}`}
        preserveAspectRatio="xMidYMid slice"
        focusable="false"
      >
        {WAVES.map((wave) => (
          <path
            key={wave.key}
            className={`welcome-wave welcome-wave--${wave.tone}`}
            d={wave.d}
          />
        ))}
        <g className="welcome-stars">
          {STARS.map((star, index) => (
            <circle
              key={index}
              className="welcome-star"
              cx={star.x}
              cy={star.y}
              r={star.r}
            />
          ))}
        </g>
      </svg>
    </div>
  );
}
