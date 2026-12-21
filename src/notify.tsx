/**
 * The desktop notification stack — the `notify` window's whole UI
 * (see `src-tauri/src/notify.rs`).
 *
 * The window is created a few seconds after startup (prewarm task in
 * `lib.rs`'s setup) or on demand by `show_notify_card`, whichever comes
 * first, and holds a stack of up to three cards, bottom-right, oldest on top.
 * The backend owns the stack: every change re-emits it on `notify-show`
 * (`NotifyCard[]`) and resizes the window to it. This entry renders it:
 *
 * - each card: the app's rabbit face (`components/RabbitFace.tsx`, the same
 *   figure the empty state shows) + title + body, and — when it carries
 *   actions — the button row under them
 * - a click anywhere in the window → `focus_main_from_notify` (main window
 *   back, every card gone). The window IS the toast, so it has no dead
 *   spots: a card carries the conversation and opens it by session id,
 *   wherever it lives in the history; the rest of the window — the 8px gap of
 *   a stack, the rounded corners a card's own hit area leaves out — only
 *   restores the window.
 * - a toast dismisses itself after 6 s (a card with a button waits 15 s);
 *   hover pauses the timers; a gate card runs none at all — its wait is still
 *   open, and it leaves when the backend announces the wait's close
 *   (`confirm-closed` / `todo-ask-closed`)
 * - a button answers right here: an approval through `confirm_command`, a
 *   question through `todo_ask_reply` (the same commands the in-app gate
 *   uses), a failed turn's Retry through `notify_turn_action`
 * - the glass look follows the main window's config: theme, palette and
 *   glass level are re-read from the config before every show, and the
 *   backdrop kind (`acrylic` / `mica` / macOS vibrancy / fallback wash)
 *   is pulled from the backend, never assumed.
 */
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type MouseEvent as ReactMouseEvent,
} from "react";
import ReactDOM from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  confirmCommand,
  dismissNotifyCard,
  getConfig,
  notifyTurnAction,
  snoozeTimer,
  todoAskReply,
} from "./api";
import type { AppConfig, NotifyAction, NotifyCard } from "./types";
import { RabbitFace } from "./components/RabbitFace";
import { normalizeGlass, normalizePalette } from "./utils/theme";
import "./App.css";
// Release builds only: the card must not offer a browser context menu.
import "./utils/contextMenu";

/** Dwell of a plain toast. */
const AUTO_DISMISS_MS = 6000;
/** Dwell of a card that carries a button (a failed turn's Retry): the button
 *  needs time to be noticed and used. Still under the backend's 30 s cap. */
const ACTION_DISMISS_MS = 15000;
/** Must be ≥ the card's fade-out transition so the card goes after the last
 *  frame, and shorter than the backend's hard cap. */
const FADE_OUT_MS = 200;

/**
 * Paint the main window's theme / palette / glass level on this document.
 * The card webview shares no state with the main one, so the tokens it uses
 * are set per show, straight from the config.
 */
function applyCardTheme(config: AppConfig) {
  const prefersDark = window.matchMedia("(prefers-color-scheme: dark)").matches;
  const theme =
    config.theme === "dark" || (config.theme !== "light" && prefersDark)
      ? "dark"
      : "light";
  const root = document.documentElement;
  root.setAttribute("data-theme", theme);
  // The same normalization as `applyTheme()` in App.tsx: an old config may
  // still name the removed Sakura palette, which has no token block here.
  root.setAttribute("data-palette", normalizePalette(config.palette));
  // Unset reads as `off`, the same default `applyGlassEffect()` paints in the
  // main window: the card is opaque and filter-free unless glass was chosen.
  root.setAttribute("data-glass", normalizeGlass(config.glass_effect));
}

/**
 * Ask the backend what backdrop ended up in effect and write the matching
 * attribute. `None` (Linux, or a failed native call) means the card paints
 * its own fallback wash — the same contract as the main window's
 * `applyWindowVibrancy`, mirrored here because this window must not wait on
 * the main document's attributes.
 */
async function applyCardBackdrop() {
  const root = document.documentElement;
  try {
    // The backdrop tint is a native flag, not a token: the card sends the
    // theme it resolved (`auto` included) instead of letting the backend
    // re-read `config.theme` and guess — on a dark OS with `auto` that guess
    // was "light" and the Acrylic sheet under a dark card stayed pale.
    const kind = await invoke<string | null>("refresh_notify_backdrop", {
      dark: root.getAttribute("data-theme") === "dark",
    });
    if (kind) {
      root.setAttribute("data-vibrancy", kind);
      root.removeAttribute("data-glass-fallback");
    } else {
      root.removeAttribute("data-vibrancy");
      root.setAttribute("data-glass-fallback", "");
    }
  } catch {
    root.removeAttribute("data-vibrancy");
    root.setAttribute("data-glass-fallback", "");
  }
}

/** One card of the stack. */
function Card({
  card,
  leaving,
  busy,
  onAnswer,
}: {
  card: NotifyCard;
  leaving: boolean;
  /** An answer is in flight somewhere on the stack: every button waits. */
  busy: boolean;
  onAnswer: (card: NotifyCard, action: NotifyAction) => void;
}) {
  /** Controls the fade: mounted → shown on the next frame. */
  const [shown, setShown] = useState(false);
  useEffect(() => {
    // Double rAF so the hidden frame paints before the fade starts —
    // otherwise the transition collapses into the first paint.
    const id = requestAnimationFrame(() => requestAnimationFrame(() => setShown(true)));
    return () => cancelAnimationFrame(id);
  }, []);

  // `"done"` | `"error"` | `"ask"` | `"confirm"` — semantic status only
  // (docs/agents/interface-design.md); anything unknown reads as a settled
  // turn.
  const kind =
    card.kind === "error" || card.kind === "ask" || card.kind === "confirm"
      ? card.kind
      : "done";
  // The card webview is its own document: a payload that lost a field must
  // degrade the card, never throw — a render error unmounts the whole root
  // and leaves the window blank. `notify.rs` always sends `actions` now; this
  // read stays defensive all the same.
  const actions = card.actions ?? [];
  const hasActions = actions.length > 0;

  return (
    <div
      className={`notify-card ${shown && !leaving ? "notify-card-shown" : ""}`}
      data-actions={hasActions ? "true" : undefined}
      role={hasActions ? "group" : "button"}
      tabIndex={-1}
      aria-label={card.title}
      onClick={() => {
        // One interaction: the main window comes back, every card goes, and
        // the conversation this card speaks for is opened by the same click —
        // `session_id` is null only for a card that names no conversation
        // (a plugin's), which then just restores the window.
        invoke("focus_main_from_notify", {
          sessionId: card.session_id ?? null,
        }).catch(() => {});
      }}
    >
      <div className="notify-card-main">
        <div className="notify-card-art rabbit-hop" aria-hidden="true">
          <div className="rabbit-hop-runner">
            <div className="rabbit-hop-bunny">
              {/* The homepage face, cropped to the head: the 56px box is the
                  card's content band and the viewBox keeps the head at the
                  avatar's visual weight inside it. */}
              <RabbitFace viewBox="10 10 44 44" />
            </div>
          </div>
        </div>
        <div className="notify-card-text">
          <span className={`notify-card-title kind-${kind}`}>{card.title}</span>
          <span className="notify-card-body">{card.body}</span>
        </div>
      </div>
      {hasActions && (
        <div className="notify-card-actions">
          {actions.map((action) => (
            <button
              key={action.id}
              type="button"
              className={`notify-card-btn${action.tone === "danger" ? " notify-card-btn-danger" : ""}`}
              disabled={busy}
              onClick={(event) => {
                // The click answers the card; it must not also run the card's
                // own click (focus the main window).
                event.stopPropagation();
                onAnswer(card, action);
              }}
            >
              {action.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

function App() {
  /** The stack as the backend last emitted it. */
  const [cards, setCards] = useState<NotifyCard[]>([]);
  /** Cards on their way out: the fade runs here, the backend hears about it
   *  once the last frame is off. Keyed by card id, so a re-emit during the
   *  fade cannot bring the card back. */
  const [leaving, setLeaving] = useState<Set<number>>(() => new Set());
  /** `cardId:actionId` of the answer in flight, or null. */
  const [answering, setAnswering] = useState<string | null>(null);
  const [hovering, setHovering] = useState(false);
  /** Per-card auto-dismiss timers. */
  const timersRef = useRef(new Map<number, number>());
  /** The stack for the mount-once listeners (a gate closing names no card). */
  const cardsRef = useRef<NotifyCard[]>([]);

  /** Fade one card out, then tell the backend it is gone. */
  const dismissCard = useCallback((cardId: number) => {
    setLeaving((prev) => {
      if (prev.has(cardId)) return prev;
      const next = new Set(prev);
      next.add(cardId);
      return next;
    });
    const timer = timersRef.current.get(cardId);
    if (timer !== undefined) {
      window.clearTimeout(timer);
      timersRef.current.delete(cardId);
    }
    window.setTimeout(() => {
      dismissNotifyCard(cardId).catch(() => {});
    }, FADE_OUT_MS);
  }, []);

  useEffect(() => {
    const unlisteners: Promise<() => void>[] = [];

    // The stack's tokens are per-window state: refresh them before the first
    // possible show, and then before every one.
    getConfig()
      .then((config) => {
        applyCardTheme(config);
        return applyCardBackdrop();
      })
      .catch(() => {
        document.documentElement.setAttribute("data-glass-fallback", "");
      });

    unlisteners.push(
      listen<NotifyCard[]>("notify-show", (event) => {
        const list = event.payload ?? [];
        cardsRef.current = list;
        setCards(list);
        // A card the backend no longer lists is gone for good — drop its
        // leaving mark instead of keeping it forever.
        setLeaving((prev) => {
          if (prev.size === 0) return prev;
          const next = new Set([...prev].filter((id) => list.some((c) => c.id === id)));
          return next.size === prev.size ? prev : next;
        });
        // Theme / palette / glass may have changed in the main window since
        // the last show; the backdrop kind may have changed with them.
        getConfig()
          .then((config) => {
            applyCardTheme(config);
            return applyCardBackdrop();
          })
          .catch(() => {});
      })
    );

    // A gate card speaks for a wait that is still open: when the backend says
    // the wait ended — answered in the main window, timed out, the turn
    // stopped — the card has nothing left to say and goes with it.
    const gateClosed = (requestId: string) => {
      const card = cardsRef.current.find((c) => c.gate?.request_id === requestId);
      if (card) dismissCard(card.id);
    };
    unlisteners.push(
      listen<{ request_id: string }>("confirm-closed", (e) => gateClosed(e.payload.request_id))
    );
    unlisteners.push(
      listen<{ request_id: string }>("todo-ask-closed", (e) => gateClosed(e.payload.request_id))
    );

    return () => {
      unlisteners.forEach((p) => p.then((fn) => fn()).catch(() => {}));
    };
  }, [dismissCard]);

  // Auto-dismiss, one timer per card: a gate card runs none (the wait it
  // announces is still open), a card with a button waits longer than a plain
  // toast, and hovering the stack pauses every timer — leaving it arms them
  // again with a fresh dwell.
  useEffect(() => {
    const timers = timersRef.current;
    if (hovering) {
      for (const timer of timers.values()) window.clearTimeout(timer);
      timers.clear();
      return;
    }
    for (const [id, timer] of timers) {
      if (!cards.some((card) => card.id === id)) {
        window.clearTimeout(timer);
        timers.delete(id);
      }
    }
    for (const card of cards) {
      if (card.gate || timers.has(card.id) || leaving.has(card.id)) continue;
      const dwell = (card.actions?.length ?? 0) > 0 ? ACTION_DISMISS_MS : AUTO_DISMISS_MS;
      timers.set(
        card.id,
        window.setTimeout(() => {
          timers.delete(card.id);
          dismissCard(card.id);
        }, dwell),
      );
    }
  }, [cards, hovering, leaving, dismissCard]);

  // The timers die with the window.
  useEffect(() => {
    const timers = timersRef.current;
    return () => {
      for (const timer of timers.values()) window.clearTimeout(timer);
      timers.clear();
    };
  }, []);

  /** Answer one card. The backend ignores a stale request id, so an answer
   *  that raced the wait's close is harmless — the card goes all the same. */
  const answer = useCallback(
    async (card: NotifyCard, action: NotifyAction) => {
      if (answering !== null) return;
      setAnswering(`${card.id}:${action.id}`);
      try {
        if (card.kind === "confirm" && card.gate) {
          await confirmCommand(card.gate.request_id, action.id === "allow");
        } else if (card.kind === "ask" && card.gate?.question_id) {
          await todoAskReply(card.gate.request_id, [
            { id: card.gate.question_id, value: action.id },
          ]);
        } else if (action.id === "retry") {
          // The backend brings the window back (which clears the stack) and
          // hands the conversation to the webview.
          await notifyTurnAction(card.session_id ?? null, "retry");
        } else if (action.id.startsWith("snooze:")) {
          // A fired timer's alarm: the same prompt goes back on the clock ten
          // minutes out (`tools/timer.rs::snooze` remembers the fired entry).
          await snoozeTimer(action.id.slice("snooze:".length));
        }
      } catch {
        // The wait is already over — nothing left to answer.
      }
      setAnswering(null);
      dismissCard(card.id);
    },
    [answering, dismissCard],
  );

  /** Bring the main window back from a click that no card took.
   *
   *  The card is not the only pixel in this window: a stack leaves an 8px gap
   *  between cards and every card leaves its rounded corners outside its own
   *  hit area. Those are window too — they restore the window the same way,
   *  with no conversation to open. A click on a card (or one of its answer
   *  buttons, which stops the event) never gets here. */
  const restoreWindow = useCallback((event: ReactMouseEvent<HTMLDivElement>) => {
    if ((event.target as HTMLElement).closest(".notify-card")) return;
    invoke("focus_main_from_notify", { sessionId: null }).catch(() => {});
  }, []);

  return (
    <div
      className="notify-root"
      onClick={restoreWindow}
      onMouseEnter={() => setHovering(true)}
      onMouseLeave={() => setHovering(false)}
    >
      {cards.map((card) => (
        <Card
          key={card.id}
          card={card}
          leaving={leaving.has(card.id)}
          busy={answering !== null}
          onAnswer={answer}
        />
      ))}
    </div>
  );
}

ReactDOM.createRoot(document.getElementById("notify-root") as HTMLElement).render(<App />);
