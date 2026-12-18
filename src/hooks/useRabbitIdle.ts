import { useEffect, type RefObject } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  RABBIT_ACTION_FALL_MS,
  RABBIT_ACTION_RISE_MS,
  RABBIT_BLINK_CYCLE_MS,
  RABBIT_LOOK_MAX_X,
  RABBIT_LOOK_MAX_Y,
  RABBIT_POINTER_QUIET_MS,
  pickRabbitIdleAction,
  rabbitIdleCycles,
  rabbitIdleHoldMs,
  rabbitIdleLook,
  type RabbitAction,
} from "../utils/rabbitIdle";

/** Distance from the face at which the pointer glance reaches its clamp —
 *  1.75× the 96px face, the same feel the 48px face had at 84px. */
const GLANCE_RANGE_PX = 168;

/**
 * The events that precede a smile on the homepage face — a conversation
 * starting or settling, and a gate (an approval, a `todos ask` question)
 * needing the user. `App.tsx` listens to the same three for its own state;
 * these listeners only smile.
 */
const SMILE_EVENTS = ["turn-state", "confirm-required", "todo-ask"] as const;

/** `--t-ease` in JS: the character of `cubic-bezier(0.25, 1, 0.5, 1)`. The tween
 *  drives SVG attributes, which no CSS transition can interpolate, so the
 *  ease-out shape is evaluated here instead. */
const ease = (t: number) => 1 - (1 - t) ** 3;

interface IdleRun {
  name: RabbitAction;
  start: number;
  hold: number;
  look: { x: number; y: number };
}

/**
 * The empty-state face's idle drivers, in one DOM writer:
 *
 * - the **pointer glance** — the eye pair slides toward the cursor, clamped
 *   (`RABBIT_LOOK_MAX_X` / `_Y` of the 64-unit viewBox) so the eyes never leave
 *   the head, and re-centres when the pointer leaves the window;
 * - a **random look** every one or two blink cadences (`utils/rabbitIdle` holds
 *   the table) — left / right / up / down; the smile is never rolled;
 * - the **smile on a moment** — a conversation starting or settling
 *   (`turn-state`), a gate needing the user (`confirm-required`, `todo-ask`),
 *   and the window regaining focus. The menu bar icon smiles on the same
 *   moments, plus the pointer arriving on it; the face has no mouth — the two
 *   tall eyes cross-fade into upward arcs (`rabbit-hop-eye-smile`).
 *
 * All of it writes straight onto the group's SVG `transform` (user units) and
 * the eyes' `style.opacity` instead of into state: the pointer fires far too
 * often and an action runs per frame, both would re-render the tree.
 *
 * The nodes are looked up on every write, never cached across frames. The face
 * swaps its own wrapper — the decorative `<div>` becomes the action `<button>`
 * as soon as the config reports `self_evolution_mode` — and React remounts the
 * SVG with it, so a node captured when this effect attached keeps receiving a
 * perfectly clamped glance that nothing draws. That is exactly how the eyes
 * stood still while every value computed was right.
 *
 * The pointer outranks a look: a pointer move cancels one in flight and hands
 * the eyes back to the glance, and a look is not started while the pointer has
 * moved within `RABBIT_POINTER_QUIET_MS` or is still inside the window. A
 * triggered smile interrupts a look in flight (the pair goes back to the
 * pointer's place first) and plays regardless of the pointer — it does not
 * move the eye pair. A second trigger while it is already smiling restarts
 * the hold.
 */
export function useRabbitIdle(opts: {
  /** The `.rabbit-hop` element that hosts the face. */
  hostRef: RefObject<HTMLDivElement | null>;
  /** The face is on screen and awake: the empty state, no nap running. */
  active: boolean;
  /**
   * Re-runs the effect when the face's own branch is remounted (the
   * `<div>` → `<button>` swap driven by `self_evolution_mode`).
   */
  remountKey: unknown;
}) {
  const { hostRef, active, remountKey } = opts;
  useEffect(() => {
    if (!active) return;
    // A decorative motion: with reduced motion on, the eyes simply stay put.
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const host = hostRef.current;
    if (!host) return;

    /** The eye pair as it exists in the DOM *now* — see the note above. */
    const eyesNow = () => host.querySelector<SVGGElement>(".rabbit-hop-eyes");
    const ellipsesNow = () => host.querySelectorAll<SVGEllipseElement>(".rabbit-hop-eye");
    const arcsNow = () => host.querySelectorAll<SVGPathElement>(".rabbit-hop-eye-smile");
    if (!eyesNow()) return;

    let pointerFrame = 0;
    let actionFrame = 0;
    let action: IdleRun | null = null;
    let due = 0;
    let pointerX = 0;
    let pointerY = 0;
    let pointerAt = Number.NEGATIVE_INFINITY;
    let pointerInside = false;
    let pointerLook = { x: 0, y: 0 };

    const place = (x: number, y: number) => {
      eyesNow()?.setAttribute("transform", `translate(${x.toFixed(2)} ${y.toFixed(2)})`);
    };

    /** Smile progress 0..1: the tall eyes fade out as the upward arcs fade in
     *  — one cross-fade, both halves written as inline opacity rather than a
     *  class, so a React re-render of the SVG cannot wipe it mid-tween. */
    const setSmile = (p: number) => {
      const eyes = p > 0 ? (1 - p).toFixed(3) : "";
      const arcs = p > 0 ? p.toFixed(3) : "";
      ellipsesNow().forEach((eye) => {
        eye.style.opacity = eyes;
      });
      arcsNow().forEach((arc) => {
        arc.style.opacity = arcs;
      });
    };

    const stopAction = () => {
      if (actionFrame) {
        window.cancelAnimationFrame(actionFrame);
        actionFrame = 0;
      }
      action = null;
    };

    // ── Pointer glance ──────────────────────────────────────────────────────
    const flush = () => {
      pointerFrame = 0;
      const rect = host.getBoundingClientRect();
      const dx = pointerX - (rect.left + rect.width / 2);
      const dy = pointerY - (rect.top + rect.height / 2);
      const distance = Math.hypot(dx, dy);
      if (distance < 1) {
        pointerLook = { x: 0, y: 0 };
      } else {
        const reach = Math.min(1, distance / GLANCE_RANGE_PX);
        pointerLook = {
          x: (dx / distance) * reach * RABBIT_LOOK_MAX_X,
          y: (dy / distance) * reach * RABBIT_LOOK_MAX_Y,
        };
      }
      place(pointerLook.x, pointerLook.y);
    };

    // ── Action tween ────────────────────────────────────────────────────────
    /** The eye pair's resting place when no action is running: where the
     *  pointer left it while it sits inside the window, the centre otherwise. */
    const settle = () => {
      setSmile(0);
      place(pointerInside ? pointerLook.x : 0, pointerInside ? pointerLook.y : 0);
    };

    const step = (now: number) => {
      actionFrame = 0;
      if (!action) return;
      const elapsed = now - action.start;
      const holdEnd = RABBIT_ACTION_RISE_MS + action.hold;
      const total = holdEnd + RABBIT_ACTION_FALL_MS;
      if (elapsed >= total) {
        stopAction();
        settle();
        return;
      }
      const p =
        elapsed < RABBIT_ACTION_RISE_MS
          ? ease(elapsed / RABBIT_ACTION_RISE_MS)
          : elapsed < holdEnd
            ? 1
            : 1 - ease((elapsed - holdEnd) / RABBIT_ACTION_FALL_MS);
      if (action.name === "smile") setSmile(p);
      else place(action.look.x * p, action.look.y * p);
      actionFrame = window.requestAnimationFrame(step);
    };

    const play = (name: RabbitAction) => {
      stopAction();
      action = {
        name,
        start: performance.now(),
        hold: rabbitIdleHoldMs(name),
        look: rabbitIdleLook(name),
      };
      actionFrame = window.requestAnimationFrame(step);
    };

    /** A smile on cue. It interrupts a look in flight — the pair goes back to
     *  the pointer's place first — and a trigger while it is already smiling
     *  restarts the hold instead of fading the arcs out and in again. */
    const triggerSmile = () => {
      if (action) {
        if (action.name === "smile") {
          action.start = performance.now() - RABBIT_ACTION_RISE_MS;
          return;
        }
        stopAction();
        settle();
      }
      play("smile");
    };

    /** Roll once per blink cadence: one or two cadences later, play a look
     *  — unless the pointer owns the eyes right now. */
    const plan = () => {
      due = window.setTimeout(
        () => {
          due = 0;
          const quiet =
            !pointerInside || performance.now() - pointerAt >= RABBIT_POINTER_QUIET_MS;
          if (quiet) play(pickRabbitIdleAction(Math.random()));
          plan();
        },
        rabbitIdleCycles(Math.random()) * RABBIT_BLINK_CYCLE_MS,
      );
    };

    // ── Events ──────────────────────────────────────────────────────────────
    const onPointerMove = (event: PointerEvent) => {
      pointerX = event.clientX;
      pointerY = event.clientY;
      pointerAt = performance.now();
      pointerInside = true;
      // A look in flight would fight the glance it just wrote; a smile does
      // not touch the transform, so it finishes on its own.
      if (action && action.name !== "smile") {
        stopAction();
        setSmile(0);
      }
      if (!pointerFrame) pointerFrame = window.requestAnimationFrame(flush);
    };

    /** Leaving the window (no `relatedTarget`) rather than the face: the eyes
     *  go back to centre instead of freezing at the last edge they reached. */
    const onPointerOut = (event: PointerEvent) => {
      if (event.relatedTarget) return;
      pointerInside = false;
      pointerAt = Number.NEGATIVE_INFINITY;
      pointerLook = { x: 0, y: 0 };
      // A tween in flight settles on the centre by itself (pointerInside is
      // false by then); with none running, the eyes return now.
      if (!action) place(0, 0);
    };

    const resetPose = () => {
      if (pointerFrame) {
        window.cancelAnimationFrame(pointerFrame);
        pointerFrame = 0;
      }
      stopAction();
      pointerInside = false;
      pointerAt = Number.NEGATIVE_INFINITY;
      pointerLook = { x: 0, y: 0 };
      setSmile(0);
      place(0, 0);
    };

    // The window regaining focus is one of the smile moments; `blur` below
    // still re-centres. The conversation's own moments arrive as backend
    // events — `listen` resolves asynchronously and may only be torn down
    // after the effect already ended, so a late unlisten is applied at once.
    const onFocus = () => triggerSmile();
    let dropped = false;
    const unlisten: Array<() => void> = [];
    for (const name of SMILE_EVENTS) {
      void listen(name, () => triggerSmile())
        .then((off) => {
          if (dropped) off();
          else unlisten.push(off);
        })
        .catch(() => {});
    }

    window.addEventListener("pointermove", onPointerMove, { passive: true });
    window.addEventListener("pointerout", onPointerOut, { passive: true });
    window.addEventListener("blur", resetPose);
    window.addEventListener("focus", onFocus);
    plan();
    return () => {
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerout", onPointerOut);
      window.removeEventListener("blur", resetPose);
      window.removeEventListener("focus", onFocus);
      dropped = true;
      for (const off of unlisten.splice(0)) off();
      if (due) window.clearTimeout(due);
      due = 0;
      // Cancels the pending frames and re-centres whatever group is live now:
      // unmounting or swapping the face must not leave the eyes parked at the
      // edge they last reached, nor the smiling arcs drawn on a sleeping face.
      resetPose();
    };
  }, [active, remountKey, hostRef]);
}
