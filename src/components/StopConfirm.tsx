/**
 * The Stop button asks a question instead of stopping at once.
 *
 * A turn holds work that a cancel throws away: the tools that ran, the plan in
 * the todo list, whatever the model was half-way through. So the click opens
 * two endings and the user picks:
 *
 * - **Stop and summarize** — the turn keeps its next request, sends it without
 *   tools and comes back with a progress summary (plan / done / not done), then
 *   ends by itself. The plan survives, so a later reply continues it.
 * - **Stop now** — the old Stop: the turn is torn down where it stands, its
 *   background tasks are cancelled and the plan is settled. The warning tone,
 *   because it is the choice that loses the uncommitted work.
 *
 * It is a popover, not a modal: the turn is still streaming underneath and the
 * user is deciding about it, so nothing is scrimmed and the transcript stays
 * readable. Same surface as the composer mentions
 * (`components/FileMentionPopup.css`): floats above the input row, inside
 * `.input-row-wrap`, never covers the textarea, no shadow.
 *
 * Focus lands on the recoverable option, so a stray Enter summarizes instead of
 * destroying; `Esc` and a click outside dismiss without deciding anything.
 */
import { useEffect, useRef } from "react";
import { useI18n } from "../i18n";
import "./StopConfirm.css";

interface StopConfirmProps {
  open: boolean;
  /** A graceful stop was already requested: the turn is summarizing now. */
  summarizing: boolean;
  /** Tear the turn down now (the warning option). */
  onInstant: () => void;
  /** Summarize progress, then stop. */
  onGraceful: () => void;
  /** Close without choosing anything. */
  onDismiss: () => void;
}

export function StopConfirm({
  open,
  summarizing,
  onInstant,
  onGraceful,
  onDismiss,
}: StopConfirmProps) {
  const { t } = useI18n();
  const cardRef = useRef<HTMLDivElement>(null);
  const gracefulRef = useRef<HTMLButtonElement>(null);
  // Read through a ref so the listeners below can depend on `open` alone: a
  // caller that passes an inline arrow would otherwise re-register them (and
  // re-focus the card) on every render, once per streamed token.
  const dismissRef = useRef(onDismiss);
  dismissRef.current = onDismiss;

  useEffect(() => {
    if (!open) return;
    // The recoverable option takes focus: a stray Enter then costs the turn
    // nothing.
    gracefulRef.current?.focus();

    // Capture phase on both listeners: the composer's own `Esc` clears the
    // draft and a click on the textarea would move the caret, and a dismissal
    // must not do two things at once.
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      dismissRef.current();
    };
    const onPointerDown = (event: PointerEvent) => {
      const card = cardRef.current;
      const target = event.target;
      if (!card || !(target instanceof Node)) return;
      if (card.contains(target)) return;
      // The button that opened the card toggles it from its own click handler;
      // dismissing here as well would close and immediately reopen it.
      if (
        target instanceof Element &&
        target.closest("[data-stop-confirm-anchor]")
      ) {
        return;
      }
      dismissRef.current();
    };
    document.addEventListener("keydown", onKeyDown, true);
    document.addEventListener("pointerdown", onPointerDown, true);
    return () => {
      document.removeEventListener("keydown", onKeyDown, true);
      document.removeEventListener("pointerdown", onPointerDown, true);
    };
  }, [open]);

  if (!open) return null;

  return (
    <div
      className="stop-confirm"
      ref={cardRef}
      role="dialog"
      aria-modal="false"
      aria-labelledby="stop-confirm-title"
      aria-describedby="stop-confirm-body"
    >
      <p className="stop-confirm-title" id="stop-confirm-title">
        {t("app.stopConfirm.title")}
      </p>
      <p className="stop-confirm-body" id="stop-confirm-body">
        {t("app.stopConfirm.body")}
      </p>
      <div className="stop-confirm-actions">
        {/* The user's own order: the destructive option first, and it is the
            one carrying the warning tone — colour marks the risk, not the
            recommendation. */}
        <button
          type="button"
          className="stop-confirm-option is-warning"
          onClick={onInstant}
        >
          <span className="stop-confirm-label">
            {t("app.stopConfirm.instant")}
          </span>
          <span className="stop-confirm-hint">
            {t("app.stopConfirm.instantHint")}
          </span>
        </button>
        <button
          type="button"
          className="stop-confirm-option is-primary"
          ref={gracefulRef}
          onClick={onGraceful}
          disabled={summarizing}
        >
          <span className="stop-confirm-label">
            {t("app.stopConfirm.graceful")}
          </span>
          <span className="stop-confirm-hint">
            {summarizing
              ? t("app.stopConfirm.gracefulPending")
              : t("app.stopConfirm.gracefulHint")}
          </span>
        </button>
      </div>
    </div>
  );
}
