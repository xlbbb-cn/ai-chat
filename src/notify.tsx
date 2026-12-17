/**
 * The desktop notification card — the `notify` window's whole UI
 * (see `src-tauri/src/notify.rs`).
 *
 * The window is created a few seconds after startup (prewarm task in
 * `lib.rs`'s setup) or on demand by `show_notify_card`, whichever comes
 * first, and shown by the latter when a chat turn settles while the user is
 * not looking at the app. This entry renders one card:
 *
 * - left: the card artwork (`notice1.png`), right: title + body
 * - click → `focus_main_from_notify` (main window back, card gone, and that
 *   conversation opened — by session id, wherever it lives in the history)
 * - 6 s auto-dismiss, paused while the pointer is over the card
 * - a card that announces a blocked gate (`gate`, see `notifyGate.ts`) carries
 *   that gate's answers as buttons: a click answers the wait right here
 *   (`confirm_command` / `todo_ask_reply`, the same commands the in-app gate
 *   uses) and the card goes. It runs no 6 s timer — the wait is still open —
 *   and it drops itself when the backend announces the wait's close
 *   (`confirm-closed` / `todo-ask-closed`), whatever closed it
 * - the glass look follows the main window's config: theme, palette and
 *   glass level are re-read from the config before every show, and the
 *   backdrop kind (`acrylic` / `mica` / macOS vibrancy / fallback wash)
 *   is pulled from the backend, never assumed.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import ReactDOM from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { confirmCommand, getConfig, todoAskReply } from "./api";
import type { AppConfig, NotifyAction, NotifyGate } from "./types";
import "./App.css";
import noticeImage from "./assets/notice1.png";
// Release builds only: the card must not offer a browser context menu.
import "./utils/contextMenu";

/** Payload of the backend's `notify-show` event. */
interface NotifyPayload {
  title: string;
  body: string;
  /** `"done"` | `"error"` | `"ask"` | `"confirm"` — semantic status only
   * (docs/agents/interface-design.md): settled turn, failed turn, question waiting for an answer,
   * approval waiting for the user. */
  kind: string;
  /** The conversation the card is about, echoed back on click so the main
   *  window can open it — a reply that settled in a conversation already left
   *  behind must land the user there, not on the one that was open. `null` on
   *  a card raised without one. */
  session_id?: string | null;
  /** The blocked gate this card can answer in place, when it is the card of
   *  one (`notifyGate.ts`). Absent: a plain click-to-open toast. */
  gate?: NotifyGate | null;
}

const AUTO_DISMISS_MS = 6000;
/** Must be ≥ the card's fade-out transition so the window hides after the
 * last frame, and shorter than the backend's 30 s force-hide. */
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
  root.setAttribute(
    "data-palette",
    config.palette === "cream" || config.palette === "macaron" ? config.palette : "default"
  );
  const glass = config.glass_effect;
  // Unset reads as `off`, the same default `applyGlassEffect()` paints in the
  // main window: the card is opaque and filter-free unless glass was chosen.
  root.setAttribute(
    "data-glass",
    glass === "off" || glass === "subtle" || glass === "strong" ? glass : "off"
  );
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
    const kind = await invoke<string | null>("refresh_notify_backdrop");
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

function App() {
  const [item, setItem] = useState<NotifyPayload | null>(null);
  /** Controls the fade: mounted → shown on the next frame. */
  const [shown, setShown] = useState(false);
  const [hovering, setHovering] = useState(false);
  /** The action whose reply is in flight: every button is disabled until it
   *  settles, so one gate is never answered twice from the same card. */
  const [answering, setAnswering] = useState<string | null>(null);
  /** While the fade-out runs the content must stay on the card. */
  const itemRef = useRef<NotifyPayload | null>(null);
  /** Guards the fade-out against a show racing it mid-flight. */
  const showSeq = useRef(0);

  const hideWindow = useCallback(() => {
    invoke("hide_notify_card").catch(() => {});
  }, []);

  /** Fade out, then hide the window once the last frame is off. */
  const dismiss = useCallback(() => {
    const seq = showSeq.current;
    setShown(false);
    window.setTimeout(() => {
      // A newer show already took over the card.
      if (seq !== showSeq.current) return;
      itemRef.current = null;
      setItem(null);
      hideWindow();
    }, FADE_OUT_MS);
  }, [hideWindow]);

  useEffect(() => {
    const unlisteners: Promise<() => void>[] = [];

    // The card's tokens are per-window state: refresh them before the first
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
      listen<NotifyPayload>("notify-show", (event) => {
        showSeq.current += 1;
        itemRef.current = event.payload;
        setItem(event.payload);
        setHovering(false);
        setAnswering(null);
        // Theme / palette / glass may have changed in the main window since
        // the last show; the backdrop kind may have changed with them.
        getConfig()
          .then((config) => {
            applyCardTheme(config);
            return applyCardBackdrop();
          })
          .catch(() => {});
        // Double rAF so the hidden frame paints before the fade starts —
        // otherwise the transition collapses into the first paint.
        requestAnimationFrame(() => requestAnimationFrame(() => setShown(true)));
      })
    );

    // A gate card speaks for a wait that is still open: when the backend says
    // the wait ended — answered in the main window, timed out, the turn
    // stopped — the card has nothing left to say and goes with it.
    const gateClosed = (requestId: string) => {
      if (itemRef.current?.gate?.request_id === requestId) dismiss();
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
  }, [dismiss]);

  // Auto-dismiss: paused while the pointer is over the card, reset by every
  // new show (`shown` flips through false→true and `item` changes identity).
  // A gate card runs no timer at all: the wait it announces is still open, and
  // only the wait's own close (or an answer here) ends it.
  const actions = item?.gate?.actions ?? [];
  useEffect(() => {
    if (!item || !shown || hovering || actions.length > 0) return;
    const id = window.setTimeout(dismiss, AUTO_DISMISS_MS);
    return () => window.clearTimeout(id);
  }, [item, shown, hovering, actions.length, dismiss]);

  /** Answer the gate from the card. The backend ignores a stale request id, so
   *  an answer that raced the wait's close is harmless — the card goes all the
   *  same. */
  const answer = useCallback(
    async (action: NotifyAction) => {
      const payload = itemRef.current;
      const gate = payload?.gate;
      if (!payload || !gate || answering !== null) return;
      setAnswering(action.id);
      try {
        if (payload.kind === "confirm") {
          await confirmCommand(gate.request_id, action.id === "allow");
        } else if (gate.question_id) {
          await todoAskReply(gate.request_id, [{ id: gate.question_id, value: action.id }]);
        }
      } catch {
        // The wait is already over — nothing left to answer.
      }
      dismiss();
    },
    [answering, dismiss],
  );

  const kind =
    item?.kind === "error" || item?.kind === "ask" || item?.kind === "confirm"
      ? item.kind
      : "done";

  return (
    <div className="notify-root">
      <div
        className={`notify-card ${shown ? "notify-card-shown" : ""}`}
        role={actions.length > 0 ? "group" : "button"}
        tabIndex={-1}
        aria-label={item?.title ?? ""}
        onMouseEnter={() => setHovering(true)}
        onMouseLeave={() => setHovering(false)}
        onClick={() => {
          // One interaction: the main window comes back, the card goes, and
          // the conversation this card speaks for is opened by the same click —
          // `session_id` is null only for a card that names no conversation
          // (a plugin's), which then just restores the window.
          invoke("focus_main_from_notify", {
            sessionId: item?.session_id ?? null,
          }).catch(() => {});
        }}
      >
        <div className="notify-card-main">
          <img
            className="notify-card-art"
            src={noticeImage}
            alt=""
            draggable={false}
          />
          <div className="notify-card-text">
            <span className={`notify-card-title kind-${kind}`}>{item?.title}</span>
            <span className="notify-card-body">{item?.body}</span>
          </div>
        </div>
        {actions.length > 0 && (
          <div className="notify-card-actions">
            {actions.map((action) => (
              <button
                key={action.id}
                type="button"
                className={`notify-card-btn${action.tone === "danger" ? " notify-card-btn-danger" : ""}`}
                disabled={answering !== null}
                onClick={(event) => {
                  // The click answers the gate; it must not also run the
                  // card's own click (focus the main window).
                  event.stopPropagation();
                  answer(action);
                }}
              >
                {action.label}
              </button>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

ReactDOM.createRoot(document.getElementById("notify-root") as HTMLElement).render(<App />);
