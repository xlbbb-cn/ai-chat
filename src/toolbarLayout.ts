/**
 * Width planner for the main toolbar row.
 *
 * The row is one line: the capability group (Agents, Skills, MCP, Tools), the
 * plugin menus, the "more" button, a divider, History and Settings. When the
 * window narrows it folds whole entries into the "more" card and keeps its
 * words; the labels only go once the bare icon row already fills
 * COMPACT_AT_RATIO of the available width. DOM-free, so `Toolbar.tsx` only
 * measures widths and applies the answer.
 */

/** One entry the row can lay out (a button, a plugin menu, …). */
export interface ToolbarLayoutSlot {
  key: string;
  /** Natural width with the label showing (icon + label + count). */
  fullWidth: number;
  /** Icon-only width. */
  iconWidth: number;
  /** `false` for fixed chrome (the "more" button, the divider): never shrinks. */
  compactable: boolean;
  /** Lower folds earlier; `null` never folds (History, Settings, chrome). */
  foldRank: number | null;
}

export interface ToolbarLayoutPlan {
  /** True when the row shows icon-only buttons. */
  compact: boolean;
  /** Keys folded into the "more" panel, in fold order. */
  folded: string[];
}

/**
 * The icon-only row's width, as a share of the budget, at which the labels are
 * dropped. Below it the row keeps its words and folds entries into the "more"
 * card instead.
 */
export const COMPACT_AT_RATIO = 0.8;

/** Width of `slots` laid out in one row at the given tier (gaps included). */
function rowWidth(slots: ToolbarLayoutSlot[], compact: boolean, gapPx: number): number {
  let width = 0;
  for (const slot of slots) {
    width += compact && slot.compactable ? slot.iconWidth : slot.fullWidth;
  }
  return width + gapPx * Math.max(0, slots.length - 1);
}

/**
 * Plan the row for `budgetPx` of room.
 *
 * 1. every label fits → full tier;
 * 2. while the icon-only row is under `COMPACT_AT_RATIO` of the budget the
 *    labels stay: fold slots by ascending `foldRank` until the labelled row
 *    fits;
 * 3. once the icon-only row already fills that share of the budget the labels
 *    go — the icon tier, folding slots by rank until it fits.
 *
 * A width of 0 counts as fitting (not measured yet), so the first pass never
 * hides something it has not measured; the caller re-plans once it has real
 * widths. A slot whose `foldRank` is `null` is never folded — History and
 * Settings stay reachable even when the row is cramped. When nothing is left
 * to fold the plan still returns with everything foldable folded, and the
 * caller clips the row rather than guessing.
 */
export function planToolbarLayout(
  slots: ToolbarLayoutSlot[],
  budgetPx: number,
  gapPx: number,
): ToolbarLayoutPlan {
  const gap = Math.max(0, gapPx);
  if (slots.length === 0) return { compact: false, folded: [] };
  if (rowWidth(slots, false, gap) <= budgetPx) return { compact: false, folded: [] };

  const iconTotal = rowWidth(slots, true, gap);
  // Keep the words until the icon skeleton itself fills the ratio; only then
  // is dropping the labels the smaller loss than folding more entries away.
  const keepLabels = iconTotal < COMPACT_AT_RATIO * budgetPx;
  if (!keepLabels && iconTotal <= budgetPx) return { compact: true, folded: [] };

  const remaining = slots.slice();
  const byRank = slots
    .filter((slot) => slot.foldRank !== null)
    .sort((a, b) => (a.foldRank as number) - (b.foldRank as number));
  const folded: string[] = [];
  for (const slot of byRank) {
    remaining.splice(remaining.indexOf(slot), 1);
    folded.push(slot.key);
    if (rowWidth(remaining, !keepLabels, gap) <= budgetPx) break;
  }
  // Folding every foldable entry still leaves the labelled row too wide: drop
  // the labels after all.
  if (keepLabels && rowWidth(remaining, false, gap) > budgetPx) {
    return { compact: true, folded };
  }
  return { compact: !keepLabels, folded };
}
