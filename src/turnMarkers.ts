/**
 * Answer-level control markers shared by the foreground transcript and the
 * background turn driver.
 *
 * The goal-loop end marker (`[goal:DONE]`) and the external-wait marker
 * (`[WAIT_EVT: reason]`) are backend control signals: the main loop reads them
 * from the streamed answer to decide whether the turn may end, but they must
 * never reach the transcript bubble or the persisted row.
 * Keep in sync with `GOAL_DONE_MARKER` / `WAIT_EVT_PREFIX` in
 * `src-tauri/src/llm_complete.rs`.
 */
export const GOAL_DONE_MARKER = "[goal:DONE]";
export const WAIT_EVT_MARKER = "[WAIT_EVT:";

/**
 * Remove the control marker that ends the answer, and the blank tail it
 * leaves behind.
 *
 * A marker counts only when it is the last thing in the answer (after its
 * trailing whitespace). The model is told to end its reply with it; anywhere
 * else — quoted, inside a code block — the text is the model writing *about*
 * the marker, and it stays in the bubble. Before this rule every occurrence
 * was cut, which deleted the marker out of a command such as
 * `echo '[goal:DONE]'` and out of any sentence that mentioned it.
 *
 * `[WAIT_EVT: …]` is variable length; its reason runs to the last `]` of the
 * answer, so the reason may itself contain brackets. A second occurrence
 * before it means the answer is about markers, and nothing is cut.
 */
export function stripTrailingControlMarkers(text: string): string {
  let next = text;
  if (next.endsWith(GOAL_DONE_MARKER)) {
    return next.slice(0, -GOAL_DONE_MARKER.length);
  }
  if (next.endsWith("]")) {
    const start = next.indexOf(WAIT_EVT_MARKER);
    if (start !== -1 && !next.slice(start + WAIT_EVT_MARKER.length, -1).includes(WAIT_EVT_MARKER)) {
      return next.slice(0, start).trimEnd();
    }
  }
  return next;
}

/**
 * Remove the trailing control marker from a finished answer, and the blank
 * tail it leaves behind. Same marker rule as
 * {@link stripTrailingControlMarkers}; unlike it, the answer is settled, so
 * trailing whitespace is trimmed whether or not a marker was found.
 */
export function stripControlMarkers(text: string): string {
  return stripTrailingControlMarkers(text.trimEnd()).trimEnd();
}
