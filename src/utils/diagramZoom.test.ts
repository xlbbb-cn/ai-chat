/**
 * A figure card's zoom is a small piece of arithmetic, and every rule it must
 * keep is checked here without a DOM: the point under the pointer stays under
 * the pointer, the drawing never leaves the card, and the clamps hold at both
 * ends of the range.
 */
import { describe, expect, it } from "vitest";
import {
  HOME_VIEW,
  MAX_ZOOM,
  MIN_ZOOM,
  ZoomMemory,
  clampPan,
  clampZoom,
  zoomAround,
  zoomPercent,
} from "./diagramZoom";

const near = (actual: number, expected: number, epsilon = 1e-9): void => {
  expect(Math.abs(actual - expected)).toBeLessThan(epsilon);
};

describe("clampZoom", () => {
  it("keeps a level inside the range and returns 1 for a non-number", () => {
    expect(clampZoom(2)).toBe(2);
    expect(clampZoom(99)).toBe(MAX_ZOOM);
    expect(clampZoom(0.01)).toBe(MIN_ZOOM);
    expect(clampZoom(Number.NaN)).toBe(1);
  });
});

describe("zoomAround", () => {
  it("keeps the anchor point where it is on screen", () => {
    const anchor = { x: 120, y: 40 };
    const before = { zoom: 1, x: 30, y: -10 };
    const after = zoomAround(before, 2, anchor);
    expect(after.zoom).toBe(2);
    // The anchor is a screen position: the content point that sat there
    // before (`p`) must land there again after the zoom.
    const px = (anchor.x - before.x) / before.zoom;
    const py = (anchor.y - before.y) / before.zoom;
    near(px * after.zoom + after.x, anchor.x);
    near(py * after.zoom + after.y, anchor.y);
  });

  it("does not move the view when the zoom is already at its limit", () => {
    const view = { zoom: MAX_ZOOM, x: -50, y: -20 };
    const after = zoomAround(view, MAX_ZOOM * 2, { x: 10, y: 10 });
    expect(after).toEqual(view);
  });

  it("zooming out to 100% from a centred view restores the home pan", () => {
    // Start from home, zoom in at the centre, then back out: the pan is gone.
    const centre = { x: 200, y: 150 };
    const view = zoomAround(HOME_VIEW, 2, centre);
    const back = zoomAround(view, 1, centre);
    near(back.x, 0);
    near(back.y, 0);
  });
});

describe("clampPan", () => {
  const viewport = { width: 300, height: 200 };
  const content = { width: 600, height: 400 };

  it("stops the drawing at the viewport's edges", () => {
    const clamped = clampPan({ zoom: 1, x: 500, y: 500 }, viewport, content);
    expect(clamped.x).toBe(0);
    expect(clamped.y).toBe(0);
    const far = clampPan({ zoom: 1, x: -5000, y: -5000 }, viewport, content);
    expect(far.x).toBe(viewport.width - content.width);
    expect(far.y).toBe(viewport.height - content.height);
  });

  it("centres content that is smaller than the viewport", () => {
    const small = { width: 100, height: 50 };
    const clamped = clampPan({ zoom: 1, x: 999, y: -999 }, viewport, small);
    expect(clamped.x).toBe((viewport.width - small.width) / 2);
    expect(clamped.y).toBe((viewport.height - small.height) / 2);
  });

  it("measures the content at the current zoom", () => {
    // At 2x the content is 1200x800, so it can move 900px to the left.
    const clamped = clampPan({ zoom: 2, x: -5000, y: 0 }, viewport, content);
    expect(clamped.x).toBe(viewport.width - content.width * 2);
  });

  it("keeps the content inside the padded box, not the border box", () => {
    // 12px of padding all round: the room is 276x176, so the drawing may
    // move 12px right and 324px left of the viewport's origin.
    const insets = { top: 12, right: 12, bottom: 12, left: 12 };
    const right = clampPan({ zoom: 1, x: 500, y: 500 }, viewport, content, insets);
    expect(right.x).toBe(12);
    expect(right.y).toBe(12);
    const left = clampPan({ zoom: 1, x: -5000, y: -5000 }, viewport, content, insets);
    expect(left.x).toBe(12 + (viewport.width - 24) - content.width);
    expect(left.y).toBe(12 + (viewport.height - 24) - content.height);
    // Content that fits is centred in the padded room.
    const small = { width: 100, height: 50 };
    const centred = clampPan({ zoom: 1, x: 0, y: 0 }, viewport, small, insets);
    expect(centred.x).toBe(12 + ((viewport.width - 24) - small.width) / 2);
  });
});

describe("zoomPercent", () => {
  it("prints a step as a round percentage", () => {
    expect(zoomPercent(1.25 * 1.24999999)).toBe(156);
    expect(zoomPercent(0.5)).toBe(50);
  });
});

describe("ZoomMemory", () => {
  it("answers 1 for a diagram that was never zoomed", () => {
    expect(new ZoomMemory(4).read("a")).toBe(1);
  });

  it("keeps the level a card was last left at", () => {
    const memory = new ZoomMemory(4);
    memory.write("a", 2);
    expect(memory.read("a")).toBe(2);
    memory.write("a", 0.5);
    expect(memory.read("a")).toBe(0.5);
  });

  it("forgets a card that went back to 100%", () => {
    const memory = new ZoomMemory(4);
    memory.write("a", 2);
    memory.write("a", 1);
    expect(memory.read("a")).toBe(1);
    // The entry is dropped, not kept as a 1: a memory of 48 entries is not
    // filled by diagrams the user reset.
    memory.write("b", 1);
    memory.write("c", 3);
    memory.write("d", 3);
    memory.write("e", 3);
    memory.write("f", 3);
    memory.write("g", 3);
    // Four slots: b took none, so c is the oldest of five and goes first —
    // had b's reset stayed as an entry, a would have been the one to go.
    expect(memory.read("c")).toBe(1);
    expect(memory.read("g")).toBe(3);
  });

  it("evicts the least recently written level past its limit", () => {
    const memory = new ZoomMemory(2);
    memory.write("a", 2);
    memory.write("b", 3);
    memory.write("c", 4);
    expect(memory.read("a")).toBe(1);
    expect(memory.read("b")).toBe(3);
    // Writing b again makes a the oldest, not b.
    memory.write("b", 3);
    memory.write("d", 3);
    expect(memory.read("b")).toBe(3);
    expect(memory.read("c")).toBe(1);
  });
});
