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
  RABBIT_IDLE_ACTIONS,
  RABBIT_LOOK_MAX_X,
  RABBIT_LOOK_MAX_Y,
  pickRabbitIdleAction,
  rabbitIdleCycles,
  rabbitIdleHoldMs,
  rabbitIdleLook,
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
