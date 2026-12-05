import { type ReactNode, useEffect, useRef, useState } from "react";
import {
  FontAwesomeIcon,
  faChevronDown,
  faChevronUp,
  faListCheck,
  faTriangleExclamation,
} from "../icons";
import { useI18n } from "../i18n";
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
 * The sheet collapses: the header's chevron retracts the card to a 30px strip
 * under the toolbar and clears the scrim, so the reasoning the questions are
 * about becomes readable while the turn stays blocked. Clicking the strip or
 * pressing Escape brings the card back; the form is never unmounted, so typed
 * answers survive. Clicks behind the transparent scrim are still swallowed —
 * the transcript is readable and scrollable, not operable. Scrolling is the
 * one thing folded state owes the user: a wheel anywhere on the chat area
 * drives the transcript's scroller, and the arrow / page keys do the same
 * from the layer's own focus.
 *
 * Geometry: the layer starts below the toolbar (`--panel-header-h`) rather
 * than covering it, so the History button that leads to the waiting
 * conversation stays clickable while the card blocks the rest. The scrim is
 * the modal backdrop recipe of `docs/agents/interface-design.md` → Overlays and popups.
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
  const { t } = useI18n();
  const layerRef = useRef<HTMLDivElement>(null);
  const cardRef = useRef<HTMLDivElement>(null);
  const restoreRef = useRef<HTMLElement | null>(null);
  /** Where focus was inside the card when it collapsed, to hand it back. */
  const cardFocusRef = useRef<HTMLElement | null>(null);
  const [collapsed, setCollapsed] = useState(false);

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

  // The sheet owns no focus of its own: collapsing hands focus to the layer
  // (the form is out of reach), restoring gives it back to where it was.
  const firstRunRef = useRef(true);
  useEffect(() => {
    if (firstRunRef.current) {
      firstRunRef.current = false;
      return;
    }
    const layer = layerRef.current;
    const card = cardRef.current;
    if (!layer || !card) return;
    if (collapsed) {
      const active = document.activeElement;
      cardFocusRef.current =
        active instanceof HTMLElement && card.contains(active) ? active : null;
      layer.focus({ preventScroll: true });
      return;
    }
    const back = cardFocusRef.current?.isConnected ? cardFocusRef.current : null;
    cardFocusRef.current = null;
    (back ?? card.querySelector<HTMLElement>("[data-autofocus]") ?? card).focus({
      preventScroll: true,
    });
  }, [collapsed]);

  // Escape restores a collapsed sheet first; only an open one is dismissed.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      if (!collapsed && !onEscape) return;
      event.preventDefault();
      event.stopPropagation();
      if (collapsed) {
        setCollapsed(false);
        return;
      }
      onEscape?.();
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, [onEscape, collapsed]);

  // Collapsed, the scrim is invisible but the turn is still blocked: swallow
  // clicks on the transcript so nothing behind it can start a new turn. Wheel
  // scrolling and text selection keep working — reading is the whole point.
  useEffect(() => {
    if (!collapsed) return;
    const area = layerRef.current?.parentElement;
    if (!area) return;
    const swallow = (event: MouseEvent) => {
      const target = event.target as Element | null;
      if (target?.closest(".turn-gate")) return;
      event.preventDefault();
      event.stopPropagation();
    };
    area.addEventListener("click", swallow, true);
    return () => area.removeEventListener("click", swallow, true);
  }, [collapsed]);

  // Folded, the transcript is what the user came to read, so the whole chat
  // area drives its scroller: a wheel over the strip, the gutters or the
  // composer bar is forwarded there instead of dying on whatever element the
  // pointer happens to sit on. A wheel already over the transcript — or over a
  // field that scrolls itself — is left to the browser.
  useEffect(() => {
    if (!collapsed) return;
    const area = layerRef.current?.parentElement;
    const scroller = area?.querySelector<HTMLElement>(".messages");
    if (!area || !scroller) return;
    const onWheel = (event: WheelEvent) => {
      const target = event.target as Element | null;
      if (target?.closest(".messages, textarea, input, select")) return;
      const unit =
        event.deltaMode === 1
          ? 16
          : event.deltaMode === 2
            ? scroller.clientHeight
            : 1;
      event.preventDefault();
      scroller.scrollTop += event.deltaY * unit;
    };
    area.addEventListener("wheel", onWheel, { passive: false });
    return () => area.removeEventListener("wheel", onWheel);
  }, [collapsed]);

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

  // The layer keeps the focus while the sheet is folded, so the keys that
  // normally scroll a pane have to be aimed at the transcript by hand.
  const scrollKeys = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (!collapsed || event.target !== layerRef.current) return;
    const scroller = layerRef.current?.parentElement?.querySelector<HTMLElement>(
      ".messages"
    );
    if (!scroller) return;
    if (event.key === "Home" || event.key === "End") {
      event.preventDefault();
      scroller.scrollTop = event.key === "Home" ? 0 : scroller.scrollHeight;
      return;
    }
    const page = Math.max(80, scroller.clientHeight - 60);
    const step =
      event.key === "PageDown" || event.key === " "
        ? page
        : event.key === "PageUp"
          ? -page
          : event.key === "ArrowDown"
            ? 56
            : event.key === "ArrowUp"
              ? -56
              : 0;
    if (!step) return;
    event.preventDefault();
    scroller.scrollTop += step;
  };

  const headIcon = kind === "confirm" ? faTriangleExclamation : faListCheck;

  return (
    <div
      ref={layerRef}
      className="turn-gate"
      role="presentation"
      data-collapsed={collapsed ? "true" : "false"}
      tabIndex={-1}
      onKeyDown={(event) => {
        trapTab(event);
        scrollKeys(event);
      }}
      // The chat area's own click handler closes the sidebar; a click on the
      // gate is not a click on the transcript.
      onClick={(event) => event.stopPropagation()}
    >
      {/* The sheet's leftover: the header in one line, flush under the
          toolbar; clicking it brings the card back. */}
      <button
        type="button"
        className="turn-gate-peek"
        data-tone={kind}
        tabIndex={collapsed ? 0 : -1}
        aria-label={t("app.gate.expand")}
        title={t("app.gate.expand")}
        onClick={() => setCollapsed(false)}
      >
        <FontAwesomeIcon icon={headIcon} className="turn-gate-icon" aria-hidden="true" />
        <span className="turn-gate-peek-title">{title}</span>
        {aside}
        <FontAwesomeIcon icon={faChevronDown} className="turn-gate-peek-chevron" aria-hidden="true" />
      </button>
      <div
        ref={cardRef}
        className={`turn-gate-card turn-gate-card--${kind}`}
        role="alertdialog"
        aria-modal="true"
        aria-label={title}
        tabIndex={-1}
      >
        <div className="turn-gate-head">
          <FontAwesomeIcon icon={headIcon} className="turn-gate-icon" aria-hidden="true" />
          <span className="turn-gate-title">{title}</span>
          {aside}
          {badge && <span className="turn-gate-badge">{badge}</span>}
          <button
            type="button"
            className="turn-gate-collapse"
            aria-label={t("app.gate.collapse")}
            title={t("app.gate.collapse")}
            onClick={() => setCollapsed(true)}
          >
            <FontAwesomeIcon icon={faChevronUp} aria-hidden="true" />
          </button>
        </div>
        <div className="turn-gate-body">{children}</div>
        <div className="turn-gate-actions">{footer}</div>
      </div>
    </div>
  );
}
