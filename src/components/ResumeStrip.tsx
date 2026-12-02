import { useI18n } from "../i18n";

/**
 * The one-line offer to pick a conversation back up.
 *
 * Two facts that already exist are enough to say something useful, and both are
 * cheap: the session's active todo list (whatever is still `pending`) and when
 * the conversation last changed. That turns into three cases, in the order a
 * person would care about them:
 *
 * - the list is old **and** unfinished → "left off at 23:41 · 2 unfinished",
 * - the list is fresh → "2 unfinished" (the turn just ended; the goal loop gave
 *   up or the budget ran out),
 * - no list, but the last turn was stopped or failed → "the last turn stopped
 *   halfway".
 *
 * It is deliberately **not** a message in the transcript: nothing was said, so
 * nothing is written. It is one hairline row above the composer, it never
 * appears while a turn runs, and it can be dismissed for the rest of the list's
 * life (a new `updated_at` brings it back, because then something changed).
 */
export interface ResumeStripProps {
  /** Unfinished titles of this conversation's active list. */
  pending: string[];
  /** When the conversation last changed (ms), or `null` when unknown. */
  atMs: number | null;
  /** The newest turn stopped or failed: a resume, not a plan. */
  interrupted: boolean;
  onResume: () => void;
  onDismiss: () => void;
}

/** A list this old is "where we left off" rather than "still on it". */
const STALE_MS = 30 * 60_000;

export function ResumeStrip({
  pending,
  atMs,
  interrupted,
  onResume,
  onDismiss,
}: ResumeStripProps) {
  const { t, locale } = useI18n();
  const finished = pending.length === 0;
  if (finished && !interrupted) return null;

  const stale = atMs !== null && Date.now() - atMs >= STALE_MS;
  let label: string;
  if (!finished && stale && atMs !== null) {
    const time = new Date(atMs).toLocaleTimeString(locale, {
      hour: "2-digit",
      minute: "2-digit",
    });
    label = t("app.resume.planStale", { time, count: pending.length });
  } else if (!finished) {
    label = t("app.resume.plan", { count: pending.length });
  } else {
    label = t("app.resume.interrupted");
  }

  return (
    /* No live region: the row is a standing affordance, not a status change —
       announcing it again after every turn would be the nagging this row is
       trying not to be. Its buttons are reachable by keyboard like any other. */
    <div className="resume-strip">
      <span className="resume-strip-text" title={pending.join(" · ")}>
        {label}
      </span>
      <span className="resume-strip-actions">
        <button type="button" className="toolbar-btn resume-strip-btn" onClick={onResume}>
          {t("app.resume.resume")}
        </button>
        <button type="button" className="toolbar-btn resume-strip-btn" onClick={onDismiss}>
          {t("app.resume.dismiss")}
        </button>
      </span>
    </div>
  );
}
