//! The macOS menu bar status item: the homepage rabbit, blinking, with the
//! running-session count as its badge.
//!
//! - **Icon**: the homepage empty-state face (`DREAM_FACE` in `src/App.tsx` —
//!   a round head and two tall eyes), rendered here as a template bitmap
//!   (black, shape in the alpha channel) so macOS tints it for the light/dark
//!   menu bar. The head fills the 18pt the menu bar reserves, so it sits at
//!   the same weight as the system's own glyphs. The eyes are transparent
//!   holes, the counterpart of the homepage's `--c-bg` fill; the blink swaps in
//!   a squashed-eye frame on the same 4.6s cycle as the CSS animation.
//! - **Left click**: show the main window and focus it — the status item is
//!   the app's persistent entry point, so it has to bring the window back from
//!   minimized or hidden.
//! - **Right click**: opens a menu — *New Chat* (bring the window forward,
//!   then `tray-new-chat`, on which the frontend runs the New chat path: hand
//!   a running foreground turn off to its driver, then reset the view), a
//!   separator, and *Quit*. Both labels follow the app's UI language
//!   (`config.language`).
//! - **Badge**: `TrayIcon::set_title` prints the count of running sessions
//!   beside the icon (hidden at 0). The count is fed by the `turn-state`
//!   stream — the same source as the History panel and toolbar counters — with
//!   one entry per `session_id`.
//! - **Waiting for the user**: a blocked gate (an approval or a `todos ask`
//!   form, counted from `AppState.confirm`) outranks the running count — the
//!   badge becomes `!<n>` and the tooltip names the wait, because that is the
//!   one thing on the bar the user has to answer.
//!
//! Only the primary instance installs the item (`multi-instance` shadow
//! windows do not add a second rabbit).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

/// The tray icon's id, so the blink task and the badge can find it again.
const TRAY_ID: &str = "rabbit-status";

/// The right-click menu's New Chat item. The webview event it triggers is
/// `crate::events::TRAY_NEW_CHAT`.
const NEW_CHAT_MENU_ID: &str = "tray-new-chat";

/// The bitmap's pixel size. `tray-icon` scales the image to 18pt high, so
/// 36 px is that height at 2x (Retina); the width is a little wider than tall
/// because the face itself is (34:32 in the homepage's 64-unit viewBox).
const ICON_W_PX: u32 = 40;
const ICON_H_PX: u32 = 36;

/// How tall the head is drawn: the 18pt menu bar height minus a hair, so the
/// face reads at the same size as the system's own menu bar glyphs. Trimmed to
/// 4/5 of the full-height first cut (35 px → 28 px, ≈14pt of the 18pt item):
/// at full height it read slightly large beside its neighbours. (The original
/// cut mapped the whole 64-unit viewBox onto the canvas, which left the head
/// at 9pt — visibly tiny.)
const HEAD_FILL_PX: f32 = 28.0;

/// Supersampling per axis for the anti-aliased ellipse edges.
const SUPERSAMPLE: u32 = 4;

/// One blink cycle, matching `.rabbit-hop .rabbit-hop-eye` in `src/App.css`
/// (`rabbit-hop-blink 4.6s`); the eyes are squashed for the short tail of the
/// cycle.
const BLINK_CYCLE_MS: u64 = 4600;
const BLINK_CLOSED_MS: u64 = 160;
const BLINK_OPEN_MS: u64 = BLINK_CYCLE_MS - BLINK_CLOSED_MS;

// The homepage face's geometry — `DREAM_FACE`, viewBox 64×64.
const HEAD_RX: f32 = 17.0;
const HEAD_RY: f32 = 16.0;
const EYE_RX: f32 = 2.4;
const EYE_RY: f32 = 4.6;
/// Eye centre offsets from the face centre, in viewBox units.
const EYE_CX_OFFSET: f32 = 6.5;
const EYE_CY_OFFSET: f32 = -1.5;
/// The CSS blink squashes the eye to `scaleY(0.1)`; at 18pt that is a fraction
/// of a pixel and would vanish, so the closed frame keeps a thin line instead.
const EYE_CLOSED_SCALE: f32 = 0.1;
const EYE_CLOSED_MIN_HALF_PX: f32 = 0.9;

/// Sessions with a running turn, as announced on `turn-state` — the count the
/// badge shows.
static RUNNING_SESSIONS: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Conversations blocked on the user right now (an approval or a `todos ask`
/// form). Fed by [`note_gates`], which `crate::note_gates` calls after every
/// gate slot change — the backend's slots are the truth, not a frontend count.
static WAITING_GATES: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy)]
struct Ellipse {
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
}

impl Ellipse {
    fn contains(&self, x: f32, y: f32) -> bool {
        let dx = (x - self.cx) / self.rx;
        let dy = (y - self.cy) / self.ry;
        dx * dx + dy * dy <= 1.0
    }
}

/// Badge text for the menu bar title (`TrayIcon::set_title` on macOS prints it
/// beside the icon), hidden when there is nothing to say.
///
/// A gate waiting for the user outranks the running count and carries a
/// leading `!`, so `1` (one conversation is working) can never be read as the
/// same thing as `!1` (one conversation is blocked on you).
fn badge_title(running: usize, waiting: usize) -> Option<String> {
    if waiting > 0 {
        return Some(format!("!{waiting}"));
    }
    (running > 0).then(|| running.to_string())
}

/// Add or remove one session from the running list, returning how many are
/// running now. Mirrors the frontend's `runningSessions` map, which is fed the
/// same `turn-state` stream: `running: true` marks a session running (a repeat
/// announcement for a session already marked changes nothing), `false` clears
/// it.
fn track_running(running: &mut Vec<String>, session_id: &str, started: bool) -> usize {
    if started {
        if !running.iter().any(|s| s == session_id) {
            running.push(session_id.to_string());
        }
    } else {
        running.retain(|s| s != session_id);
    }
    running.len()
}

/// The right-click menu's labels in the app's own UI language.
struct Labels {
    new_chat: &'static str,
    quit: &'static str,
    /// What the tooltip calls a conversation blocked on the user
    /// ("waiting for you").
    waiting: &'static str,
}

/// Labels for a config `language` value (`en`, `zh-CN`; a pre-3.14 `zh-TW`
/// reads as `zh-CN`). English is the UI's fallback locale, so it covers an
/// unset or unknown value too. `new_chat` is the same string as the `newChat`
/// message key in `src/i18n/messages/{en,zh-CN}.ts`.
fn labels_for(language: Option<&str>) -> Labels {
    match language {
        Some("zh-CN") | Some("zh-TW") => Labels {
            new_chat: "新建对话",
            quit: "退出 Rabbit Chat Studio",
            waiting: "待你应答",
        },
        _ => Labels {
            new_chat: "New Chat",
            quit: "Quit Rabbit Chat Studio",
            waiting: "waiting for you",
        },
    }
}

/// The tooltip: the app's name, plus the wait when a gate is open. The name
/// alone is what an idle bar says; a bar asking for an answer says so on
/// hover, where the `!<n>` badge is invisible.
fn tooltip_text(labels: &Labels, waiting: usize) -> String {
    if waiting == 0 {
        "Rabbit Chat Studio".to_string()
    } else {
        format!("Rabbit Chat Studio — {waiting} {}", labels.waiting)
    }
}

fn labels(app: &AppHandle) -> Labels {
    let language = app
        .try_state::<crate::AppState>()
        .and_then(|state| crate::util::lock_recover(&state.config).language.clone())
        // No pinned choice (platform could not detect one at first launch): ask
        // the OS now, the same mapping the frontend's detection mirrors.
        .or_else(|| crate::system_locale::detect().map(str::to_string));
    labels_for(language.as_deref())
}

/// Write the badge and the tooltip from the two counters the bar tracks.
fn apply_badge(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let running = crate::util::lock_recover(&RUNNING_SESSIONS).len();
    let waiting = WAITING_GATES.load(Ordering::SeqCst);
    let _ = tray.set_title(badge_title(running, waiting));
    let _ = tray.set_tooltip(Some(tooltip_text(&labels(app), waiting)));
}

/// One blink frame of the menu bar rabbit as a template bitmap: black with the
/// shape in the alpha channel (macOS tints a template image itself, so it
/// follows the light/dark menu bar), the eyes cut out as transparent holes —
/// the homepage draws them in `--c-bg`, the same "let the background through"
/// on a template icon.
fn render_rabbit(width: u32, height: u32, eyes_closed: bool) -> Vec<u8> {
    let scale = HEAD_FILL_PX / (2.0 * HEAD_RY);
    let center_x = width as f32 / 2.0;
    let center_y = height as f32 / 2.0;
    let head = Ellipse {
        cx: center_x,
        cy: center_y,
        rx: HEAD_RX * scale,
        ry: HEAD_RY * scale,
    };
    let eye_ry = if eyes_closed {
        (EYE_RY * scale * EYE_CLOSED_SCALE).max(EYE_CLOSED_MIN_HALF_PX)
    } else {
        EYE_RY * scale
    };
    let eyes = [
        Ellipse {
            cx: center_x - EYE_CX_OFFSET * scale,
            cy: center_y + EYE_CY_OFFSET * scale,
            rx: EYE_RX * scale,
            ry: eye_ry,
        },
        Ellipse {
            cx: center_x + EYE_CX_OFFSET * scale,
            cy: center_y + EYE_CY_OFFSET * scale,
            rx: EYE_RX * scale,
            ry: eye_ry,
        },
    ];
    let samples = (SUPERSAMPLE * SUPERSAMPLE) as f32;
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    for py in 0..height {
        for px in 0..width {
            let mut ink = 0u32;
            for sy in 0..SUPERSAMPLE {
                for sx in 0..SUPERSAMPLE {
                    let x = px as f32 + (sx as f32 + 0.5) / SUPERSAMPLE as f32;
                    let y = py as f32 + (sy as f32 + 0.5) / SUPERSAMPLE as f32;
                    if head.contains(x, y) && !eyes.iter().any(|eye| eye.contains(x, y)) {
                        ink += 1;
                    }
                }
            }
            if ink > 0 {
                let alpha = ((ink as f32 / samples) * 255.0).round() as u8;
                let idx = ((py * width + px) * 4) as usize;
                // RGB stays 0: the template channel is alpha.
                rgba[idx + 3] = alpha;
            }
        }
    }
    rgba
}

fn rabbit_icon(eyes_closed: bool) -> Image<'static> {
    Image::new_owned(
        render_rabbit(ICON_W_PX, ICON_H_PX, eyes_closed),
        ICON_W_PX,
        ICON_H_PX,
    )
}

/// Right-click menu: start a new conversation, or quit the app.
fn build_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let labels = labels(app);
    let new_chat = MenuItem::with_id(app, NEW_CHAT_MENU_ID, labels.new_chat, true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit = PredefinedMenuItem::quit(app, Some(labels.quit))?;
    Menu::with_items(app, &[&new_chat, &separator, &quit])
}

/// Install the menu bar status item — primary instance only.
pub(crate) fn setup_status_bar(app: &AppHandle) {
    let primary = app
        .try_state::<crate::AppState>()
        .is_some_and(|state| state.instance.is_primary());
    if !primary {
        return;
    }
    let built = build_menu(app).and_then(|menu| {
        TrayIconBuilder::with_id(TRAY_ID)
            .icon(rabbit_icon(false))
            .icon_as_template(true)
            .tooltip("Rabbit Chat Studio")
            .menu(&menu)
            // Only the right click opens the menu; the left click stays a
            // plain event (focus the window).
            .show_menu_on_left_click(false)
            .on_tray_icon_event(|tray, event| {
                if let TrayIconEvent::Click {
                    button,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    handle_click(tray.app_handle(), button);
                }
            })
            .on_menu_event(|app, event| {
                if event.id().as_ref() == NEW_CHAT_MENU_ID {
                    new_conversation(app);
                }
            })
            .build(app)
    });
    if let Err(err) = built {
        if let Some(state) = app.try_state::<crate::AppState>() {
            crate::util::lock_recover(&state.logger)
                .log("WARN", &format!("Status bar item unavailable: {err}"));
        }
        return;
    }
    // The badge may already have a count when the item appears (an early
    // plugin turn); apply whatever the stream has recorded so far.
    apply_badge(app);

    // Blink: the same 4.6s cycle as the homepage face. Both frames are rendered
    // once; the task swaps them with the atomic template setter so a swap never
    // drops the template flag (which would flicker and lose the light/dark
    // tint).
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let open = rabbit_icon(false);
        let closed = rabbit_icon(true);
        let mut open_phase = true;
        loop {
            let wait = if open_phase {
                BLINK_OPEN_MS
            } else {
                BLINK_CLOSED_MS
            };
            tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
            open_phase = !open_phase;
            let Some(tray) = handle.tray_by_id(TRAY_ID) else {
                break;
            };
            let frame = if open_phase {
                open.clone()
            } else {
                closed.clone()
            };
            let _ = tray.set_icon_with_as_template(Some(frame), true);
        }
    });
}

/// Left click brings the window back (the menu bar item outlives the window).
/// The right click belongs to the menu — `tray-icon` opens it on right mouse
/// down and still reports the click here, so the button is ignored.
fn handle_click(app: &AppHandle, button: MouseButton) {
    if let MouseButton::Left = button {
        crate::focus_main_window(app);
    }
}

/// The menu's New Chat item: bring the window forward (a fresh conversation is
/// invisible behind the screen), then tell the webview to reset to it.
fn new_conversation(app: &AppHandle) {
    crate::focus_main_window(app);
    crate::events::emit(app, crate::events::TRAY_NEW_CHAT, ());
}

/// Keep the running badge in step with one `turn-state` announcement.
pub(crate) fn note_turn_state(app: &AppHandle, state: &crate::events::TurnState) {
    {
        let mut running = crate::util::lock_recover(&RUNNING_SESSIONS);
        track_running(&mut running, &state.session_id, state.running);
    }
    apply_badge(app);
}

/// How many conversations are blocked on the user — an approval or a question
/// form. Called by `crate::note_gates` whenever a gate slot changes.
pub(crate) fn note_gates(app: &AppHandle, waiting: usize) {
    WAITING_GATES.store(waiting, Ordering::SeqCst);
    apply_badge(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha_at(rgba: &[u8], width: u32, x: u32, y: u32) -> u8 {
        rgba[((y * width + x) * 4 + 3) as usize]
    }

    #[test]
    fn the_icon_is_a_template_bitmap_with_transparent_corners() {
        let rgba = render_rabbit(ICON_W_PX, ICON_H_PX, false);
        assert_eq!(rgba.len(), (ICON_W_PX * ICON_H_PX * 4) as usize);
        // Template: black with the shape in the alpha channel.
        assert!(rgba
            .chunks(4)
            .all(|px| px[0] == 0 && px[1] == 0 && px[2] == 0));
        // Corners outside the round head stay empty, the middle is solid.
        assert_eq!(alpha_at(&rgba, ICON_W_PX, 0, 0), 0);
        assert_eq!(
            alpha_at(&rgba, ICON_W_PX, ICON_W_PX / 2, ICON_H_PX / 2),
            255
        );
        // The head fills the height the menu bar gives the item (the first cut
        // mapped the whole 64-unit viewBox onto the canvas and read at half
        // size beside the system's own glyphs).
        // Trimmed to 4/5: the head spans the middle 28 of the 36 rows and
        // leaves a margin at the top and bottom.
        let margin = ((ICON_H_PX as f32 - HEAD_FILL_PX) / 2.0).round() as u32;
        assert_eq!(alpha_at(&rgba, ICON_W_PX, ICON_W_PX / 2, margin), 255);
        assert_eq!(
            alpha_at(&rgba, ICON_W_PX, ICON_W_PX / 2, ICON_H_PX - 1 - margin),
            255
        );
        assert_eq!(alpha_at(&rgba, ICON_W_PX, ICON_W_PX / 2, 0), 0);
        assert_eq!(
            alpha_at(&rgba, ICON_W_PX, ICON_W_PX / 2, ICON_H_PX - 1),
            0
        );
    }

    #[test]
    fn the_blink_cuts_the_eyes_into_the_head() {
        let open = render_rabbit(ICON_W_PX, ICON_H_PX, false);
        let closed = render_rabbit(ICON_W_PX, ICON_H_PX, true);
        let scale = HEAD_FILL_PX / (2.0 * HEAD_RY);
        let center_x = ICON_W_PX as f32 / 2.0;
        let center_y = ICON_H_PX as f32 / 2.0;
        let eye_x = (center_x - EYE_CX_OFFSET * scale).round() as u32;
        let eye_y = (center_y + EYE_CY_OFFSET * scale).round() as u32;
        // The centre of the left eye is a hole in both frames ...
        assert_eq!(alpha_at(&open, ICON_W_PX, eye_x, eye_y), 0);
        assert!(alpha_at(&closed, ICON_W_PX, eye_x, eye_y) < 255);
        // ... but three pixels above it the open eye is still a hole while
        // the squashed closed eye has solid head there.
        let above = eye_y - 3;
        assert_eq!(alpha_at(&open, ICON_W_PX, eye_x, above), 0);
        assert_eq!(alpha_at(&closed, ICON_W_PX, eye_x, above), 255);
    }

    #[test]
    fn the_badge_title_counts_running_sessions_and_hides_zero() {
        assert_eq!(badge_title(0, 0), None);
        assert_eq!(badge_title(1, 0).as_deref(), Some("1"));
        assert_eq!(badge_title(12, 0).as_deref(), Some("12"));
        // A blocked gate outranks the running count and says so with `!`.
        assert_eq!(badge_title(0, 1).as_deref(), Some("!1"));
        assert_eq!(badge_title(3, 2).as_deref(), Some("!2"));

        let mut running = Vec::new();
        assert_eq!(track_running(&mut running, "a", true), 1);
        // A repeat start for the same session does not count twice.
        assert_eq!(track_running(&mut running, "a", true), 1);
        assert_eq!(track_running(&mut running, "b", true), 2);
        assert_eq!(track_running(&mut running, "a", false), 1);
        // A settle for a session that was never counted changes nothing.
        assert_eq!(track_running(&mut running, "z", false), 1);
        assert_eq!(track_running(&mut running, "b", false), 0);
    }

    #[test]
    fn the_tooltip_names_the_waiting_gates() {
        let zh = labels_for(Some("zh-CN"));
        let en = labels_for(Some("en"));
        assert_eq!(tooltip_text(&en, 0), "Rabbit Chat Studio");
        assert_eq!(tooltip_text(&en, 2), "Rabbit Chat Studio — 2 waiting for you");
        assert_eq!(tooltip_text(&zh, 1), "Rabbit Chat Studio — 1 待你应答");
    }

    #[test]
    fn the_menu_labels_follow_the_app_language() {
        assert_eq!(labels_for(Some("zh-CN")).new_chat, "新建对话");
        assert_eq!(labels_for(Some("zh-TW")).new_chat, "新建对话");
        assert_eq!(labels_for(Some("en")).new_chat, "New Chat");
        // Unset / unknown reads English, the UI's fallback locale.
        assert_eq!(labels_for(None).new_chat, "New Chat");
        assert_eq!(labels_for(Some("de-DE")).new_chat, "New Chat");
    }
}
