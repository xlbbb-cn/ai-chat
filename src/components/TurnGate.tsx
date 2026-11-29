import { type ReactNode, useEffect, useRef } from "react";
import { FontAwesomeIcon, faListCheck, faTriangleExclamation } from "../icons";
import "./TurnGate.css";

export type GateKind = "confirm" | "ask";

interface TurnGateProps {
  /** Which ask this is: a risky command (`confirm`) or the question form. */
  kind: GateKind;
  /** Headline: what the turn is waiting for. Also the dialog's accessible name. */
  title: string;
  /** Tone chip at the end of the header (`sudo`, `L3`, `外部代理`). */
  badge?: string;
  /** Neutral figure beside the title (the form's answered count). */
  aside?: ReactNode;
  /** The request's details, or the question form's tabs and card. */
  children: ReactNode;
  /** The only way out: allow/deny, or submit/dismiss. */
  footer: ReactNode;
  /**
   * Escape dismisses the gate. Only the question form passes this — an
   * approval is answered by "deny", never by a keystroke.
   */
  onEscape?: () => void;
}

/**
 * The one blocking surface of a conversation: a scrim over the transcript and
 * composer, with a card asking for what the waiting turn needs.
 *
 * Both interrupts of a turn — a risky command's approval and the `todos ask`
 * question form — render through this frame, so they read as one kind of
 * event in different clothes, and both follow the same routing rule: a pending
 * gate belongs to the conversation whose turn is blocked (see `App.tsx`,
 * `gateKind`). A background conversation shows only its History badge and a
 * notification; the gate itself appears once the user switches to it.
 *
 * Geometry: the layer starts below the toolbar (`--panel-header-h`) rather
 * than covering it, so the History button that leads to the waiting
 * conversation stays clickable while the card blocks the rest. The scrim is
 * the modal backdrop recipe of `docs/DESIGN.md` → Overlays and popups.
 */
export function TurnGate({
  kind,
  title,
  badge,
  aside,
  children,
  footer,
  onEscape,
}: TurnGateProps) {
  const cardRef = useRef<HTMLDivElement>(null);
  const restoreRef = useRef<HTMLElement | null>(null);

  // Focus moves into the card (a blocked turn must be answerable from the
  // keyboard without hunting for it) and returns to where it was on close.
  useEffect(() => {
    restoreRef.current = document.activeElement as HTMLElement | null;
    const card = cardRef.current;
    if (card) {
      const first = card.querySelector<HTMLElement>(
        "[data-autofocus], input, textarea, .turn-gate-actions button"
      );
      (first ?? card).focus({ preventScroll: true });
    }
    return () => {
      const previous = restoreRef.current;
      if (previous && document.contains(previous)) {
        previous.focus({ preventScroll: true });
      }
    };
  }, []);

  useEffect(() => {
    if (!onEscape) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      onEscape();
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, [onEscape]);

  // Tab cycles inside the card: everything behind the scrim is unreachable
  // while the turn is blocked.
  const trapTab = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "Tab") return;
    const card = cardRef.current;
    if (!card) return;
    const focusable = Array.from(
      card.querySelectorAll<HTMLElement>(
        'button:not([disabled]), input:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
      )
    ).filter((node) => node.offsetParent !== null);
    if (focusable.length === 0) return;
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    const active = document.activeElement as HTMLElement | null;
    if (!event.shiftKey && active === last) {
      event.preventDefault();
      first.focus();
    } else if (event.shiftKey && active === first) {
      event.preventDefault();
      last.focus();
    }
  };

  return (
    <div
      className="turn-gate"
      role="presentation"
      onKeyDown={trapTab}
      // The chat area's own click handler closes the sidebar; a click on the
      // gate is not a click on the transcript.
      onClick={(event) => event.stopPropagation()}
    >
      <div
        ref={cardRef}
        className={`turn-gate-card turn-gate-card--${kind}`}
        role="alertdialog"
        aria-modal="true"
        aria-label={title}
        tabIndex={-1}
      >
        <div className="turn-gate-head">
          <FontAwesomeIcon
            icon={kind === "confirm" ? faTriangleExclamation : faListCheck}
            className="turn-gate-icon"
            aria-hidden="true"
          />
          <span className="turn-gate-title">{title}</span>
          {aside}
          {badge && <span className="turn-gate-badge">{badge}</span>}
        </div>
        <div className="turn-gate-body">{children}</div>
        <div className="turn-gate-actions">{footer}</div>
      </div>
    </div>
  );
}
