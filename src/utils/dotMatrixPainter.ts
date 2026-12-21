/**
 * The DotMatrix painter — a 9×9 particle icon, drawn into a `<canvas>`.
 *
 * An LED matrix, not a glyph: 81 fixed dots, each one either lit or dark, and
 * the picture is which ones are lit. Two consequences are the whole design.
 *
 * The first is that a picture is data. A mask is nine strings of nine
 * characters, so anything drawable on a 9×9 grid is an icon — the built-ins in
 * `DOT_ICONS` are only the marks this app happens to need. Every state is the
 * same lattice in a different arrangement, so an icon can change meaning
 * (thinking → done → failed) without its box moving a pixel.
 *
 * The second is that colour means on/off, and both ends come from the theme:
 * lit dots take `--c-dot-lit` (the accent), dark dots `--c-dot-dim` (a cool
 * grey mixed from the accent and the muted ink, so an unlit lattice still reads
 * as the same object as a lit one). Both are resolved through the token layer
 * on mount and whenever `data-theme` / `data-palette` changes, so a theme
 * switch re-inks the icon with no prop change; a caller that needs another
 * meaning points `--c-dot-lit` at that state's token (`--c-success`, …).
 *
 * And light leaks. Every lit dot casts a soft halo *under* the lattice, the
 * halos of neighbouring dots overlap in the gaps, and the gaps therefore carry
 * a fraction of the light instead of reading as canvas. That overlap is the
 * point of a particle matrix and it is also why this is a canvas instead of 81
 * divs: the bleed is a radial gradient composited per dot per frame, not a box
 * shadow per element.
 *
 * Nothing runs when nothing moves: a static mask paints once, the loop stops
 * while the document is hidden, and `prefers-reduced-motion` paints a single
 * settled frame instead of flickering.
 *
 * Two entry points share this renderer and neither copies it: the React seat
 * (`components/DotMatrix.tsx`) and the figure placeholder (`figureCard.ts`,
 * which builds its card imperatively and cannot hold a React node). Geometry,
 * ink, motion and cleanup live here, once.
 */

/** The lattice is fixed: 9×9 is the icon, the icon is not a glyph inside one. */
export const DOT_GRID = 9;
const CELLS = DOT_GRID * DOT_GRID;
const TAU = Math.PI * 2;
/** Grid coordinates run 0..8, so the centre of the lattice is (4, 4). */
const CENTRE = (DOT_GRID - 1) / 2;
/**
 * Seconds a dot takes to go fully on or fully off. A ramp, not an exponential:
 * a dot has to be decisively lit or dark, and an ease tail keeps it in the
 * middle of its range for most of a flicker period — the lattice then reads as
 * "almost everything on" instead of the two thirds that were asked for.
 */
const RAMP = 0.06;

/** A built-in picture. Each row is nine characters: `#` lit, `.` dark. */
export type DotIcon =
  | "check"
  | "cross"
  | "ellipsis"
  | "sparkle"
  | "plus"
  | "arrowUp"
  | "pause"
  | "wrench";

export const DOT_ICONS: Record<DotIcon, string[]> = {
  check: [
    ".........",
    ".........",
    ".......#.",
    "......#..",
    ".#...#...",
    "..#.#....",
    "...#.....",
    ".........",
    ".........",
  ],
  cross: [
    ".........",
    ".#.....#.",
    "..#...#..",
    "...#.#...",
    "....#....",
    "...#.#...",
    "..#...#..",
    ".#.....#.",
    ".........",
  ],
  ellipsis: [
    ".........",
    ".........",
    ".........",
    ".........",
    "..#.#.#..",
    ".........",
    ".........",
    ".........",
    ".........",
  ],
  sparkle: [
    ".........",
    ".........",
    "....#....",
    "...#.#...",
    "..#...#..",
    "...#.#...",
    "....#....",
    ".........",
    ".........",
  ],
  plus: [
    ".........",
    ".........",
    "....#....",
    "....#....",
    "..#####..",
    "....#....",
    "....#....",
    ".........",
    ".........",
  ],
  arrowUp: [
    ".........",
    "....#....",
    "...#.#...",
    "..#...#..",
    "....#....",
    "....#....",
    "....#....",
    ".........",
    ".........",
  ],
  pause: [
    ".........",
    ".........",
    "..#...#..",
    "..#...#..",
    "..#...#..",
    "..#...#..",
    "..#...#..",
    ".........",
    ".........",
  ],
  // An open-jaw spanner: two prongs over a collar, then the shaft. Upright
  // rather than at the tool glyph's diagonal — the kind mark sits at 16px,
  // where a diagonal handle reads as a slash and only the jaw names the tool.
  wrench: [
    "..#...#..",
    "..#...#..",
    "..#####..",
    "...###...",
    "....#....",
    "....#....",
    "....#....",
    "....#....",
    ".........",
  ],
};

/**
 * How the lattice moves. Every pattern except `thinking` is a closed-form
 * function of time and position, so it has no state and no random draw.
 */
export type DotPattern =
  /** Random flicker: dots switch on and off on their own clocks, `density` lit. */
  | "thinking"
  /** The mask, still. */
  | "static"
  /** A breath that travels out from the centre. */
  | "breathe"
  /** A diagonal light band sweeping corner to corner. */
  | "scan"
  /** A comet running around the lattice. */
  | "orbit"
  /** Concentric rings expanding from the centre. */
  | "ripple"
  /** The whole picture pulses on and off, together. */
  | "blink";

export interface DotMatrixFrame {
  pattern?: DotPattern;
  /**
   * The picture: nine rows of nine characters joined by `|`, or `@` plus the
   * name of a built-in. Empty means every dot is eligible. Built from a mask
   * with `maskKeyOf` so a fresh array literal does not restart the animation.
   */
  maskKey?: string;
  /** Fraction of eligible dots lit at any moment (`thinking`, default 2/3). */
  density?: number;
  /** Edge of the square, in CSS pixels. */
  size?: number;
  /** Animation rate multiplier (`2` is twice as fast). */
  speed?: number;
  /** Halo strength: `0` leaves bare dots, `1` is the default bleed. */
  glow?: number;
  /** Hold the current frame; the loop is not started. */
  paused?: boolean;
  /**
   * Override the `prefers-reduced-motion` read. The React seat passes the value
   * it already subscribes to; an imperative caller leaves it out.
   */
  reduced?: boolean;
  /**
   * Performance-clock time (ms) the animation starts from.
   *
   * A caller that has to rebuild its canvas — the figure placeholder is rebuilt
   * by every streamed token — passes the moment the *work* started, so the
   * motion continues where it was instead of snapping back to its first frame.
   * A resumed animation is painted settled at that phase rather than ramped in
   * from dark, so a rebuild does not blink.
   */
  origin?: number;
}

interface Ink {
  r: number;
  g: number;
  b: number;
  a: number;
}

const parseInk = (value: string): Ink | null => {
  const channels = value.match(/[-\d.]+/g);
  if (!channels || channels.length < 3) return null;
  return {
    r: Number(channels[0]),
    g: Number(channels[1]),
    b: Number(channels[2]),
    a: channels.length > 3 ? Number(channels[3]) : 1,
  };
};

/**
 * Read one token as a paintable RGB. The colour is resolved by the browser on
 * this very element (`color: var(--token)`, computed, restored), so an inline
 * `--c-dot-lit` override on the canvas wins exactly as CSS says it should and
 * `color-mix()` is resolved by the engine instead of by us. The style write is
 * synchronous and the read forces one recalculation — on mount and on a theme
 * change, never per frame.
 */
const readInk = (el: HTMLElement, token: string): Ink => {
  const saved = el.style.color;
  el.style.color = `var(${token})`;
  const value = getComputedStyle(el).color;
  el.style.color = saved;

  const parsed = parseInk(value);
  if (parsed) return parsed;

  // `color(srgb …)` and other spaces the regex cannot read: one painted pixel.
  const probe = document.createElement("canvas");
  probe.width = 1;
  probe.height = 1;
  const ctx = probe.getContext("2d");
  if (!ctx) return { r: 0, g: 0, b: 0, a: 1 };
  ctx.fillStyle = value;
  ctx.fillRect(0, 0, 1, 1);
  const [r, g, b, a] = ctx.getImageData(0, 0, 1, 1).data;
  return { r, g, b, a: a / 255 };
};

/**
 * One dot's light, pre-rendered: a hot core falling off into a wide, faint halo.
 * Drawn at two scales with two composite modes, so the same sprite gives both
 * the bleed that fills the gaps and the hot centre that only shows on a dark
 * canvas. A gradient per dot per frame would be the expensive way to say this.
 */
const makeHalo = (px: number, ink: Ink): HTMLCanvasElement => {
  const side = Math.max(4, Math.ceil(px));
  const sprite = document.createElement("canvas");
  sprite.width = side;
  sprite.height = side;
  const ctx = sprite.getContext("2d");
  if (!ctx) return sprite;

  const radius = side / 2;
  const rgba = (alpha: number) => `rgba(${ink.r}, ${ink.g}, ${ink.b}, ${alpha})`;
  const gradient = ctx.createRadialGradient(radius, radius, 0, radius, radius, radius);
  gradient.addColorStop(0, rgba(1));
  gradient.addColorStop(0.16, rgba(0.8));
  gradient.addColorStop(0.34, rgba(0.4));
  gradient.addColorStop(0.58, rgba(0.15));
  gradient.addColorStop(0.8, rgba(0.05));
  gradient.addColorStop(1, rgba(0));
  ctx.fillStyle = gradient;
  ctx.fillRect(0, 0, side, side);
  return sprite;
};

const LIT = new Set(["#", "1", "*", "X", "x", "o", "O"]);

/** A mask key (built-in name or rows) → 81 flags. No mask means "all dots". */
const maskCells = (key: string): Uint8Array => {
  const cells = new Uint8Array(CELLS);
  if (!key) {
    cells.fill(1);
    return cells;
  }
  const rows = key.startsWith("@")
    ? (DOT_ICONS[key.slice(1) as DotIcon] ?? [])
    : key.split("|");
  for (let y = 0; y < DOT_GRID; y += 1) {
    const row = rows[y] ?? "";
    for (let x = 0; x < DOT_GRID; x += 1) {
      cells[y * DOT_GRID + x] = LIT.has(row[x] ?? ".") ? 1 : 0;
    }
  }
  return cells;
};

/** A component-side mask (array or built-in name) → the key the painter takes. */
export const maskKeyOf = (mask: string[] | DotIcon | undefined): string =>
  typeof mask === "string" ? `@${mask}` : (mask ?? []).join("|");

/** Closed-form brightness of one dot at animation time `t` (seconds). */
const patternValue = (pattern: DotPattern, x: number, y: number, t: number): number => {
  const dx = x - CENTRE;
  const dy = y - CENTRE;
  switch (pattern) {
    case "breathe": {
      const d = Math.sqrt(dx * dx + dy * dy);
      return 0.4 + 0.6 * (0.5 + 0.5 * Math.sin(t * (TAU / 2.6) - d * 0.85));
    }
    case "scan": {
      const diagonal = (x + y) / (2 * (DOT_GRID - 1));
      const phase = (t / 1.7) % 1;
      let distance = Math.abs(diagonal - phase);
      if (distance > 0.5) distance = 1 - distance;
      const band = Math.max(0, 1 - distance * 3.2);
      return band * band;
    }
    case "orbit": {
      const angle = Math.atan2(dy, dx);
      let behind = (t * 1.8 - angle) % TAU;
      if (behind < 0) behind += TAU;
      const trail = Math.max(0, 1 - behind / (Math.PI * 0.9));
      return 0.1 + 0.9 * trail * trail;
    }
    case "ripple": {
      const d = Math.sqrt(dx * dx + dy * dy);
      return 0.12 + 0.88 * Math.pow(Math.max(0, Math.sin(d * 1.45 - t * 2.6)), 1.7);
    }
    case "blink": {
      const phase = (t % 1.6) / 1.6;
      return phase < 0.58 ? 1 : Math.max(0, 1 - (phase - 0.58) / 0.16);
    }
    default:
      return 0;
  }
};

/**
 * Paint `canvas` and keep it painting until the returned function is called.
 *
 * The canvas must be in the document when this runs: the inks are read through
 * the element's computed style, and a detached node inherits no tokens.
 */
export function mountDotMatrix(canvas: HTMLCanvasElement, frame: DotMatrixFrame = {}): () => void {
  const {
    pattern = "thinking",
    maskKey = "",
    density = 2 / 3,
    size = 20,
    speed = 1,
    glow = 1,
    paused = false,
    origin,
  } = frame;

  const ctx = canvas.getContext("2d");
  if (!ctx) return () => {};

  // A caller that lays the canvas out itself (a CSS rule, a flex parent) may
  // leave the inline size empty; the painter then states the size it was given.
  if (!canvas.style.width) canvas.style.width = `${size}px`;
  if (!canvas.style.height) canvas.style.height = `${size}px`;

  const dpr = Math.min(window.devicePixelRatio || 1, 2.5);
  const width = Math.max(DOT_GRID, Math.round(size * dpr));
  canvas.width = width;
  canvas.height = width;
  const cell = width / DOT_GRID;

  const cells = maskCells(maskKey);
  const clampDensity = Math.min(1, Math.max(0, density));
  const rate = Math.max(0.05, speed);

  let litInk = readInk(canvas, "--c-dot-lit");
  let dimInk = readInk(canvas, "--c-dot-dim");
  let halo = makeHalo(cell * 2.7, litInk);

  /** Eased brightness per dot — the value actually painted. */
  const shown = new Float32Array(CELLS);
  /** Where each dot is heading (the flicker's own decision). */
  const goal = new Float32Array(CELLS);
  /** Animation second at which a dot re-rolls. */
  const rollAt = new Float32Array(CELLS);

  const reroll = (index: number, t: number) => {
    goal[index] = Math.random() < clampDensity ? 1 : 0;
    rollAt[index] = t + (0.08 + Math.random() * 0.26) / rate;
  };
  for (let index = 0; index < CELLS; index += 1) reroll(index, 0);

  const paint = (elapsed: number, dt: number, still: boolean) => {
    const t = elapsed * rate;

    for (let index = 0; index < CELLS; index += 1) {
      const eligible = cells[index] === 1;
      let next = 0;
      if (pattern === "thinking") {
        if (eligible) {
          if (!still && t >= rollAt[index]) reroll(index, t);
          next = goal[index];
        }
      } else if (pattern === "static") {
        next = eligible ? 1 : 0;
      } else if (eligible) {
        const x = index % DOT_GRID;
        next = patternValue(pattern, x, Math.floor(index / DOT_GRID), t);
      }
      if (still) {
        shown[index] = next;
      } else {
        const step = dt / RAMP;
        const current = shown[index];
        shown[index] =
          next > current ? Math.min(next, current + step) : Math.max(next, current - step);
      }
    }

    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.globalCompositeOperation = "source-over";
    ctx.globalAlpha = 1;
    ctx.clearRect(0, 0, width, width);

    // The board. Dots that are off are still dots: an unlit lattice is what
    // makes the lit one read as a matrix instead of a scatter of sparks.
    const dimR = Math.max(cell * 0.19, 0.45 * dpr);
    ctx.fillStyle = `rgba(${dimInk.r}, ${dimInk.g}, ${dimInk.b}, ${dimInk.a})`;
    ctx.beginPath();
    for (let index = 0; index < CELLS; index += 1) {
      const cx = ((index % DOT_GRID) + 0.5) * cell;
      const cy = (Math.floor(index / DOT_GRID) + 0.5) * cell;
      ctx.moveTo(cx + dimR, cy);
      ctx.arc(cx, cy, dimR, 0, TAU);
    }
    ctx.fill();

    // The bleed. Painted source-over, because additive light cannot darken a
    // white canvas: on the light theme the gaps get *tinted* blue, on the dark
    // one the same layer brightens them. Same numbers, both themes correct.
    const haloSize = cell * 2.7;
    const hotSize = cell * 1.45;
    ctx.globalCompositeOperation = "source-over";
    for (let index = 0; index < CELLS; index += 1) {
      const v = shown[index];
      if (v <= 0.012) continue;
      const cx = ((index % DOT_GRID) + 0.5) * cell - haloSize / 2;
      const cy = (Math.floor(index / DOT_GRID) + 0.5) * cell - haloSize / 2;
      ctx.globalAlpha = Math.min(1, v * 0.34 * glow);
      ctx.drawImage(halo, cx, cy, haloSize, haloSize);
    }

    // The hot centre: additive, so overlapping neighbours gain light instead
    // of covering each other — the gaps between two lit dots are the brightest
    // part of the bleed.
    ctx.globalCompositeOperation = "lighter";
    for (let index = 0; index < CELLS; index += 1) {
      const v = shown[index];
      if (v <= 0.012) continue;
      const cx = ((index % DOT_GRID) + 0.5) * cell - hotSize / 2;
      const cy = (Math.floor(index / DOT_GRID) + 0.5) * cell - hotSize / 2;
      ctx.globalAlpha = Math.min(1, v * 0.5 * glow);
      ctx.drawImage(halo, cx, cy, hotSize, hotSize);
    }
    ctx.globalCompositeOperation = "source-over";

    // The particle body, on top of its own light, so the accent survives the
    // additive pass instead of washing towards white.
    const coreR = Math.max(cell * 0.27, 0.55 * dpr);
    ctx.fillStyle = `rgb(${litInk.r}, ${litInk.g}, ${litInk.b})`;
    for (let index = 0; index < CELLS; index += 1) {
      const v = shown[index];
      if (v <= 0.012) continue;
      const cx = ((index % DOT_GRID) + 0.5) * cell;
      const cy = (Math.floor(index / DOT_GRID) + 0.5) * cell;
      ctx.globalAlpha = Math.min(1, litInk.a * (0.16 + 0.84 * v));
      ctx.beginPath();
      ctx.moveTo(cx + coreR, cy);
      ctx.arc(cx, cy, coreR, 0, TAU);
      ctx.fill();
    }
    ctx.globalAlpha = 1;
  };

  const reduced =
    frame.reduced ??
    window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  let handle = 0;
  let started = 0;
  let previous = 0;
  const idle = paused || reduced || pattern === "static";

  const step = (now: number) => {
    // A canvas taken out of the document has nothing left to paint and no
    // caller to stop it — a card replaced mid-stream, say. The loop ends here
    // instead of running for the rest of the session.
    if (!canvas.isConnected) {
      handle = 0;
      return;
    }
    handle = requestAnimationFrame(step);
    if (!started) {
      started = origin ?? now;
      previous = now;
    }
    const dt = Math.min(64, now - previous) / 1000;
    previous = now;
    paint((now - started) / 1000, dt, false);
  };

  const start = () => {
    if (handle || idle) return;
    started = 0;
    previous = performance.now();
    handle = requestAnimationFrame(step);
  };

  const stop = () => {
    if (handle) cancelAnimationFrame(handle);
    handle = 0;
    started = 0;
  };

  // A still picture costs nothing: a static mask, a paused icon and a
  // reduced-motion preference all paint once and never start the loop.
  if (idle) {
    paint(0.6, 0, true);
  } else {
    // Resumed at a phase the caller kept: paint that phase settled first, so a
    // rebuilt canvas appears lit instead of ramping up from dark.
    if (origin !== undefined) paint((performance.now() - origin) / 1000, 0, true);
    start();
  }

  // A hidden window does not need 60 frames a second.
  const onVisibility = () => {
    if (document.hidden) stop();
    else start();
  };
  document.addEventListener("visibilitychange", onVisibility);

  // Re-ink on a theme / palette / glass switch. The four attributes are the
  // only things `applyTheme()` and the vibrancy plumbing write on <html>.
  const observer = new MutationObserver(() => {
    litInk = readInk(canvas, "--c-dot-lit");
    dimInk = readInk(canvas, "--c-dot-dim");
    halo = makeHalo(cell * 2.7, litInk);
    if (idle) paint(0.6, 0, true);
  });
  observer.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-theme", "data-palette", "data-glass", "style", "class"],
  });

  return () => {
    stop();
    document.removeEventListener("visibilitychange", onVisibility);
    observer.disconnect();
  };
}
