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
//! - the window never steals focus on show (`focus: false` + a hidden show);
//!   it holds a stack of up to [`MAX_CARDS`] cards, bottom-right, oldest on
//!   top, and is resized to the stack before every emit
//! - a card is dismissed by its own 6 s timer (`notify.tsx`, hover pauses it),
//!   by its `id` when its gate closes or it is answered, by a click (which
//!   also focuses the main window and re-assigns the conversation the card
//!   named), by its hard cap, or — with every other card — when the main
//!   window gains focus (`Focused(true)` in `lib.rs`'s window event handler)
//! - a card that announces a blocked gate (an approval, a `todos ask`
//!   question) carries that gate plus its inline answers (`NotifyGate`,
//!   `actions`) and can be answered from the card itself; a card with an
//!   action row is the taller of the card's two fixed sizes, and a gate card
//!   runs no 6 s timer — it stays until the gate closes (the card
//!   answers `confirm_command` / `todo_ask_reply` itself and drops on the
//!   backend's `confirm-closed` / `todo-ask-closed`), it is answered, or the
//!   backend's 2-minute hard cap fires
//! - its `CloseRequested` is intercepted, so a stray close only hides it and the
//!   card survives app-lifetime; the single destroy path is the main window's
//!   teardown in `lib.rs`, which removes the card first so the runtime's
//!   `windows.is_empty()` exit can fire on its own

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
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

/// One row button of a card's action row.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct NotifyAction {
    /// The wire value the click sends back: `allow` / `deny` for an approval,
    /// the option's own text for a question answer, `retry` for a failed turn.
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
/// click-to-open cards (no gate, no actions).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct NotifyGate {
    /// The pending wait's request id — the reply commands match it, and the
    /// card drops itself when the backend announces its close.
    pub request_id: String,
    /// The question a `todos ask` answer belongs to (the reply is a list of
    /// `{id, value}`). Absent on an approval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question_id: Option<String>,
}

/// One card of the stack — the payload `notify-show` carries, one list entry
/// per card.
#[derive(Serialize, Clone)]
struct NotifyCard {
    /// This card's id: a dismiss names exactly the card it means, and the ids
    /// only ever increase.
    id: u64,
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
    /// The card's buttons, in display order; empty = no action row. Whether
    /// this is empty also picks the card's height and the card's own height.
    /// Always serialised, empty list included: the card webview's `NotifyCard`
    /// types `actions` as a required array and reads `.length` on it — a
    /// skipped field came back `undefined` there and took the whole card
    /// window down to a blank (white) webview on every plain toast.
    actions: Vec<NotifyAction>,
}

/// The cards on screen, oldest first: the window stacks them top to bottom.
static CARDS: Mutex<Vec<NotifyCard>> = Mutex::new(Vec::new());
/// A card that was shown, kept for the menu bar's recent-alert rows: the card
/// itself is transient (it leaves the stack on its own), but what happened
/// while the user was away should stay readable from the menu.
#[derive(Clone)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) struct RecentCard {
    pub card_id: u64,
    pub title: String,
    pub body: String,
    pub session_id: Option<String>,
}
/// The cards shown so far, oldest first — [`recent_cards`] hands them back
/// newest first.
static RECENT: Mutex<VecDeque<RecentCard>> = Mutex::new(VecDeque::new());
/// How many shown cards the recent list keeps.
const MAX_RECENT: usize = 8;

/// Remember one shown card, keeping only the newest [`MAX_RECENT`].
fn remember_recent(recent: &mut VecDeque<RecentCard>, card: RecentCard) {
    recent.push_back(card);
    while recent.len() > MAX_RECENT {
        recent.pop_front();
    }
}

/// The cards shown so far, newest first — the menu bar's recent-alert rows.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn recent_cards() -> Vec<RecentCard> {
    crate::util::lock_recover(&RECENT).iter().rev().cloned().collect()
}
/// Card ids. Every card carries one, so a dismiss (its own timer, an answered
/// gate, a closed gate) names exactly the card it means.
static CARD_SEQ: AtomicU64 = AtomicU64::new(0);
/// How many cards the stack holds. A card past the cap drops the oldest toast
/// (the oldest card without a gate — a gate card stays, because its answer row
/// is the only one the user can see while the wait is open); when every card
/// holds one, the oldest goes.
const MAX_CARDS: usize = 3;
/// Vertical gap between two stacked cards (logical px) — `.notify-root`'s gap
/// in `src/App.css`.
const CARD_GAP: f64 = 8.0;

/// A card's height: the taller of the two fixed sizes when it carries an
/// action row. `notify.tsx`'s `.notify-card` keys off the same condition
/// (`.notify-card` vs. its action row), so the painted surface always covers
/// the window.
fn card_height(card: &NotifyCard) -> f64 {
    if card.actions.is_empty() {
        CARD_HEIGHT
    } else {
        CARD_HEIGHT_ACTIONS
    }
}

/// The stack's height: its cards plus one gap between neighbours — the size
/// the window is resized to before every emit.
fn stack_height(cards: &[NotifyCard]) -> f64 {
    let sum: f64 = cards.iter().map(card_height).sum();
    sum + CARD_GAP * (cards.len().saturating_sub(1)) as f64
}

/// Push one card onto the stack, paying the cap: the oldest toast goes (a gate
/// card stays — its answer row is the only one the user can see while the wait
/// is open), or the oldest card outright when every card is a gate.
fn push_card(cards: &mut Vec<NotifyCard>, card: NotifyCard) {
    cards.push(card);
    while cards.len() > MAX_CARDS {
        let drop_at = cards
            .iter()
            .position(|card| card.gate.is_none())
            .unwrap_or(0);
        cards.remove(drop_at);
    }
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
    // The show path (`present_cards`) relies on this — the user's current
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

/// Put one card on the stack: `title` / `body` are the card's two lines,
/// `kind` (`"done"` / `"error"` / `"ask"` / `"confirm"`) is the semantic status
/// the UI colours the title from, and `session_id` is the conversation the
/// card speaks for (`None` for a card a plugin raised) — the click reads it
/// back, so the card is the only place the id has to travel.
///
/// `gate` is the blocked wait the card can answer in place, if any (it selects
/// the longer hard cap and rides along to the webview); `actions` are the
/// card's buttons — empty is the plain toast, and the button row selects the
/// taller card size.
pub(crate) async fn show_notify_card(
    app: AppHandle,
    title: String,
    body: String,
    kind: String,
    session_id: Option<String>,
    gate: Option<NotifyGate>,
    actions: Option<Vec<NotifyAction>>,
) -> Result<(), String> {
    // The card may not exist yet: the prewarm task creates it a few seconds
    // after startup, and an earlier toast creates it here. A freshly created
    // webview needs its page load before it can render or listen, so the
    // first use waits for the mount signal (`NOTIFY_READY`, set by the card's
    // mount call of `refresh_notify_backdrop`) instead of showing a blank
    // card and losing the event. A card that never answers still shows after
    // the deadline and is dropped by its hard cap later.
    let created = app.get_webview_window(NOTIFY_WINDOW).is_none();
    let app_for_build = app.clone();
    let _window = tauri::async_runtime::spawn_blocking(move || ensure_notify_window(&app_for_build))
        .await
        .map_err(|e| format!("notify window task failed: {e}"))??;
    if created {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !NOTIFY_READY.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }

    let is_gate_card = gate.is_some();
    let id = CARD_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    let card = NotifyCard {
        id,
        title,
        body,
        kind,
        session_id,
        gate,
        actions: actions.unwrap_or_default(),
    };
    remember_recent(
        &mut crate::util::lock_recover(&RECENT),
        RecentCard {
            card_id: card.id,
            title: card.title.clone(),
            body: card.body.clone(),
            session_id: card.session_id.clone(),
        },
    );
    push_card(&mut crate::util::lock_recover(&CARDS), card);
    present_cards(&app)?;
    // The menu bar's recent-alert rows read the same list.
    crate::platform::refresh_status_menu(&app);
    // A card went up: one of the moments the menu bar rabbit smiles on.
    crate::platform::tray_smile();

    // Insurance against a card webview that never answered (load failure, dev
    // reload): the card leaves the stack after its cap, hovered or not. A gate
    // card's wait can outlive a toast's 30 s — it gets the longer cap, and its
    // own close usually ends it first.
    let cap = if is_gate_card {
        GATE_HARD_CAP_SECS
    } else {
        TOAST_HARD_CAP_SECS
    };
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(cap)).await;
        dismiss_card(&handle, id);
    });
    Ok(())
}

/// Emit the current stack to the card webview, size the window to it and show
/// it — the one place the card window is resized, placed, fed and shown, so
/// the painted surface and the window can never disagree. An empty stack hides
/// the window.
fn present_cards(app: &AppHandle) -> Result<(), String> {
    let window = app
        .get_webview_window(NOTIFY_WINDOW)
        .ok_or_else(|| "notify window missing".to_string())?;
    let cards = crate::util::lock_recover(&CARDS).clone();
    if cards.is_empty() {
        let _ = window.hide();
        return Ok(());
    }
    let height = stack_height(&cards);
    if let Err(err) = window.set_size(tauri::Size::Logical(tauri::LogicalSize::new(
        CARD_WIDTH, height,
    ))) {
        eprintln!("notify: resize failed: {err}");
    }
    if let Err(err) = position_bottom_right(app, &window, height) {
        // A stale position is better than no notification; leave the window
        // wherever it was (first run: the config's default position).
        eprintln!("notify: placement failed: {err}");
    }
    let _ = window.set_always_on_top(true);
    crate::events::emit_to(app, NOTIFY_WINDOW, crate::events::NOTIFY_SHOW, cards);
    // The card webview listens for `notify-show` to render; the window itself
    // is only the canvas. `show()` never activates it (tao uses
    // SW_SHOWNOACTIVATE, and the builder carries `focused: false`), so the
    // user's current application keeps the foreground.
    window.show().map_err(|e| e.to_string())?;
    Ok(())
}

/// Take one card off the stack (its own 6 s timer, an answered gate, a closed
/// gate, its hard cap): the window shrinks to what is left, or hides.
pub(crate) fn dismiss_card(app: &AppHandle, card_id: u64) {
    {
        let mut cards = crate::util::lock_recover(&CARDS);
        let before = cards.len();
        cards.retain(|card| card.id != card_id);
        // Already gone: its gate closed, or the window was cleared.
        if cards.len() == before {
            return;
        }
    }
    if let Err(err) = present_cards(app) {
        eprintln!("notify: {err}");
    }
}

/// Drop every card and hide the window: the main window gained focus (a card
/// belongs to a background moment, and the moment the user looks at the app it
/// is gone), a card's turn action asked for it, or a plugin asked the card
/// away.
pub(crate) fn clear_notify_cards(app: &AppHandle) {
    crate::util::lock_recover(&CARDS).clear();
    if let Some(window) = app.get_webview_window(NOTIFY_WINDOW) {
        let _ = window.hide();
    }
}

/// A card's turn action (the failed turn's Retry): the window comes back —
/// which clears the cards — and the webview is told which conversation asked
/// for it. `session_id` is the conversation the card spoke for; `action` is
/// the verb the webview dispatches (`retry`).
pub(crate) fn notify_turn_action(app: AppHandle, session_id: Option<String>, action: String) {
    clear_notify_cards(&app);
    crate::focus_main_window(&app);
    crate::events::emit_to(
        &app,
        "main",
        crate::events::NOTIFY_TURN_ACTION,
        crate::events::NotifyTurnAction { session_id, action },
    );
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
    // Every card goes, not only the one clicked: opening the window is the
    // moment the cards stop speaking for the background.
    clear_notify_cards(&app);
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
pub(crate) fn refresh_notify_backdrop(app: AppHandle, dark: Option<bool>) -> Option<String> {
    // The mount call doubles as the readiness signal for an on-demand card
    // (see `show_notify_card`): from here the webview can receive events.
    NOTIFY_READY.store(true, Ordering::SeqCst);
    apply_notify_backdrop(&app, dark)
}

/// Apply the frosted-glass backdrop to the notification window (idempotent)
/// and write the matching attribute into its document.
///
/// Called at card mount, before every show and whenever the main window's
/// `set_window_vibrancy` command runs, so a Settings change re-tints the card
/// on the spot.
pub fn apply_notify_backdrop(app: &AppHandle, dark: Option<bool>) -> Option<String> {
    let window = app.get_webview_window(NOTIFY_WINDOW)?;
    let (level, dark) = {
        let state = app.try_state::<crate::AppState>()?;
        let config = crate::util::lock_recover(&state.config);
        (
            config
                .glass_effect
                .clone()
                .unwrap_or_else(|| "off".to_string()),
            // The card resolves `auto` against the OS and sends the answer;
            // the config's own value is only the fallback for callers that
            // have no webview to ask (the plugin bridge).
            dark.unwrap_or_else(|| config.theme.as_deref() == Some("dark")),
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


#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: u64, actions: usize, gate: bool) -> NotifyCard {
        NotifyCard {
            id,
            title: format!("card {id}"),
            body: String::new(),
            kind: "done".to_string(),
            session_id: None,
            gate: gate.then(|| NotifyGate {
                request_id: format!("req-{id}"),
                question_id: None,
            }),
            actions: (0..actions)
                .map(|i| NotifyAction {
                    id: i.to_string(),
                    label: i.to_string(),
                    tone: None,
                })
                .collect(),
        }
    }

    #[test]
    fn the_recent_list_keeps_the_newest_cards() {
        let mut recent = VecDeque::new();
        for card_id in 1..=(MAX_RECENT as u64 + 2) {
            remember_recent(
                &mut recent,
                RecentCard {
                    card_id,
                    title: format!("card {card_id}"),
                    body: String::new(),
                    session_id: None,
                },
            );
        }
        assert_eq!(recent.len(), MAX_RECENT);
        assert_eq!(
            recent.iter().map(|c| c.card_id).collect::<Vec<_>>(),
            vec![3, 4, 5, 6, 7, 8, 9, 10]
        );
    }

    #[test]
    fn the_stack_height_sums_the_cards_and_their_gaps() {
        // A plain toast is the 82px card; a card with an action row is 114.
        assert_eq!(card_height(&card(1, 0, false)), CARD_HEIGHT);
        assert_eq!(card_height(&card(2, 1, false)), CARD_HEIGHT_ACTIONS);
        assert_eq!(stack_height(&[]), 0.0);
        assert_eq!(stack_height(&[card(1, 0, false)]), 82.0);
        assert_eq!(
            stack_height(&[card(1, 0, false), card(2, 0, false)]),
            82.0 + 8.0 + 82.0
        );
        assert_eq!(
            stack_height(&[card(1, 0, false), card(2, 1, false), card(3, 1, true)]),
            82.0 + 8.0 + 114.0 + 8.0 + 114.0
        );
    }

    #[test]
    fn the_cap_drops_the_oldest_toast_and_never_a_gate_card() {
        let mut cards = Vec::new();
        push_card(&mut cards, card(1, 0, false));
        push_card(&mut cards, card(2, 0, false));
        push_card(&mut cards, card(3, 0, true));
        assert_eq!(cards.iter().map(|c| c.id).collect::<Vec<_>>(), vec![1, 2, 3]);

        // A fourth card costs the oldest toast — the gate card stays.
        push_card(&mut cards, card(4, 1, false));
        assert_eq!(cards.iter().map(|c| c.id).collect::<Vec<_>>(), vec![2, 3, 4]);

        // With every card a gate, the oldest goes rather than growing forever.
        let mut gates = Vec::new();
        for id in 1..=(MAX_CARDS as u64 + 1) {
            push_card(&mut gates, card(id, 2, true));
        }
        assert_eq!(gates.len(), MAX_CARDS);
        assert_eq!(gates.iter().map(|c| c.id).collect::<Vec<_>>(), vec![2, 3, 4]);
    }

    #[test]
    fn a_card_always_serialises_its_actions_list() {
        // The card webview types `actions` as a required array and reads
        // `.length` on it: a plain toast must still send `"actions":[]`, or
        // the render throws and the whole card window goes blank.
        let plain = serde_json::to_value(card(1, 0, false)).unwrap();
        assert_eq!(plain["actions"], serde_json::json!([]));
        assert!(plain.get("gate").is_none());

        let with_action = serde_json::to_value(card(2, 1, false)).unwrap();
        assert_eq!(with_action["actions"].as_array().unwrap().len(), 1);
    }
}
