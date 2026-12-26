import { useEffect, type RefObject } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  RABBIT_ACTION_FALL_MS,
  RABBIT_ACTION_RISE_MS,
  RABBIT_BLINK_CYCLE_MS,
  RABBIT_LOOK_HOLD_MS,
  RABBIT_LOOK_MAX_X,
  RABBIT_LOOK_MAX_Y,
  RABBIT_POINTER_QUIET_MS,
  RABBIT_SMILE_HOLD_MS,
  pickRabbitIdleAction,
  rabbitGazeAt,
  rabbitGazeDurationMs,
  rabbitIdleCycles,
  rabbitIdleLook,
  rabbitPointerGazePlan,
  type RabbitGazePoint,
  type RabbitIdleAction,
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

interface GazeTween {
  from: RabbitGazePoint;
  to: RabbitGazePoint;
  start: number;
  duration: number;
  curve: "inout" | "out";
}

interface LookRun {
  phase: "in" | "hold" | "out";
  holdUntil: number;
}

interface SmileTween {
  from: number;
  to: number;
  start: number;
  duration: number;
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
 * Every position change is a position-to-position tween from `pos` — the
 * coordinates last written to the DOM — never a proportion from `(0, 0)`. A
 * left-to-right look therefore crosses the face in one continuous motion over
 * a distance-scaled duration instead of snapping back to the centre first, and
 * interruptions (pointer move, window leave, smile cue) glide from wherever
 * the eyes currently are.
 *
 * One self-stopping `requestAnimationFrame` loop advances the position tween,
 * the look phase machine and the smile cross-fade together. All of it writes
 * straight onto the group's SVG `transform` (user units) and the eyes' /
 * arcs' inline `style.opacity` rather than into React state: the pointer fires
 * far too often and motion runs per frame, both would re-render the tree.
 *
 * The nodes are looked up on every write, never cached across frames. The face
 * swaps its own wrapper — the decorative `<div>` becomes the action `<button>`
 * as soon as the config reports `self_evolution_mode` — and React remounts the
 * SVG with it, so a node captured when this effect attached keeps receiving a
 * perfectly clamped glance that nothing draws.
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

    let raf = 0;
    let due = 0;
    let pointerX = 0;
    let pointerY = 0;
    let pointerAt = Number.NEGATIVE_INFINITY;
    let pointerInside = false;
    let pointerLook: RabbitGazePoint = { x: 0, y: 0 };

    // Current rendered gaze position and the single active position tween.
    const pos: RabbitGazePoint = { x: 0, y: 0 };
    let gazeTween: GazeTween | null = null;
    let look: LookRun | null = null;

    // Smile cross-fade state (0 = tall eyes, 1 = upward arcs) and its hold.
    let smileNow = 0;
    let smileTween: SmileTween | null = null;
    let smileHoldUntil = 0;

    const place = (x: number, y: number) => {
      pos.x = x;
      pos.y = y;
      eyesNow()?.setAttribute("transform", `translate(${x.toFixed(2)} ${y.toFixed(2)})`);
    };

    /** Both halves written as inline opacity so a React re-render of the SVG
     *  cannot wipe the cross-fade mid-tween. */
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

    /** Where the eye pair rests when no look is running: the pointer's gaze
     *  while it sits inside the window, the centre otherwise. */
    const settleTarget = (): RabbitGazePoint =>
      pointerInside ? { x: pointerLook.x, y: pointerLook.y } : { x: 0, y: 0 };

    const computePointerLook = (clientX: number, clientY: number): RabbitGazePoint => {
      const rect = host.getBoundingClientRect();
      const dx = clientX - (rect.left + rect.width / 2);
      const dy = clientY - (rect.top + rect.height / 2);
      const distance = Math.hypot(dx, dy);
      if (distance < 1) return { x: 0, y: 0 };
      const reach = Math.min(1, distance / GLANCE_RANGE_PX);
      return {
        x: (dx / distance) * reach * RABBIT_LOOK_MAX_X,
        y: (dy / distance) * reach * RABBIT_LOOK_MAX_Y,
      };
    };

    /** Retargets from `pos` — the eyes' current position — to `to`. Returns
     *  true when a tween is running, false when `to` was reached at once. */
    const startGaze = (
      to: RabbitGazePoint,
      duration: number,
      curve: "inout" | "out",
      now: number,
    ): boolean => {
      if (!(duration > 0)) {
        gazeTween = null;
        place(to.x, to.y);
        return false;
      }
      gazeTween = {
        from: { x: pos.x, y: pos.y },
        to: { x: to.x, y: to.y },
        start: now,
        duration,
        curve,
      };
      ensureLoop();
      return true;
    };

    const tick = (now: number) => {
      raf = 0;

      // 1. Position tween: position-to-position, never origin-relative.
      if (gazeTween) {
        const step = rabbitGazeAt(
          gazeTween.from,
          gazeTween.to,
          now - gazeTween.start,
          gazeTween.duration,
          gazeTween.curve,
        );
        place(step.x, step.y);
        if (step.done) {
          gazeTween = null;
          if (look && look.phase === "in") {
            look.phase = "hold";
            look.holdUntil = now + RABBIT_LOOK_HOLD_MS;
          }
        }
      }

      // 2. Idle look phases: travel out → hold → travel back to resting gaze.
      if (look && !gazeTween) {
        if (look.phase === "hold" && now >= look.holdUntil) {
          const target = settleTarget();
          const duration = rabbitGazeDurationMs(pos, target);
          if (startGaze(target, duration, "inout", now)) look.phase = "out";
          else look = null;
        } else if (look.phase === "out") {
          look = null;
        }
      }

      // 3. Smile cross-fade: rise → hold → fall on the current opacity value.
      if (smileTween) {
        const raw = smileTween.duration > 0 ? (now - smileTween.start) / smileTween.duration : 1;
        const k = Math.min(1, Math.max(0, raw));
        const eased = k >= 1 ? 1 : 1 - Math.pow(1 - k, 3);
        smileNow = smileTween.from + (smileTween.to - smileTween.from) * eased;
        if (k >= 1) {
          const finishedTo = smileTween.to;
          smileTween = null;
          if (finishedTo === 1) {
            smileNow = 1;
            smileHoldUntil = now + RABBIT_SMILE_HOLD_MS;
          } else {
            smileNow = 0;
          }
        }
        setSmile(smileNow);
      } else if (smileHoldUntil > 0 && now >= smileHoldUntil) {
        smileHoldUntil = 0;
        smileTween = { from: smileNow, to: 0, start: now, duration: RABBIT_ACTION_FALL_MS };
      }

      // Keep the loop alive only while some motion is unfinished.
      if (gazeTween || look !== null || smileTween || smileHoldUntil > 0) ensureLoop();
    };

    function ensureLoop() {
      if (!raf) raf = window.requestAnimationFrame(tick);
    }

    const startLook = (name: RabbitIdleAction) => {
      const now = performance.now();
      const target = rabbitIdleLook(name);
      const duration = rabbitGazeDurationMs(pos, target);
      look = { phase: "in", holdUntil: 0 };
      if (!startGaze(target, duration, "inout", now)) {
        look.phase = "hold";
        look.holdUntil = now + RABBIT_LOOK_HOLD_MS;
      }
      ensureLoop();
    };

    /** A smile on cue. Interrupting a look glides the eyes back to their
     *  resting place from where they are (never a snap), and a trigger while
     *  already smiling restarts the hold from the current opacity instead of
     *  dipping the arcs out and back in. */
    const triggerSmile = () => {
      const now = performance.now();
      if (look) {
        look = null;
        const target = settleTarget();
        startGaze(target, rabbitGazeDurationMs(pos, target), "inout", now);
      }
      const duration = smileNow >= 0.999 ? 0 : Math.max(60, RABBIT_ACTION_RISE_MS * (1 - smileNow));
      if (duration > 0) {
        smileTween = { from: smileNow, to: 1, start: now, duration };
        smileHoldUntil = 0;
      } else {
        smileTween = null;
        smileNow = 1;
        setSmile(1);
        smileHoldUntil = now + RABBIT_SMILE_HOLD_MS;
      }
      ensureLoop();
    };

    /** Roll once per blink cadence: one or two cadences later, play a look
     *  — unless the pointer owns the eyes right now. */
    const plan = () => {
      due = window.setTimeout(
        () => {
          due = 0;
          const quiet =
            !pointerInside || performance.now() - pointerAt >= RABBIT_POINTER_QUIET_MS;
          if (quiet) startLook(pickRabbitIdleAction(Math.random()));
          plan();
        },
        rabbitIdleCycles(Math.random()) * RABBIT_BLINK_CYCLE_MS,
      );
    };

    // ── Events ──────────────────────────────────────────────────────────────
    const onPointerMove = (event: PointerEvent) => {
      const now = performance.now();
      pointerX = event.clientX;
      pointerY = event.clientY;
      pointerAt = now;
      pointerInside = true;
      pointerLook = computePointerLook(pointerX, pointerY);
      // The pointer outranks a random look, but takes over from the current
      // position rather than teleporting to the cursor. Large jumps (left →
      // right) ease in-out over a visible travel time; small tracking steps
      // ease out without restarting on sub-pixel hand jitter. A smile is a
      // separate opacity cross-fade and finishes on its own.
      look = null;
      const runningOut =
        gazeTween && gazeTween.curve === "out"
          ? Math.hypot(gazeTween.to.x - pointerLook.x, gazeTween.to.y - pointerLook.y)
          : Number.POSITIVE_INFINITY;
      if (runningOut < 0.25) {
        ensureLoop();
        return;
      }
      const planStep = rabbitPointerGazePlan(pos, pointerLook);
      startGaze(pointerLook, planStep.durationMs, planStep.curve, now);
    };

    /** Leaving the window (no `relatedTarget`) rather than the face: glide the
     *  eyes back to centre instead of snapping or freezing at the last edge. */
    const onPointerOut = (event: PointerEvent) => {
      if (event.relatedTarget) return;
      const now = performance.now();
      pointerInside = false;
      pointerAt = Number.NEGATIVE_INFINITY;
      pointerLook = { x: 0, y: 0 };
      look = null;
      startGaze({ x: 0, y: 0 }, rabbitGazeDurationMs(pos, { x: 0, y: 0 }), "inout", now);
    };

    /** Window blur: same smooth return to centre as leaving the window. */
    const onWindowBlur = () => {
      const now = performance.now();
      pointerInside = false;
      pointerAt = Number.NEGATIVE_INFINITY;
      pointerLook = { x: 0, y: 0 };
      look = null;
      startGaze({ x: 0, y: 0 }, rabbitGazeDurationMs(pos, { x: 0, y: 0 }), "inout", now);
    };

    /** Immediate pose reset — reserved for effect teardown / remount so a
     *  sleeping face or remounted SVG never inherits a parked glance. */
    const resetPose = () => {
      if (raf) {
        window.cancelAnimationFrame(raf);
        raf = 0;
      }
      gazeTween = null;
      look = null;
      smileTween = null;
      smileHoldUntil = 0;
      pointerInside = false;
      pointerAt = Number.NEGATIVE_INFINITY;
      pointerLook = { x: 0, y: 0 };
      smileNow = 0;
      setSmile(0);
      place(0, 0);
    };

    // The window regaining focus is one of the smile moments; `blur` above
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
    window.addEventListener("blur", onWindowBlur);
    window.addEventListener("focus", onFocus);
    plan();
    return () => {
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerout", onPointerOut);
      window.removeEventListener("blur", onWindowBlur);
      window.removeEventListener("focus", onFocus);
      dropped = true;
      for (const off of unlisten.splice(0)) off();
      if (due) window.clearTimeout(due);
      due = 0;
      // Immediate reset on unmount / face swap must not leave the eyes parked
      // at the edge they last reached, nor smiling arcs on a sleeping face.
      resetPose();
    };
  }, [active, remountKey, hostRef]);
}
