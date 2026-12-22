import { describe, expect, it } from "vitest";
import { planToolbarLayout, type ToolbarLayoutSlot } from "./toolbarLayout";

/** A foldable entry: label tier and icon tier both measured, foldable by rank. */
function slot(
  key: string,
  fullWidth: number,
  iconWidth: number,
  foldRank: number | null = null,
): ToolbarLayoutSlot {
  return { key, fullWidth, iconWidth, compactable: true, foldRank };
}

/** Fixed chrome ("more" button, divider): one width, never compacted, never folded. */
function fixed(key: string, width: number): ToolbarLayoutSlot {
  return { key, fullWidth: width, iconWidth: width, compactable: false, foldRank: null };
}

describe("planToolbarLayout", () => {
  it("keeps every label when the full tier fits", () => {
    // 60 + 70 + gap 2 = 132 ≤ 200
    expect(planToolbarLayout([slot("agents", 60, 32, 130), slot("history", 70, 32)], 200, 2)).toEqual({
      compact: false,
      folded: [],
    });
  });

  it("keeps the words and folds an entry while the icons are under 80% of the row", () => {
    // full 132 > 100; icon row 66 < 80% × 100 → fold agents instead of dropping labels.
    expect(planToolbarLayout([slot("agents", 60, 32, 130), slot("history", 70, 32)], 100, 2)).toEqual({
      compact: false,
      folded: ["agents"],
    });
  });

  it("drops the labels once the icon-only row reaches 80% of the budget", () => {
    // icon row 66 ≥ 80% × 80 = 64 → icon tier; 66 ≤ 80 so nothing folds.
    expect(planToolbarLayout([slot("agents", 60, 32, 130), slot("history", 70, 32)], 80, 2)).toEqual({
      compact: true,
      folded: [],
    });
  });

  it("folds by ascending foldRank until the icon tier fits", () => {
    // icons: six × 32 + five × 2 = 202; budget 190 → fold 工具 (rank 100) → 168.
    const slots = [
      slot("agents", 60, 32, 130),
      slot("skills", 56, 32, 120),
      slot("mcp", 50, 32, 110),
      slot("tools", 52, 32, 100),
      slot("history", 70, 32),
      slot("settings", 66, 32),
    ];
    const plan = planToolbarLayout(slots, 190, 2);
    expect(plan).toEqual({ compact: true, folded: ["tools"] });
  });

  it("folds several slots in rank order and stops as soon as it fits", () => {
    const slots = [
      slot("agents", 60, 32, 130),
      slot("skills", 56, 32, 120),
      slot("mcp", 50, 32, 110),
      slot("tools", 52, 32, 100),
    ];
    // icons all: 4×32 + 3×2 = 134. budget 100 → fold tools: 3×32+2×2 = 100 → fits.
    expect(planToolbarLayout(slots, 100, 2)).toEqual({ compact: true, folded: ["tools"] });
    // budget 99 → also fold mcp: 2×32+2 = 66.
    expect(planToolbarLayout(slots, 99, 2)).toEqual({ compact: true, folded: ["tools", "mcp"] });
    // budget 40 → three folds leave one 32px icon (≤ 40), so it stops there.
    expect(planToolbarLayout(slots, 40, 2)).toEqual({
      compact: true,
      folded: ["tools", "mcp", "skills"],
    });
    // budget 20 → even a single icon is too wide, so everything folds.
    expect(planToolbarLayout(slots, 20, 2)).toEqual({
      compact: true,
      folded: ["tools", "mcp", "skills", "agents"],
    });
  });

  it("never folds a slot without a rank, however tight the row is", () => {
    const slots = [
      slot("agents", 60, 32, 130),
      slot("history", 70, 32),
      slot("settings", 66, 32),
      fixed("more", 34),
    ];
    const plan = planToolbarLayout(slots, 10, 2);
    expect(plan.compact).toBe(true);
    expect(plan.folded).toEqual(["agents"]);
  });

  it("keeps the words and folds by rank while the icon row is under 80% of the budget", () => {
    // full 475 > 300; icons 190 < 240 (80% × 300) → fold, but stay labelled:
    // tools → 403, mcp → 331, skills → 249 ≤ 300.
    const slots = [
      slot("agents", 90, 30, 130),
      slot("skills", 80, 30, 120),
      slot("mcp", 70, 30, 110),
      slot("tools", 70, 30, 100),
      slot("history", 80, 30),
      slot("settings", 75, 30),
    ];
    expect(planToolbarLayout(slots, 300, 2)).toEqual({
      compact: false,
      folded: ["tools", "mcp", "skills"],
    });
  });

  it("picks the tier by the 80% mark, then folds on that tier's widths", () => {
    const slots = [
      slot("agents", 60, 32, 130),
      slot("skills", 56, 32, 120),
      slot("mcp", 50, 32, 110),
      slot("tools", 52, 32, 100),
    ];
    // icon row 134 < 80% × 170 = 136 → labels stay; fold tools on full widths → 170 ≤ 170.
    expect(planToolbarLayout(slots, 170, 2)).toEqual({ compact: false, folded: ["tools"] });
    // icon row 134 ≥ 80% × 130 = 104 → labels go; fold tools on icon widths → 100 ≤ 130.
    expect(planToolbarLayout(slots, 130, 2)).toEqual({ compact: true, folded: ["tools"] });
  });

  it("falls back to the icon tier when folding everything still leaves the labelled row too wide", () => {
    // icons 54 < 80% × 100 → try labels first; folding agents leaves history 200 > 100.
    const slots = [slot("agents", 60, 32, 130), slot("history", 200, 20)];
    expect(planToolbarLayout(slots, 100, 2)).toEqual({ compact: true, folded: ["agents"] });
  });

  it("keeps fixed chrome at its full width in the icon tier", () => {
    // full: 34 + 60 + 2 = 96 > 68; icon: 34 + 32 + 2 = 68 ≤ 68 → fits exactly.
    const slots = [fixed("more", 34), slot("agents", 60, 32, 130)];
    expect(planToolbarLayout(slots, 68, 2)).toEqual({ compact: true, folded: [] });
  });

  it("counts the budget boundary as fitting", () => {
    // full: 60 + 70 + 2 = 132
    expect(planToolbarLayout([slot("agents", 60, 32, 130), slot("history", 70, 32)], 132, 2)).toEqual({
      compact: false,
      folded: [],
    });
  });

  it("counts an unmeasured width (0) as fitting", () => {
    expect(planToolbarLayout([slot("agents", 0, 0, 130), slot("history", 0, 0)], 10, 2)).toEqual({
      compact: false,
      folded: [],
    });
  });

  it("returns the full tier for an empty row", () => {
    expect(planToolbarLayout([], 10, 2)).toEqual({ compact: false, folded: [] });
  });

  it("ignores a negative gap", () => {
    expect(planToolbarLayout([slot("a", 40, 20, 1), slot("b", 40, 20, 2)], 86, -5)).toEqual({
      compact: false,
      folded: [],
    });
  });
});
