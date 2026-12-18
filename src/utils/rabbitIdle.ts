/**
 * The empty-state face's action table — the pure half of
 * `hooks/useRabbitIdle.ts`, mirrored one-for-one by the menu bar icon's
 * scheduler in `src-tauri/src/platform/macos/status_bar.rs` (`TrayAction`).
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

/** The tween into and out of a pose, in ms. */
export const RABBIT_ACTION_RISE_MS = 240;
export const RABBIT_ACTION_FALL_MS = 300;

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
