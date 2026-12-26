/**
 * The pure half of `utils/rabbitIdle.ts`: the idle face's action table. The
 * DOM driver (`hooks/useRabbitIdle.ts`) needs a document the vitest config
 * deliberately does not provide, and the tray scheduler in
 * `src-tauri/src/platform/macos/status_bar.rs` is asserted on the Rust side
 * against the same numbers.
 */
import { describe, expect, it } from "vitest";
import {
  RABBIT_BLINK_CYCLE_MS,
  RABBIT_GAZE_TRAVEL_MAX_MS,
  RABBIT_GAZE_TRAVEL_MIN_MS,
  RABBIT_IDLE_ACTIONS,
  RABBIT_LOOK_MAX_X,
  RABBIT_LOOK_MAX_Y,
  RABBIT_POINTER_JUMP_UNITS,
  RABBIT_POINTER_TRAVEL_MAX_MS,
  pickRabbitIdleAction,
  rabbitGazeAt,
  rabbitGazeDurationMs,
  rabbitIdleCycles,
  rabbitIdleHoldMs,
  rabbitIdleLook,
  rabbitPointerGazePlan,
} from "./rabbitIdle";

describe("pickRabbitIdleAction", () => {
  it("reaches every look once, in table order", () => {
    const picked = RABBIT_IDLE_ACTIONS.map((_, i) =>
      pickRabbitIdleAction((i + 0.5) / RABBIT_IDLE_ACTIONS.length),
    );
    expect(picked).toEqual([...RABBIT_IDLE_ACTIONS]);
    // The four spellings the tray scheduler shares.
    expect(new Set(picked).size).toBe(4);
    expect(picked).toEqual(["look-left", "look-right", "look-up", "look-down"]);
  });

  it("never rolls the smile — it answers a moment, not the clock", () => {
    for (let roll = 0; roll < 1; roll += 0.01) {
      expect(pickRabbitIdleAction(roll)).not.toBe("smile");
    }
  });

  it("clamps a roll at both ends instead of reading past the table", () => {
    expect(pickRabbitIdleAction(0)).toBe(RABBIT_IDLE_ACTIONS[0]);
    expect(pickRabbitIdleAction(0.999999)).toBe(RABBIT_IDLE_ACTIONS[RABBIT_IDLE_ACTIONS.length - 1]);
    expect(pickRabbitIdleAction(1)).toBe(RABBIT_IDLE_ACTIONS[RABBIT_IDLE_ACTIONS.length - 1]);
    expect(pickRabbitIdleAction(-0.4)).toBe(RABBIT_IDLE_ACTIONS[0]);
    expect(pickRabbitIdleAction(Number.NaN)).toBe(RABBIT_IDLE_ACTIONS[0]);
  });
});

describe("rabbitIdleCycles", () => {
  it("waits one or two blink cadences, never zero", () => {
    expect(rabbitIdleCycles(0)).toBe(1);
    expect(rabbitIdleCycles(0.4999)).toBe(1);
    expect(rabbitIdleCycles(0.5)).toBe(2);
    expect(rabbitIdleCycles(0.9999)).toBe(2);
    expect(rabbitIdleCycles(Number.NaN)).toBe(1);
    // 4.6s or 9.2s — the gap the tray scheduler keeps too.
    expect(RABBIT_BLINK_CYCLE_MS * 1).toBe(4600);
    expect(RABBIT_BLINK_CYCLE_MS * 2).toBe(9200);
  });
});

describe("rabbitIdleLook", () => {
  it("looks the right way on each axis and stays inside the clamp", () => {
    expect(rabbitIdleLook("look-left")).toEqual({ x: -RABBIT_LOOK_MAX_X * 0.9, y: 0 });
    expect(rabbitIdleLook("look-right")).toEqual({ x: RABBIT_LOOK_MAX_X * 0.9, y: 0 });
    expect(rabbitIdleLook("look-up")).toEqual({ x: 0, y: -RABBIT_LOOK_MAX_Y * 0.9 });
    expect(rabbitIdleLook("look-down")).toEqual({ x: 0, y: RABBIT_LOOK_MAX_Y * 0.9 });
    expect(rabbitIdleLook("smile")).toEqual({ x: 0, y: 0 });
    for (const action of RABBIT_IDLE_ACTIONS) {
      const { x, y } = rabbitIdleLook(action);
      expect(Math.abs(x)).toBeLessThanOrEqual(RABBIT_LOOK_MAX_X);
      expect(Math.abs(y)).toBeLessThanOrEqual(RABBIT_LOOK_MAX_Y);
      // One axis at a time: a look is a glance, never a diagonal.
      expect(x === 0 || y === 0).toBe(true);
    }
  });
});

describe("rabbitIdleHoldMs", () => {
  it("holds a look briefly and a smile longer", () => {
    expect(rabbitIdleHoldMs("look-left")).toBe(800);
    expect(rabbitIdleHoldMs("smile")).toBe(1200);
    expect(rabbitIdleHoldMs("smile")).toBeGreaterThan(rabbitIdleHoldMs("look-up"));
  });
});

describe("rabbitGazeDurationMs", () => {
  it("scales travel time with distance and gives a full left-to-right sweep ~420ms", () => {
    const left = rabbitIdleLook("look-left");
    const right = rabbitIdleLook("look-right");
    const sweep = rabbitGazeDurationMs(left, right);
    expect(sweep).toBeGreaterThanOrEqual(400);
    expect(sweep).toBeLessThanOrEqual(RABBIT_GAZE_TRAVEL_MAX_MS);
    expect(rabbitGazeDurationMs({ x: 0, y: 0 }, { x: 4.68, y: 0 })).toBeGreaterThanOrEqual(270);
    expect(rabbitGazeDurationMs({ x: 0, y: 0 }, { x: 0.4, y: 0 })).toBe(RABBIT_GAZE_TRAVEL_MIN_MS);
    expect(rabbitGazeDurationMs({ x: -50, y: 0 }, { x: 50, y: 0 })).toBe(RABBIT_GAZE_TRAVEL_MAX_MS);
  });

  it("returns 0 when already at the target so settled eyes never re-tween", () => {
    expect(rabbitGazeDurationMs({ x: 1.2, y: -0.8 }, { x: 1.2, y: -0.8 })).toBe(0);
    expect(rabbitGazeDurationMs({ x: 1.2, y: -0.8 }, { x: 1.205, y: -0.8 })).toBe(0);
  });
});

describe("rabbitGazeAt", () => {
  const from = rabbitIdleLook("look-left");
  const to = rabbitIdleLook("look-right");
  const duration = rabbitGazeDurationMs(from, to);

  it("travels left → right from the current position without a first-frame jump", () => {
    expect(rabbitGazeAt(from, to, 0, duration)).toEqual({ x: from.x, y: from.y, done: false });
    const firstFrame = rabbitGazeAt(from, to, 16, duration);
    expect(firstFrame.done).toBe(false);
    // Still on the left side: no snap back to (0, 0) and no dash to the right.
    expect(firstFrame.x).toBeLessThan(-4.5);
    expect(firstFrame.x).toBeGreaterThanOrEqual(from.x);
    expect(Math.abs(firstFrame.x - from.x)).toBeLessThan(0.05);
  });

  it("crosses the centre midway, advances monotonically, and lands exactly", () => {
    const mid = rabbitGazeAt(from, to, duration / 2, duration);
    expect(mid.x).toBeCloseTo(0, 6);
    expect(mid.done).toBe(false);

    let prevX = from.x;
    for (let i = 1; i <= 100; i++) {
      const s = rabbitGazeAt(from, to, (duration * i) / 100, duration);
      expect(s.x).toBeGreaterThanOrEqual(prevX - 1e-9);
      expect(Math.abs(s.x)).toBeLessThanOrEqual(RABBIT_LOOK_MAX_X);
      prevX = s.x;
    }
    expect(rabbitGazeAt(from, to, duration, duration)).toEqual({ x: to.x, y: to.y, done: true });
    expect(rabbitGazeAt(from, to, duration + 500, duration)).toEqual({
      x: to.x,
      y: to.y,
      done: true,
    });
  });

  it("keeps diagonal travel inside the convex clamp and handles zero duration", () => {
    const a = { x: -RABBIT_LOOK_MAX_X, y: -RABBIT_LOOK_MAX_Y };
    const b = { x: RABBIT_LOOK_MAX_X, y: RABBIT_LOOK_MAX_Y };
    for (let i = 0; i <= 50; i++) {
      const s = rabbitGazeAt(a, b, i * 4, 200);
      expect(Math.abs(s.x)).toBeLessThanOrEqual(RABBIT_LOOK_MAX_X);
      expect(Math.abs(s.y)).toBeLessThanOrEqual(RABBIT_LOOK_MAX_Y);
    }
    expect(rabbitGazeAt(a, b, 0, 0)).toEqual({ x: b.x, y: b.y, done: true });
  });
});

describe("rabbitPointerGazePlan", () => {
  it("gives a left-to-right pointer jump a visible ease-in-out travel instead of a lurch", () => {
    const left = { x: -RABBIT_LOOK_MAX_X, y: 0 };
    const right = { x: RABBIT_LOOK_MAX_X, y: 0 };
    const plan = rabbitPointerGazePlan(left, right);
    expect(plan.curve).toBe("inout");
    expect(plan.durationMs).toBeGreaterThanOrEqual(180);
    expect(plan.durationMs).toBeLessThanOrEqual(RABBIT_POINTER_TRAVEL_MAX_MS);

    // Simulate one 60Hz frame after the switch: still near the left edge.
    const frame1 = rabbitGazeAt(left, right, 16, plan.durationMs, plan.curve);
    expect(frame1.x).toBeLessThan(-4.5);
    // Mid-travel passes the centre of the face.
    const mid = rabbitGazeAt(left, right, plan.durationMs / 2, plan.durationMs, plan.curve);
    expect(mid.x).toBeCloseTo(0, 6);
  });

  it("uses non-stalling ease-out tracking for small follow steps and returns 0 at rest", () => {
    const small = rabbitPointerGazePlan({ x: 0, y: 0 }, { x: 1, y: 0 });
    expect(small.curve).toBe("out");
    expect(small.durationMs).toBeGreaterThanOrEqual(100);
    expect(small.durationMs).toBeLessThanOrEqual(180);

    // Repeated 60Hz retargets with ease-out keep advancing (never stall near 0).
    let pos = { x: 0, y: 0 };
    const target = { x: 1.5, y: 0 };
    for (let i = 0; i < 12; i++) {
      const step = rabbitPointerGazePlan(pos, target);
      const next = rabbitGazeAt(pos, target, 16, step.durationMs, step.curve);
      if (target.x - pos.x >= 0.01) {
        // Progress is proportional to the remaining gap (never stalls mid-way).
        expect(next.x).toBeGreaterThan(pos.x);
      } else {
        // Within 0.01 units (0.015px) it lands on the exact target once and rests.
        expect(next.x).toBe(target.x);
      }
      pos = { x: next.x, y: next.y };
    }
    expect(pos.x).toBe(target.x);

    expect(rabbitPointerGazePlan({ x: 1, y: 1 }, { x: 1, y: 1 }).durationMs).toBe(0);
    expect(RABBIT_POINTER_JUMP_UNITS).toBeGreaterThan(0);
  });
});
