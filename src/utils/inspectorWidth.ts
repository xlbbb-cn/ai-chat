/**
 * The right dock's width, as a percentage of the message area (the
 * `.transcript-region` that is the panel's containing block): 30–80.
 *
 * The drag strip on the dock's left edge writes it and it is remembered in
 * localStorage, so a panel reopened in another session comes back the width
 * it was left at. Both the read and the write clamp: a broken or hand-edited
 * stored value falls back to the default instead of producing a 0%-wide panel.
 */

export const INSPECTOR_WIDTH_KEY = "ai-chat.inspector-width";
export const INSPECTOR_WIDTH_MIN = 30;
export const INSPECTOR_WIDTH_MAX = 80;
/** ≈ the 400px the dock had before it could be dragged, at a 1250px transcript. */
export const INSPECTOR_WIDTH_DEFAULT = 32;

/** Clamp a dragged / stored width into the range; a non-number means default. */
export function clampInspectorWidth(pct: number): number {
  if (Number.isNaN(pct)) return INSPECTOR_WIDTH_DEFAULT;
  return Math.min(INSPECTOR_WIDTH_MAX, Math.max(INSPECTOR_WIDTH_MIN, pct));
}

/** The width the dock should open at — the stored one, clamped. */
export function readInspectorWidth(): number {
  try {
    const stored = window.localStorage.getItem(INSPECTOR_WIDTH_KEY);
    if (stored === null) return INSPECTOR_WIDTH_DEFAULT;
    return clampInspectorWidth(Number(stored));
  } catch {
    // No storage (a probe page, a locked-down webview): the default still works.
    return INSPECTOR_WIDTH_DEFAULT;
  }
}

/** Remember a width for the next time the panel opens. */
export function saveInspectorWidth(pct: number): void {
  try {
    window.localStorage.setItem(INSPECTOR_WIDTH_KEY, String(clampInspectorWidth(pct)));
  } catch {
    // A full or blocked storage only costs the memory: the width still applies
    // for this session.
  }
}
