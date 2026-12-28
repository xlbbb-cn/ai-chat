import { describe, expect, it } from "vitest";

import {
  clampInspectorWidth,
  INSPECTOR_WIDTH_DEFAULT,
  INSPECTOR_WIDTH_MAX,
  INSPECTOR_WIDTH_MIN,
} from "./inspectorWidth";

describe("clampInspectorWidth", () => {
  it("keeps a width inside the 30–80 range and clamps the ends", () => {
    expect(clampInspectorWidth(55)).toBe(55);
    expect(clampInspectorWidth(5)).toBe(INSPECTOR_WIDTH_MIN);
    expect(clampInspectorWidth(95)).toBe(INSPECTOR_WIDTH_MAX);
    expect(clampInspectorWidth(INSPECTOR_WIDTH_MIN)).toBe(INSPECTOR_WIDTH_MIN);
    expect(clampInspectorWidth(INSPECTOR_WIDTH_MAX)).toBe(INSPECTOR_WIDTH_MAX);
  });

  it("falls back to the default when the value is not a usable number", () => {
    expect(clampInspectorWidth(Number.NaN)).toBe(INSPECTOR_WIDTH_DEFAULT);
    expect(clampInspectorWidth(Number.POSITIVE_INFINITY)).toBe(INSPECTOR_WIDTH_MAX);
    expect(clampInspectorWidth(Number.NEGATIVE_INFINITY)).toBe(INSPECTOR_WIDTH_MIN);
  });
});
