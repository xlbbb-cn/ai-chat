/**
 * Welcome field painter — the boot veil's double helix, turning and drifting, in
 * a `<canvas>`.
 *
 * A helix is the one drawing a flat SVG cannot fake. What makes it read as a tube
 * is that its strands change **depth** as they turn: particles swell and brighten
 * coming round to the front and shrink into the ink as they pass behind, and the
 * rungs between them foreshorten to nothing where the strands cross. All of that
 * is a function of one angle, so the picture is recomputed every frame — hence
 * canvas and `requestAnimationFrame`, the same arrangement as the DotMatrix
 * painter (DPR capped, loop stopped while the document is hidden, one settled
 * frame under `prefers-reduced-motion`).
 *
 * It is not a rod in a jig. The axis is a **curve**, not a line: two long
 * sine waves of different wavelength and sign bend it as it goes, the whole
 * drawing sways and tilts on slower clocks, and the tube swells a little along
 * its length. A launch is a filament hanging in liquid — it turns while it
 * drifts — and a straight spiral turning on the spot reads as machinery
 * instead. Every one of those motions is slow and none of them repeats against
 * another, so the shape is never twice the same.
 *
 * The model. Screen space is x right, y down, z toward the viewer. The axis is
 * `base·s + normal·bend(s, t)`, and the tube's cross-section rides on the axis's
 * *local* normal — the tangent's perpendicular — so a strand stays centred on
 * the axis where it bends instead of cutting the corner:
 *
 *   P(s, φ) = axis(s) + normal(s)·R·cos φ + ẑ·R·sin φ
 *
 * The projection drops ẑ, so a point lands at `axis + normal·R·cos φ` at depth
 * `R·sin φ`. Spinning is only advancing φ; the bend is a second, slower clock on
 * `axis`. The rungs are the honest projection of base pairs: apparent length
 * `2R·|cos φ|`, wide side-on and absent at a crossing, never a faked pattern.
 *
 * Ink comes from the token layer through `readInk`, on mount and whenever
 * `data-theme` / `data-palette` changes, never per frame: the veil is on screen
 * while `App.tsx` applies the config, so the palette really does change under it.
 * Motion periods live here rather than in a stylesheet, because nothing about
 * this drawing is CSS any more.
 */

const TAU = Math.PI * 2;

/** The diagonal the filament hangs along — a lean, not a rule. */
const TILT = (-20 * Math.PI) / 180;

/**
 * The mark's centre sits this far above the band's middle: its status line hangs
 * below it and the block is lifted by `.start-face`'s bottom margin. The strands
 * cross there, so the drawing is anchored on the one thing the screen says.
 */
const MARK_LIFT = 58;

/** One revolution about the helix's own axis, in seconds. */
const SPIN_REST = 17;
const SPIN_BUSY = 7.5;

/**
 * A particle every this many CSS pixels of axis: a dotted strand, not a line.
 * Ten rather than seven — the grain is still fine enough to read as a strand,
 * and a third fewer particles is a third of the per-frame work. The ladder is
 * unaffected: a rung is placed every `rungEvery` *samples*, and that `round()`
 * absorbs the difference (21 px of axis before, 20 px now).
 */
const DOT_STEP = 10;

/**
 * Base pairs per turn. Dense on purpose: at this tube width a rung is only a few
 * pixels long, and a sparse ladder reads as a dotted thread rather than as a
 * molecule — the rungs are what say *base pairs* at all.
 */
const RUNGS_PER_TURN = 16;

/**
 * How the per-particle passes are batched. Every particle inside a depth band
 * shares its alpha and its radius, so a band is one path and one fill instead of
 * one fill per particle: ~580 small `fill()` calls become eight, and at a dot one
 * or two pixels across there is nothing to see. The rungs are batched the same
 * way — three weights instead of one stroke each.
 */
const DEPTH_BANDS = 8;
const RUNG_BANDS = 3;

/**
 * Device pixels actually spent on the backing store. The ratio is capped at 2.5
 * like the rest of the app, and the *area* is capped as well: this drawing is
 * soft by construction — its finest feature is a dot about two pixels across,
 * and `.welcome-field-frost` blurs what is under it by 2.4 px — so past a couple
 * of million device pixels there is nothing left to resolve, while every frame
 * still pays to clear and fill it. On a large high-dpi window the area cap, not
 * the ratio, is what keeps the launch cheap.
 */
const MAX_DEVICE_PIXELS = 2_600_000;

/** Dust. Sparse on purpose: the helix is the subject. */
const STARS = 22;

/**
 * The phase a still frame rests at: the strands well open, so
 * `prefers-reduced-motion` gets a drawing that clearly is a helix.
 */
const STILL_SPIN = 0.62;

/**
 * The bend: perpendicular waves that make the axis wander. Amplitudes are in CSS
 * pixels, wavelengths in pixels of axis, and `drift` in radians per second — so
 * the long wave takes ~52s to come round and the short one ~33s, and the two
 * never line up twice.
 */
const BEND = [
  { amplitude: 46, wavelength: 1600, drift: 0.12, phase: 0 },
  { amplitude: 21, wavelength: 700, drift: -0.19, phase: 1.7 },
];

/** The sway of the whole drawing, and the wobble of its lean (radians). */
const SWAY = { x: 15, y: 10, rate: 0.09 };
const WOBBLE = { amplitude: 0.038, rate: 0.062 };

interface Ink {
  r: number;
  g: number;
  b: number;
  a: number;
}

/**
 * One token as paintable bytes.
 *
 * `getComputedStyle` hands a `color-mix()` back as `color(srgb 0.29 … / 0.4)` —
 * channels on a 0–1 scale, unlike `rgb()`'s 0–255 — so the notation decides the
 * scale. Getting this wrong does not fail loudly: it paints almost-black, which
 * looks like "the field is off" rather than like a bug.
 */
const parseInk = (value: string): Ink | null => {
  const channels = value.match(/[-\d.]+/g);
  if (!channels || channels.length < 3) return null;
  const scale = value.startsWith("color(") ? 255 : 1;
  return {
    r: Math.round(Number(channels[0]) * scale),
    g: Math.round(Number(channels[1]) * scale),
    b: Math.round(Number(channels[2]) * scale),
    a: channels.length > 3 ? Math.min(1, Number(channels[3])) : 1,
  };
};

/**
 * Read one token through the element's own computed style, so an inline
 * `--c-welcome-wave` override wins exactly as CSS says it should. One forced
 * recalculation, on mount and on a theme change — never per frame.
 */
const readInk = (el: HTMLElement, token: string): Ink => {
  const saved = el.style.color;
  el.style.color = `var(${token})`;
  const value = getComputedStyle(el).color;
  el.style.color = saved;
  return parseInk(value) ?? { r: 128, g: 128, b: 140, a: 0.5 };
};

/**
 * The dust table: position and radius in box fractions (so a resize keeps the
 * arrangement), plus each star's own period and phase. A fixed LCG, seeded once —
 * the same sky every launch, never a fresh one on a re-render.
 */
const makeStars = () => {
  let seed = 0x9e3779b9;
  const next = () => {
    seed = (seed * 1664525 + 1013904223) >>> 0;
    return seed / 0x1_0000_0000;
  };
  return Array.from({ length: STARS }, () => ({
    u: 0.03 + next() * 0.94,
    v: 0.04 + next() * 0.92,
    r: 0.55 + next() * 0.85,
    period: 5.5 + next() * 7.5,
    phase: next() * TAU,
  }));
};

export interface WelcomeFieldFrame {
  /** The launch-time database pass is working: the helix turns faster. */
  waiting?: boolean;
  /**
   * Override the `prefers-reduced-motion` read. The React seat passes the value
   * it already subscribes to.
   */
  reduced?: boolean;
}

export function mountWelcomeField(
  canvas: HTMLCanvasElement,
  frame: WelcomeFieldFrame = {},
): () => void {
  const ctx = canvas.getContext("2d");
  if (!ctx) return () => {};

  let wave = readInk(canvas, "--c-welcome-wave");
  let star = readInk(canvas, "--c-welcome-star");
  const stars = makeStars();

  let width = 0;
  let height = 0;
  let scale = 1;

  // Per-frame sample buffers, reallocated only when the box changes size:
  // `x, y, z` per sample, one buffer per strand.
  let samples = 0;
  let strandA = new Float32Array(0);
  let strandB = new Float32Array(0);
  const reserve = (count: number) => {
    if (count === samples) return;
    samples = count;
    strandA = new Float32Array(count * 3);
    strandB = new Float32Array(count * 3);
  };

  /** The canvas must be laid out already; the backing store follows the box. */
  const measure = () => {
    const rect = canvas.getBoundingClientRect();
    width = Math.max(60, Math.round(rect.width));
    height = Math.max(60, Math.round(rect.height));
    scale = Math.min(
      Math.min(window.devicePixelRatio || 1, 2.5),
      Math.sqrt(MAX_DEVICE_PIXELS / (width * height)),
    );
    canvas.width = Math.max(1, Math.round(width * scale));
    canvas.height = Math.max(1, Math.round(height * scale));
  };

  const paint = (seconds: number, still: boolean) => {
    ctx.setTransform(scale, 0, 0, scale, 0, 0);
    ctx.globalCompositeOperation = "source-over";
    ctx.globalAlpha = 1;
    ctx.clearRect(0, 0, width, height);

    // The drawing drifts as a whole on the slowest clocks of all.
    const tilt = still ? TILT : TILT + WOBBLE.amplitude * Math.sin(seconds * WOBBLE.rate);
    const anchorX = width / 2 + (still ? 0 : SWAY.x * Math.sin(seconds * SWAY.rate));
    const anchorY =
      height / 2 - MARK_LIFT + (still ? 0 : SWAY.y * Math.cos(seconds * SWAY.rate * 0.8));

    // Half the axis, long enough that the filament leaves two opposite edges.
    const reach = Math.hypot(width, height) * 0.62;
    // The tube's radius. Deliberately thin — a filament of light, not a spring:
    // at this width the depth cue is carried by the particles' opacity and the
    // rungs' foreshortening rather than by their size, which is what keeps the
    // drawing quiet enough to sit under the status line.
    const radius = Math.min(50, Math.max(22, Math.min(width, height) * 0.053));
    // The pitch is read off the box, not off the radius, so thinning the tube
    // leaves the number of turns alone; and off the box rather than a constant,
    // so a laptop and a monitor do not disagree about how tight the spiral is.
    const pitch = Math.min(470, Math.max(300, height * 0.65));
    const k = TAU / pitch;
    const spin = still
      ? STILL_SPIN
      : (seconds / (frame.waiting ? SPIN_BUSY : SPIN_REST)) * TAU;

    const axisX = Math.cos(tilt);
    const axisY = Math.sin(tilt);
    // The fixed perpendicular the bend is measured along.
    const flatX = -Math.sin(tilt);
    const flatY = Math.cos(tilt);

    // One pass builds the frame: both strands, riding the axis's local normal so
    // they stay centred on it where it bends. This runs several hundred times a
    // frame, so it allocates nothing and takes one trig pass per bend wave.
    const count = Math.floor((2 * reach) / DOT_STEP) + 1;
    reserve(count);
    for (let index = 0; index < count; index += 1) {
      const s = -reach + index * DOT_STEP;

      // Perpendicular displacement of the axis, and its slope along `s` — the
      // same sine and cosine, used twice.
      let offset = 0;
      let slope = 0;
      for (let w = 0; w < BEND.length; w += 1) {
        const item = BEND[w];
        const angle = (TAU * s) / item.wavelength + seconds * item.drift + item.phase;
        offset += item.amplitude * Math.sin(angle);
        slope += ((item.amplitude * TAU) / item.wavelength) * Math.cos(angle);
      }

      const baseX = anchorX + axisX * s + flatX * offset;
      const baseY = anchorY + axisY * s + flatY * offset;

      // Tangent of the bent axis, and the unit normal across it. The axis is a
      // unit vector and `flat` is perpendicular to it, so the tangent's length is
      // √(1 + slope²) — no hypot needed.
      const tangentX = axisX + flatX * slope;
      const tangentY = axisY + flatY * slope;
      const length = Math.sqrt(1 + slope * slope) || 1;
      const normalX = -tangentY / length;
      const normalY = tangentX / length;

      // The tube swells a little along its length, like anything suspended.
      const swell = 1 + (still ? 0 : 0.06 * Math.sin(s / 260 - seconds * 0.13));

      const phi = k * s + spin;
      const lateral = radius * swell * Math.cos(phi);
      const depth = Math.sin(phi);

      const cursor = index * 3;
      strandA[cursor] = baseX + normalX * lateral;
      strandA[cursor + 1] = baseY + normalY * lateral;
      strandA[cursor + 2] = depth;
      strandB[cursor] = baseX - normalX * lateral;
      strandB[cursor + 1] = baseY - normalY * lateral;
      strandB[cursor + 2] = -depth;
    }

    // The ladder first, so the particles read on top of it. Its weight follows
    // the facing: solid side-on, gone at a crossing.
    const rungEvery = Math.max(1, Math.round(pitch / RUNGS_PER_TURN / DOT_STEP));
    ctx.strokeStyle = `rgb(${wave.r}, ${wave.g}, ${wave.b})`;
    ctx.lineWidth = 1;
    for (let band = RUNG_BANDS - 1; band >= 0; band -= 1) {
      ctx.globalAlpha = wave.a * 0.32 * (0.1 + (0.9 * (band + 0.5)) / RUNG_BANDS);
      ctx.beginPath();
      for (let index = 0; index < count; index += rungEvery) {
        const cursor = index * 3;
        const facing = Math.abs(strandA[cursor + 2]);
        if (facing < 0.1) continue;
        if (Math.min(RUNG_BANDS - 1, Math.floor(facing * RUNG_BANDS)) !== band) continue;
        ctx.moveTo(strandA[cursor], strandA[cursor + 1]);
        ctx.lineTo(strandB[cursor], strandB[cursor + 1]);
      }
      ctx.stroke();
    }

    // The strands, one depth band at a time: far band first, so a particle coming
    // round the front is painted over the one going behind instead of under it.
    const baseR = Math.max(1.2, Math.min(2.4, radius / 55));
    ctx.fillStyle = `rgb(${wave.r}, ${wave.g}, ${wave.b})`;
    for (let band = 0; band < DEPTH_BANDS; band += 1) {
      const depth = (band + 0.5) / DEPTH_BANDS;
      // √π/2 makes a square hold the ink a disc of the same radius would, so
      // swapping the shape does not quietly darken the strand.
      const dotR = baseR * (0.55 + 0.75 * depth) * 0.886;
      ctx.globalAlpha = wave.a * (0.28 + 0.72 * depth);
      ctx.beginPath();
      for (const strand of [strandA, strandB]) {
        for (let index = 0; index < count; index += 1) {
          const cursor = index * 3;
          const dotDepth = (strand[cursor + 2] + 1) / 2;
          if (Math.min(DEPTH_BANDS - 1, Math.floor(dotDepth * DEPTH_BANDS)) !== band) continue;
          // A particle is one or two pixels across, and a two-pixel square is a
          // dot: the whole strand is built from `rect` subpaths, which fill far
          // cheaper than arcs do and are what keeps this pass off the frame
          // budget. (The frost layer blurs the difference away in any case.)
          ctx.rect(strand[cursor] - dotR, strand[cursor + 1] - dotR, dotR * 2, dotR * 2);
        }
      }
      ctx.fill();
    }

    // The dust, over everything: it is the one layer with no depth of its own.
    ctx.fillStyle = `rgb(${star.r}, ${star.g}, ${star.b})`;
    for (const item of stars) {
      const twinkle = still
        ? 0.5
        : 0.25 + 0.55 * (0.5 + 0.5 * Math.sin((seconds / item.period) * TAU + item.phase));
      ctx.globalAlpha = star.a * twinkle;
      ctx.beginPath();
      ctx.arc(item.u * width, item.v * height, item.r, 0, TAU);
      ctx.fill();
    }

    ctx.globalAlpha = 1;
  };

  const reduced =
    frame.reduced ?? window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  let handle = 0;
  let started = 0;

  const step = (now: number) => {
    // A canvas taken out of the document has nothing left to paint and no caller
    // to stop it: the loop ends here instead of running for the rest of the run.
    if (!canvas.isConnected) {
      handle = 0;
      return;
    }
    handle = requestAnimationFrame(step);
    if (!started) started = now;
    paint((now - started) / 1000, false);
  };

  const start = () => {
    if (handle || reduced) return;
    started = 0;
    handle = requestAnimationFrame(step);
  };

  const stop = () => {
    if (handle) cancelAnimationFrame(handle);
    handle = 0;
    started = 0;
  };

  measure();
  if (reduced) paint(0, true);
  else start();

  // A hidden window does not need 60 frames a second.
  const onVisibility = () => {
    if (document.hidden) stop();
    else start();
  };
  document.addEventListener("visibilitychange", onVisibility);

  // A resize re-measures and, when nothing is animating, repaints the still.
  const resize = new ResizeObserver(() => {
    measure();
    if (reduced) paint(0, true);
  });
  resize.observe(canvas);

  // Re-ink on a theme / palette / glass switch: the veil is on screen while
  // `App.tsx` applies the config, so this is a real case, not a hypothetical.
  const observer = new MutationObserver(() => {
    wave = readInk(canvas, "--c-welcome-wave");
    star = readInk(canvas, "--c-welcome-star");
    if (reduced) paint(0, true);
  });
  observer.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-theme", "data-palette", "data-glass", "style", "class"],
  });

  return () => {
    stop();
    document.removeEventListener("visibilitychange", onVisibility);
    resize.disconnect();
    observer.disconnect();
  };
}
