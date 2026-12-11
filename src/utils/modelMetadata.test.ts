/**
 * The thinking-depth control lists exactly the depths a model's catalogue
 * entry names — the rule `reasoningDepthSupport` encodes. A model the
 * catalogue does not know offers everything, so a new model works before the
 * catalogue is rebuilt; a stored depth the model does not list is still sent
 * and resolved by the backend, it just has no row in the control.
 */
import { describe, expect, it } from "vitest";
import { reasoningDepthSupport } from "./modelMetadata";
import type { ModelMetadata } from "../types";

function entry(overrides: Partial<ModelMetadata>): ModelMetadata {
  return { model_name: "test-model", supports_reasoning: true, ...overrides };
}

describe("reasoningDepthSupport", () => {
  it("offers exactly the ranks the catalogue lists", () => {
    // No `medium` and no `max` / `xhigh`: those two rows must not be offered.
    const support = reasoningDepthSupport(
      entry({ reasoning_efforts: ["low", "high"] }),
    );
    expect(support).toEqual({
      off: false,
      low: true,
      medium: false,
      high: true,
      max: false,
      known: true,
    });
  });

  it("counts `minimal` as low and `xhigh` as max", () => {
    const support = reasoningDepthSupport(
      entry({ reasoning_efforts: ["minimal", "high", "xhigh"] }),
    );
    expect(support.low).toBe(true);
    expect(support.medium).toBe(false);
    expect(support.max).toBe(true);
  });

  it("offers Off only when the model lists `none` and may stop thinking", () => {
    expect(
      reasoningDepthSupport(entry({ reasoning_efforts: ["none", "low", "high"] })).off,
    ).toBe(true);
    // `reasoning_mandatory`: the request path never asks it to stop.
    expect(
      reasoningDepthSupport(
        entry({ reasoning_efforts: ["none", "low"], reasoning_mandatory: true }),
      ).off,
    ).toBe(false);
    // No `none` at all.
    expect(reasoningDepthSupport(entry({ reasoning_efforts: ["low"] })).off).toBe(false);
  });

  it("gives a toggle model the switch alone", () => {
    const support = reasoningDepthSupport(
      entry({ reasoning_mode: "toggle", reasoning_efforts: ["low", "high"] }),
    );
    expect(support).toEqual({
      off: true,
      low: false,
      medium: false,
      high: false,
      max: false,
      known: true,
    });
  });

  it("enables everything for a model the catalogue does not know", () => {
    expect(reasoningDepthSupport(undefined)).toEqual({
      off: true,
      low: true,
      medium: true,
      high: true,
      max: true,
      known: false,
    });
    // An entry from before the catalogue carried depths.
    expect(reasoningDepthSupport(entry({})).known).toBe(false);
    // A catalogue entry that lists no depth at all (`none` alone).
    expect(reasoningDepthSupport(entry({ reasoning_efforts: ["none"] })).known).toBe(false);
  });

  it("is a per-model answer: each entry is judged on its own list", () => {
    const a = reasoningDepthSupport(entry({ reasoning_efforts: ["high", "low", "max"] }));
    const b = reasoningDepthSupport(entry({ reasoning_efforts: ["none", "low", "high"] }));
    expect(a.medium).toBe(false);
    expect(a.off).toBe(false);
    expect(b.medium).toBe(false);
    expect(b.off).toBe(true);
  });
});
