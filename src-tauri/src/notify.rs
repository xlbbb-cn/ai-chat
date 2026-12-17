//! The desktop notification card — a second, frameless webview window.
//!
//! When a chat turn settles (done or failed) while the main window is
//! minimized or not focused, the frontend calls [`show_notify_card`]: this
//! module creates-or-reuses the `notify` window — prewarmed a few seconds
//! after startup (`lib.rs`'s setup), created on demand before that — places it
//! at the bottom-right corner of the screen, pushes the title / body to its
//! webview and shows it. The card
//! is the app's own UI (see `notify.html` / `src/notify.tsx` and the
//! `.notify-*` rules in `src/App.css`), so its frosted-glass card follows the
//! same tokens and glass levels as the main frame — an OS toast would be
//! drawn by Windows and could not carry either the app's glass look or the
//! card's artwork.
//!
//! The card's own backdrop is `crate::platform::apply_card_backdrop`: Windows
//! paints it with the same Acrylic recipe as the main window and rounds the
//! window, macOS gets a `Popover` vibrancy view (a toast card is exactly the
//! transient surface the material is for), and Linux has no compositor API to
//! ask, so the card falls back to the painted wash (`data-glass-fallback`),
//! like the main frame does.
//!
//! Behaviour contract:
//! - the window never steals focus on show (`focus: false` + a hidden show)
//! - it is hidden again by its own 6 s timer (hover pauses it), by a click
//!   (which also focuses the main window and re-assigns the conversation the
//!   card named), or when the main window gains focus (`Focused(true)` in
//!   `lib.rs`'s window event handler)
//! - a card that announces a blocked gate (an approval, a `todos ask`
//!   question) carries that gate's inline answers (`NotifyGate`) and can be
//!   answered from the card itself; it is the taller of the card's two fixed
//!   sizes and runs no 6 s timer — it stays until the gate closes (the card
//!   answers `confirm_command` / `todo_ask_reply` itself and drops on the
//!   backend's `confirm-closed` / `todo-ask-closed`), it is answered, or the
//!   backend's 2-minute hard cap fires
//! - its `CloseRequested` is intercepted, so a stray close only hides it and the
//!   card survives app-lifetime; the single destroy path is the main window's
//!   teardown in `lib.rs`, which removes the card first so the runtime's
//!   `windows.is_empty()` exit can fire on its own

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Manager, WebviewWindow};

pub const NOTIFY_WINDOW: &str = "notify";

/// The card webview is alive and its listeners are mounted. Flipped by the
/// mount call of `refresh_notify_backdrop` (notify.tsx always asks for the
/// backdrop state on mount); an on-demand card waits for it before the first
/// show, so a freshly created webview never shows blank and never loses the
/// `notify-show` event.
static NOTIFY_READY: AtomicBool = AtomicBool::new(false);

/// Serializes "check-then-build" across the two creators (the prewarm task and
/// an early toast). Without it both can observe the window missing and race
/// two same-label builds — one losing. The lock is never held across the
/// mount wait, so it cannot deadlock.
static NOTIFY_CREATE_LOCK: Mutex<()> = Mutex::new(());

/// Logical size of the card. Must match the `.notify-card` design in
/// `src/App.css` (fixed on purpose: a toast card does not resize).
const CARD_WIDTH: f64 = 348.0;
/// The card's own content height, exactly: 56px content (the artwork and the
/// two-line text column are both 56) + 2×12 padding + 2×1 hairline. A one-line
/// body and a two-line body therefore come out the same 82 — the painted
/// surface always covers the window. A taller card is clipped by the window, a
/// shorter one leaves a band of the window's own (unpainted) background
/// showing.
const CARD_HEIGHT: f64 = 82.0;
/// The card with the inline-answer row (`.notify-card-actions`): the same
/// 56px content band + an 8px gap + a 24px button row + 2×12 padding + 2×1
/// hairline. The height is chosen by whether the card carries a gate with
/// actions, never by text length — the same rule `CARD_HEIGHT` states.
const CARD_HEIGHT_ACTIONS: f64 = 114.0;
/// Gap between the card and the work-area edges (physical px).
const MARGIN_RIGHT: i32 = 12;
const MARGIN_BOTTOM: i32 = 12;
/// Hard-cap guard for a plain toast (see the spawn at the end of
/// [`show_notify_card`]).
const TOAST_HARD_CAP_SECS: u64 = 30;
/// Hard-cap guard for a gate card: the wait it announces runs up to 15 minutes
/// (`GATE_TIMEOUT_SECS`), so the 30 s toast cap cannot apply — but a gate card
/// whose webview died must still not sit on screen forever.
const GATE_HARD_CAP_SECS: u64 = 120;
/// Generation counter for the hard-cap guard: only the spawn belonging to the
/// latest show may force-hide the window.
static NOTIFY_SEQ: AtomicU64 = AtomicU64::new(0);

/// One inline answer the card offers for a blocked gate.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct NotifyAction {
    /// The wire value the click sends back: `allow` / `deny` for an approval,
    /// the option's own text for a question answer.
    pub id: String,
    /// The button's label, already in the app's UI language (the main window
    /// localises it — the card renders the payload and never looks a string
    /// up).
    pub label: String,
    /// `danger` paints the label in `--c-danger` (a deny).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<String>,
}

/// The blocked wait a card can answer in place: an approval (`confirm`) or a
/// single-question `todos ask` form. Present only when the ask is answerable in
/// one click — a question that needs typing, a multi-question form, or a sudo
/// ask whose password only the in-app dialog can collect come as plain
/// click-to-open cards.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct NotifyGate {
    /// The pending wait's request id — the reply commands match it, and the
    /// card drops itself when the backend announces its close.
    pub request_id: String,
    /// The question a `todos ask` answer belongs to (the reply is a list of
    /// `{id, value}`). Absent on an approval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question_id: Option<String>,
    /// Buttons in display order. The card draws the action row only when this
    /// is non-empty.
    pub actions: Vec<NotifyAction>,
}

/// Whether a card draws the inline-answer row. The window height and
/// `notify.tsx`'s `.notify-card-actions` both key off this one condition.
fn has_action_row(gate: Option<&NotifyGate>) -> bool {
    gate.is_some_and(|g| !g.actions.is_empty())
}

#[derive(Serialize, Clone)]
struct NotifyPayload {
    title: String,
    body: String,
    kind: String,
    /// The conversation the card is about, if any: `focus_main_from_notify`
    /// hands it back to the webview so the click lands *on that conversation*
    /// instead of on whatever was open when the turn settled.
    session_id: Option<String>,
    /// The blocked gate this card speaks for, when it is the card of one.
    #[serde(skip_serializing_if = "Option::is_none")]
    gate: Option<NotifyGate>,
}

/// Create the notification card window, or return the existing one.
///
/// The window used to be declared in `tauri.conf.json`, which paid a full
/// second webview (renderer process, the 355 KB card artwork, the shared
/// stylesheet) before the main window's first paint. It is now created by the
/// prewarm task a few seconds after startup (`lib.rs`'s setup), and on demand
/// here when a toast arrives earlier than that.
///
/// Blocking (WebView2 window creation) — call from `spawn_blocking` or a sync
/// command thread, never directly inside an async task body.
pub fn ensure_notify_window(app: &AppHandle) -> Result<WebviewWindow, String> {
    // Poisoning a mutex that only guards creation is harmless — proceed.
    let _guard = NOTIFY_CREATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(window) = app.get_webview_window(NOTIFY_WINDOW) {
        return Ok(window);
    }
    let builder = tauri::WebviewWindowBuilder::new(
        app,
        NOTIFY_WINDOW,
        tauri::WebviewUrl::App("notify.html".into()),
    )
    // Mirrors the previous `notify` entry in `tauri.conf.json` exactly:
    // hidden, frameless, no shadow, outside the task bar, never activated.
    // The show path (`window.show()`) relies on this — the user's current
    // application must keep the foreground.
    .title("Rabbit Chat Studio")
    .inner_size(CARD_WIDTH, CARD_HEIGHT)
    .visible(false)
    .decorations(false)
    .shadow(false)
    // Transparent on every platform: the app enables `macos-private-api`
    // (`Cargo.toml`), so the card's `Popover` sheet is visible on macOS too —
    // while that feature was off the material sat behind an opaque WKWebView and
    // the card's glass never showed there.
    .transparent(true);

    let window = builder
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .skip_taskbar(true)
        .focused(false)
        .always_on_top(true)
        .build()
        .map_err(|e| e.to_string())?;
    // Release only (see `platform/windows/context_menu.rs`): a toast whose
    // right-click offered "Reload", "Save as…" and "Inspect" would be the last
    // browser surface left in the app.
    crate::platform::disable_default_context_menu(&window);
    Ok(window)
}

/// Show the notification card with `title` / `body`.
///
/// `kind` is `"done"` or `"error"` — the card UI colours the title from it
/// (semantic status only, per docs/agents/DESIGN.md).
///
/// `session_id` is the conversation the card speaks for (`None` for a card a
/// plugin raised): the click reads it back from the payload, so the card is the
/// only place the id has to travel.
///
/// `gate` is the blocked wait the card can answer in place, if any: it selects
/// the taller card size and the longer hard cap, and travels to the webview as
/// part of the payload.
pub(crate) async fn show_notify_card(
    app: AppHandle,
    title: String,
    body: String,
    kind: String,
    session_id: Option<String>,
    gate: Option<NotifyGate>,
) -> Result<(), String> {
    // The card may not exist yet: the prewarm task creates it a few seconds
    // after startup, and an earlier toast creates it here. A freshly created
    // webview needs its page load before it can render or listen, so the
    // first use waits for the mount signal (`NOTIFY_READY`, set by the card's
    // mount call of `refresh_notify_backdrop`) instead of showing a blank
    // card and losing the event. A card that never answers still shows after
    // the deadline and is force-hidden 30 s later, as before.
    let created = app.get_webview_window(NOTIFY_WINDOW).is_none();
    let app_for_build = app.clone();
    let window = tauri::async_runtime::spawn_blocking(move || ensure_notify_window(&app_for_build))
        .await
        .map_err(|e| format!("notify window task failed: {e}"))??;
    if created {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !NOTIFY_READY.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }
    // A gate card is the taller of the card's two fixed sizes. Resize before
    // placing, so the painted surface and the bottom-right corner agree.
    let card_has_actions = has_action_row(gate.as_ref());
    let height = if card_has_actions {
        CARD_HEIGHT_ACTIONS
    } else {
        CARD_HEIGHT
    };
    if let Err(err) = window.set_size(tauri::Size::Logical(tauri::LogicalSize::new(
        CARD_WIDTH, height,
    ))) {
        eprintln!("notify: resize failed: {err}");
    }
    if let Err(err) = position_bottom_right(&app, &window, height) {
        // A stale position is better than no notification; leave the window
        // wherever it was (first run: the config's default position).
        eprintln!("notify: placement failed: {err}");
    }
    let _ = window.set_always_on_top(true);
    crate::events::emit_to(
        &app,
        NOTIFY_WINDOW,
        crate::events::NOTIFY_SHOW,
        NotifyPayload { title, body, kind, session_id, gate },
    );
    // The card webview listens for `notify-show` to render; the window itself
    // is only the canvas. `show()` never activates it (tao uses
    // SW_SHOWNOACTIVATE, and the builder carries `focused: false`), so the
    // user's current application keeps the foreground.
    window.show().map_err(|e| e.to_string())?;

    // Insurance against a card webview that never answered (load failure, dev
    // reload): the card is always gone after its cap, hovered or not. A gate
    // card's wait can outlive a toast's 30 s — it gets the longer cap, and its
    // own close usually ends it first. A newer show bumps the generation, so
    // only the latest card can be force-hidden.
    let seq = NOTIFY_SEQ.fetch_add(1, Ordering::SeqCst);
    let handle = app.clone();
    let cap = if card_has_actions {
        GATE_HARD_CAP_SECS
    } else {
        TOAST_HARD_CAP_SECS
    };
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(cap)).await;
        if NOTIFY_SEQ.load(Ordering::SeqCst) != seq {
            return;
        }
        if let Some(window) = handle.get_webview_window(NOTIFY_WINDOW) {
            if window.is_visible().unwrap_or(false) {
                let _ = window.hide();
            }
        }
    });
    Ok(())
}

/// Hide the card. Called by the card UI itself (auto-dismiss timer).
pub(crate) fn hide_notify_card(window: WebviewWindow) {
    let _ = window.hide();
}

/// Clicking the card hides it and brings the main window back, un-minimized
/// and focused — the toast's one interaction, mirroring a system toast click.
///
/// When the card names a conversation, the main webview is told to open it in
/// the same breath: the click means "show me that reply", and the reply may
/// belong to a conversation the user left behind (it is in the history, or its
/// turn is still running as a background driver). The event is addressed to the
/// `main` window by label and never awaited — the card is already gone.
pub(crate) fn focus_main_from_notify(
    app: AppHandle,
    window: WebviewWindow,
    session_id: Option<String>,
) {
    let _ = window.hide();
    crate::focus_main_window(&app);
    if let Some(session_id) = session_id {
        crate::events::emit_to(
            &app,
            "main",
            crate::events::NOTIFY_OPEN_SESSION,
            crate::events::NotifyOpen { session_id },
        );
    }
}

/// The card window asks for the current backdrop state on mount and before
/// every show, instead of being pushed one: an `eval` from `setup` can race
/// the webview load and the attribute would be silently lost. Returns the
/// backdrop kind in effect (`mica` / `acrylic` / `vibrancy`) or `None` —
/// `None` means the card paints its own fallback wash.
pub(crate) fn refresh_notify_backdrop(app: AppHandle) -> Option<String> {
    // The mount call doubles as the readiness signal for an on-demand card
    // (see `show_notify_card`): from here the webview can receive events.
    NOTIFY_READY.store(true, Ordering::SeqCst);
    apply_notify_backdrop(&app)
}

/// Apply the frosted-glass backdrop to the notification window (idempotent)
/// and write the matching attribute into its document.
///
/// Called at card mount, before every show and whenever the main window's
/// `set_window_vibrancy` command runs, so a Settings change re-tints the card
/// on the spot.
pub fn apply_notify_backdrop(app: &AppHandle) -> Option<String> {
    let window = app.get_webview_window(NOTIFY_WINDOW)?;
    let (level, dark) = {
        let state = app.try_state::<crate::AppState>()?;
        let config = crate::util::lock_recover(&state.config);
        (
            config
                .glass_effect
                .clone()
                .unwrap_or_else(|| "off".to_string()),
            config.theme.as_deref() == Some("dark"),
        )
    };
    // Each platform answers its own card material (`platform::apply_card_backdrop`):
    // Windows carries the main window's Acrylic recipe over and rounds the card
    // window, macOS picks `Popover` (a toast is a popover, not a window — it
    // must not stack the frame's `UnderWindowBackground` sheet underneath its
    // own), Linux answers `None` (fallback wash).
    let kind = crate::platform::apply_card_backdrop(&window, &level, dark);
    let script = match kind {
        Some(k) => format!(
            "document.documentElement.setAttribute('data-vibrancy','{k}');\
             document.documentElement.removeAttribute('data-glass-fallback');"
        ),
        None => "document.documentElement.removeAttribute('data-vibrancy');\
                 document.documentElement.setAttribute('data-glass-fallback','');"
            .to_string(),
    };
    let _ = window.eval(&script);
    kind.map(str::to_string)
}

/// Place the card at the bottom-right of the area it may occupy, so it reads
/// like the system's own toast position.
fn position_bottom_right(
    app: &AppHandle,
    window: &WebviewWindow,
    height: f64,
) -> Result<(), String> {
    let (right, bottom, extra_bottom) = crate::platform::card_work_area(app)?;
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    let w = (CARD_WIDTH * scale).round() as i32;
    let h = (height * scale).round() as i32;
    let x = (right - MARGIN_RIGHT - w).max(0);
    let y = (bottom - extra_bottom - MARGIN_BOTTOM - h).max(0);
    window
        .set_position(tauri::PhysicalPosition::new(x, y))
        .map_err(|e| e.to_string())
}

