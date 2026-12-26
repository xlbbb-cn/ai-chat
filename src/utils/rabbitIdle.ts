/**
 * The empty-state face's action table — the pure half of
 * `hooks/useRabbitIdle.ts`, mirrored one-for-one by the menu bar icon's
 * scheduler in `src-tauri/src/platform/macos/status_bar.rs` (`TrayAction`) for
 * the action set, cadence and hold (the tray swaps whole frames; the homepage
 * tweens position-to-position via `rabbitGazeAt`).
 *
 * The face blinks on its own 4.6s CSS cadence (`rabbit-hop-blink`); on top of
 * that the eye pair looks around. One look is rolled per cadence — actually
 * every one or two cadences, so the gap between looks is 4.6s or 9.2s — and
 * the four directions carry equal weight. A look translates the eye pair by
 * the same clamp the pointer glance uses (`RABBIT_LOOK_MAX_X` / `_Y`, inside
 * the head at any angle).
 *
 * The **smile** is not rolled: it answers a moment — a conversation starting
 * or settling, a gate or a notification card needing the user, the window
 * regaining focus, and (on the menu bar icon) the pointer arriving on it. It
 * has no mouth: it bends the eyes into two upward arcs (`rabbit-hop-eye-smile`
 * in `src/App.tsx`) and holds `RABBIT_SMILE_HOLD_MS`.
 *
 * Nothing here touches the DOM: the timing steps cannot be observed in the
 * node test environment, so they are testable on their own and the hook only
 * drives frames.
 */

/** The blink cadence (`rabbit-hop-blink` in `src/App.css`), in ms. */
export const RABBIT_BLINK_CYCLE_MS = 4600;

/** The looks rolled at random; equal weights, so a roll is an index. */
export const RABBIT_IDLE_ACTIONS = ["look-left", "look-right", "look-up", "look-down"] as const;

export type RabbitIdleAction = (typeof RABBIT_IDLE_ACTIONS)[number];

/** Every pose the face plays: the rolled looks and the on-cue smile. */
export type RabbitAction = RabbitIdleAction | "smile";

/** Hard clamp of an eye-pair translation, in viewBox units (the 64-unit face). */
export const RABBIT_LOOK_MAX_X = 5.2;
export const RABBIT_LOOK_MAX_Y = 2.8;

/** A look travels this share of the clamp, so the eyes stay inside the head. */
export const RABBIT_LOOK_REACH = 0.9;

/** How long a pose holds, in ms (the rise and the fall come on top). */
export const RABBIT_LOOK_HOLD_MS = 800;
export const RABBIT_SMILE_HOLD_MS = 1200;

/** Smile cross-fade rise/fall (ms); a look's travel uses `rabbitGazeDurationMs`. */
export const RABBIT_ACTION_RISE_MS = 240;
export const RABBIT_ACTION_FALL_MS = 300;
/**
 * A look's eyes travel from their current position to the target over a
 * duration scaled by distance, never from a hard-coded origin. A full
 * left-to-right sweep (~9.36 units) takes ~420ms so it visibly crosses the
 * face; short adjustments take ~200ms.
 */
export const RABBIT_GAZE_TRAVEL_MIN_MS = 200;
export const RABBIT_GAZE_TRAVEL_MAX_MS = 440;
/**
 * Pointer retargets larger than this distance (viewBox units — roughly half
 * the face width) are real gaze switches, not hand jitter: they ease in-out
 * over a visible travel time instead of dashing to the cursor in one frame.
 */
export const RABBIT_POINTER_JUMP_UNITS = 2.5;
export const RABBIT_POINTER_TRAVEL_MAX_MS = 300;

/** How long the pointer must be still before the idle face may look away. */
export const RABBIT_POINTER_QUIET_MS = 2500;

const clampRoll = (roll: number) => (Number.isFinite(roll) ? Math.min(1, Math.max(0, roll)) : 0);

/** A roll in [0, 1) → the look to play. The smile is never rolled. */
export function pickRabbitIdleAction(roll: number): RabbitIdleAction {
  const index = Math.min(
    RABBIT_IDLE_ACTIONS.length - 1,
    Math.floor(clampRoll(roll) * RABBIT_IDLE_ACTIONS.length),
  );
  return RABBIT_IDLE_ACTIONS[index];
}

/** A roll in [0, 1) → how many blink cadences until the next look (4.6s or 9.2s). */
export function rabbitIdleCycles(roll: number): number {
  return clampRoll(roll) < 0.5 ? 1 : 2;
}

/** Where an action moves the eye pair, in viewBox units; `(0, 0)` for the smile. */
export function rabbitIdleLook(action: RabbitAction): { x: number; y: number } {
  const x = RABBIT_LOOK_MAX_X * RABBIT_LOOK_REACH;
  const y = RABBIT_LOOK_MAX_Y * RABBIT_LOOK_REACH;
  switch (action) {
    case "look-left":
      return { x: -x, y: 0 };
    case "look-right":
      return { x, y: 0 };
    case "look-up":
      return { x: 0, y: -y };
    case "look-down":
      return { x: 0, y };
    default:
      return { x: 0, y: 0 };
  }
}

/** How long a pose holds. */
export function rabbitIdleHoldMs(action: RabbitAction): number {
  return action === "smile" ? RABBIT_SMILE_HOLD_MS : RABBIT_LOOK_HOLD_MS;
}

export interface RabbitGazePoint {
  x: number;
  y: number;
}

/**
 * Time in ms for the eyes to move from `from` to `to`. Returns 0 when already
 * at the target (within 0.01 viewBox units) so a settled target starts no
 * pointless tween.
 */
export function rabbitGazeDurationMs(from: RabbitGazePoint, to: RabbitGazePoint): number {
  const distance = Math.hypot(to.x - from.x, to.y - from.y);
  if (!Number.isFinite(distance) || distance < 0.01) return 0;
  const scaled = 160 + distance * 28;
  return Math.min(RABBIT_GAZE_TRAVEL_MAX_MS, Math.max(RABBIT_GAZE_TRAVEL_MIN_MS, scaled));
}

/**
 * Duration and easing curve for a pointer-driven retarget from `from` to
 * `target`. A large switch (left → right, a pointer warp) takes 180–300ms on
 * an ease-in-out curve so the eyes visibly cross the space between. A small
 * tracking step takes 100–180ms on ease-out, which keeps non-zero initial
 * velocity across frequent `pointermove` events so the eyes never crawl.
 */
export function rabbitPointerGazePlan(
  from: RabbitGazePoint,
  target: RabbitGazePoint,
): { durationMs: number; curve: "inout" | "out" } {
  const distance = Math.hypot(target.x - from.x, target.y - from.y);
  if (!Number.isFinite(distance) || distance < 0.01) return { durationMs: 0, curve: "inout" };
  if (distance > RABBIT_POINTER_JUMP_UNITS) {
    const durationMs = Math.min(RABBIT_POINTER_TRAVEL_MAX_MS, Math.max(180, 60 + distance * 24));
    return { durationMs, curve: "inout" };
  }
  return { durationMs: Math.min(180, Math.max(100, 60 + distance * 35)), curve: "out" };
}

/** Smooth ease-in-out for deliberate eye travel; `out` keeps initial velocity for retargets. */
function rabbitGazeEase(k: number, curve: "inout" | "out"): number {
  if (k <= 0) return 0;
  if (k >= 1) return 1;
  if (curve === "out") return 1 - Math.pow(1 - k, 3);
  return k < 0.5 ? 4 * k * k * k : 1 - Math.pow(-2 * k + 2, 3) / 2;
}

/**
 * Position (and completion flag) of a position-to-position gaze tween. Because
 * `from` and `to` both lie inside the glance clamp box (convex), every point on
 * the segment stays inside `RABBIT_LOOK_MAX_X` / `_Y` without extra clamping.
 */
export function rabbitGazeAt(
  from: RabbitGazePoint,
  to: RabbitGazePoint,
  elapsedMs: number,
  durationMs: number,
  curve: "inout" | "out" = "inout",
): RabbitGazePoint & { done: boolean } {
  if (!(durationMs > 0) || !Number.isFinite(elapsedMs) || elapsedMs >= durationMs) {
    return { x: to.x, y: to.y, done: true };
  }
  if (elapsedMs <= 0) return { x: from.x, y: from.y, done: false };
  const k = rabbitGazeEase(elapsedMs / durationMs, curve);
  return {
    x: from.x + (to.x - from.x) * k,
    y: from.y + (to.y - from.y) * k,
    done: false,
  };
}
