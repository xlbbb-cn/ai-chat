//! The macOS menu bar status item: the homepage rabbit, blinking, with the
//! running-session count as its badge.
//!
//! - **Icon**: the homepage empty-state face (`DREAM_FACE` in `src/App.tsx` —
//!   a round head and two tall eyes, bent into arcs while the face smiles),
//!   rendered here as a template bitmap (black, shape in the alpha channel) so
//!   macOS tints it for the light/dark menu bar. The head fills the 18pt the
//!   menu bar reserves, so it sits at the same weight as the system's own
//!   glyphs. The eyes are transparent holes, the counterpart of the homepage's
//!   `--c-bg` fill. Its motions mirror the homepage's: the blink swaps in a
//!   squashed-eye frame on the same 4.6s cycle as the CSS animation, every one
//!   or two cycles the eye pair looks left / right / up / down from the
//!   homepage's own table (`TrayAction` ↔ `RABBIT_IDLE_ACTIONS` in
//!   `src/utils/rabbitIdle.ts`), and the face **smiles** — the eyes bent into
//!   two arcs, no mouth — on the moments the homepage smiles on (a conversation
//!   starting or settling, a gate or a notification card needing the user, the
//!   window regaining focus) and, its own one, the pointer arriving on the
//!   icon (a `tray_smile()` trigger, never the clock).
//! - **Left click**: show the main window and focus it — the status item is
//!   the app's persistent entry point, so it has to bring the window back from
//!   minimized or hidden.
//! - **Right click**: opens the menu. Its live sections list what only the
//!   backend knows — the gates waiting for the user, the running sessions and
//!   the pending timers — and its fixed rows are *New Chat* (bring the window
//!   forward, then `tray-new-chat`, on which the frontend runs the New chat
//!   path: hand a running foreground turn off to its driver, then reset the
//!   view), *Open Workspace Folder*, *Settings…* (`tray-open-panel`) and
//!   *Quit*. Every label follows the app's UI language (`config.language`).
//!   The sections are rebuilt by [`refresh_status_menu`] after every change
//!   they read — a tray menu cannot be rebuilt at open time, because
//!   `tray-icon` opens it on the same mouse-down it reports.
//!
//!   Under the pending timers the menu also keeps the *recent* submenu: the
//!   last notification cards the app showed (`crate::notify::recent_cards`),
//!   so a user who comes back to the machine can see what was announced while
//!   they were away — the cards themselves are transient and the in-app
//!   surfaces took over the moment the window gained focus.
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
use std::sync::{Mutex, OnceLock};
use tauri::image::Image;
use tauri::menu::{IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

/// The tray icon's id, so the blink task and the badge can find it again.
const TRAY_ID: &str = "rabbit-status";

/// The right-click menu's New Chat item. The webview event it triggers is
/// `crate::events::TRAY_NEW_CHAT`.
const NEW_CHAT_MENU_ID: &str = "tray-new-chat";
/// Fixed rows: open the workspace folder in the OS file manager, and the
/// settings panel in the window (`crate::events::TRAY_OPEN_PANEL`).
const OPEN_WORKSPACE_MENU_ID: &str = "tray-open-workspace";
const SETTINGS_MENU_ID: &str = "tray-settings";
/// A live row carries its target in the menu id, so a click needs nothing but
/// the id: `tray-open:<session id>` brings the window back on that
/// conversation (a waiting gate's or a running turn's), and
/// `tray-timer:<timer id>` cancels that pending timer.
const OPEN_SESSION_PREFIX: &str = "tray-open:";
const CANCEL_TIMER_PREFIX: &str = "tray-timer:";
/// A recent-alert row carries the card's id; the session it opens is looked up
/// at click time from `crate::notify::recent_cards`, so the row cannot go
/// stale when the list shifts.
const RECENT_MENU_PREFIX: &str = "tray-recent:";
/// Longest text one live row prints, in characters. A native menu item has no
/// clamp of its own, so a pasted 100 KB first message would widen the menu past
/// the screen; past this the row ellipsises.
const MAX_ROW_CHARS: usize = 28;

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

/// The smile has no mouth: it bends each eye into an upward arc (`^`), the
/// homepage's `.rabbit-hop-eye-smile` — a quadratic curve from `(cx - 2.9,
/// cy + 1.6)` over `(cx, cy - 6.8)` to `(cx + 2.9, cy + 1.6)`, where `cx, cy`
/// is the eye centre in viewBox units, stroked 2.2 wide with round caps. Wider
/// than the ellipse (4.8) and shallower, so the bend reads at 18pt.
const SMILE_EYE_HALF_W: f32 = 2.9;
const SMILE_EYE_BASE_DY: f32 = 1.6;
const SMILE_EYE_CTRL_DY: f32 = -6.8;
const SMILE_EYE_STROKE: f32 = 2.2;
/// Polyline pieces a quadratic arc is sampled into for the distance test.
const ARC_SEGMENTS: u32 = 10;

/// Hard clamp of an eye-pair translation, in viewBox units — the homepage's
/// `RABBIT_LOOK_MAX_X` / `_Y` (about 4×2px on its 48px face).
const LOOK_MAX_X: f32 = 5.2;
const LOOK_MAX_Y: f32 = 2.8;
/// A look travels this share of the clamp, so the eyes stay inside the head.
const LOOK_REACH: f32 = 0.9;
/// How long an idle action holds its pose — the homepage's
/// `RABBIT_LOOK_HOLD_MS` / `RABBIT_SMILE_HOLD_MS`.
const LOOK_HOLD_MS: u64 = 800;
const SMILE_HOLD_MS: u64 = 1200;

/// One pose of the face: where the eye pair is looking (viewBox units, the
/// same clamp the pointer glance uses), whether the eyes are shut and whether
/// the face is smiling. `Pose::default()` is the resting frame.
#[derive(Clone, Copy, Default, PartialEq)]
struct Pose {
    look_x: f32,
    look_y: f32,
    eyes_closed: bool,
    smile: bool,
}

/// The looks the icon plays between blinks — the same table as the homepage's
/// `RABBIT_IDLE_ACTIONS` in `src/utils/rabbitIdle.ts`, so the two faces move in
/// one vocabulary. Equal weights: a roll is an index. The smile is not in the
/// table: it answers a moment ([`tray_smile`]), never the clock.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum TrayAction {
    LookLeft,
    LookRight,
    LookUp,
    LookDown,
    Smile,
}

const TRAY_ACTIONS: [TrayAction; 4] = [
    TrayAction::LookLeft,
    TrayAction::LookRight,
    TrayAction::LookUp,
    TrayAction::LookDown,
];
const TRAY_ACTION_COUNT: usize = TRAY_ACTIONS.len();

/// A roll in `[0, 1)` → the look to play (`pickRabbitIdleAction`); the smile
/// is never rolled.
fn pick_action(roll: f32) -> TrayAction {
    let roll = if roll.is_finite() { roll.clamp(0.0, 1.0) } else { 0.0 };
    let index = ((roll * TRAY_ACTIONS.len() as f32) as usize).min(TRAY_ACTIONS.len() - 1);
    TRAY_ACTIONS[index]
}

/// A roll in `[0, 1)` → how many blink cadences until the next action, so the
/// gap between actions is 4.6s or 9.2s (`rabbitIdleCycles`).
fn action_gap_cycles(roll: f32) -> u64 {
    if roll.is_finite() && roll >= 0.5 {
        2
    } else {
        1
    }
}

/// How long an action holds its pose (`rabbitIdleHoldMs`). The homepage tweens
/// into and out of a pose; the tray swaps whole frames, so the hold is all
/// there is.
fn action_hold_ms(action: TrayAction) -> u64 {
    match action {
        TrayAction::Smile => SMILE_HOLD_MS,
        _ => LOOK_HOLD_MS,
    }
}

/// The pose an action plays (`rabbitIdleLook`): one axis at a time, at
/// `LOOK_REACH` of the clamp; the smile does not move the eye pair.
fn pose_for(action: TrayAction) -> Pose {
    let (look_x, look_y) = match action {
        TrayAction::LookLeft => (-LOOK_MAX_X * LOOK_REACH, 0.0),
        TrayAction::LookRight => (LOOK_MAX_X * LOOK_REACH, 0.0),
        TrayAction::LookUp => (0.0, -LOOK_MAX_Y * LOOK_REACH),
        TrayAction::LookDown => (0.0, LOOK_MAX_Y * LOOK_REACH),
        TrayAction::Smile => (0.0, 0.0),
    };
    Pose {
        look_x,
        look_y,
        eyes_closed: false,
        smile: action == TrayAction::Smile,
    }
}

/// Sessions with a running turn, as announced on `turn-state` — the count the
/// badge shows.
static RUNNING_SESSIONS: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Conversations blocked on the user right now (an approval or a `todos ask`
/// form). Fed by [`note_gates`], which `crate::note_gates` calls after every
/// gate slot change — the backend's slots are the truth, not a frontend count.
static WAITING_GATES: AtomicUsize = AtomicUsize::new(0);
/// The wake-up channel between a smile moment ([`tray_smile`]) and the icon
/// task [`setup_status_bar`] spawns. Installed once; a trigger with nothing
/// listening yet (no status item, tests) is dropped.
static SMILE_TRIGGER: OnceLock<tokio::sync::mpsc::UnboundedSender<()>> = OnceLock::new();

/// Ask the menu bar rabbit to smile: a conversation started or settled, a gate
/// opened, a notification card went up, the window regained focus — the moments
/// the homepage face smiles on — and the pointer arriving on the icon itself.
/// Cheap and idempotent: a burst becomes one smile.
pub(crate) fn tray_smile() {
    if let Some(tx) = SMILE_TRIGGER.get() {
        let _ = tx.send(());
    }
}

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
    /// The live sections' disabled header rows.
    waiting_section: &'static str,
    running_section: &'static str,
    timers_section: &'static str,
    /// The prefix a waiting row carries for each kind of gate.
    approve: &'static str,
    answer: &'static str,
    /// The verb a timer row's label starts with ("cancel that timer").
    cancel_timer: &'static str,
    /// The submenu of the last notification cards.
    recent_section: &'static str,
    open_workspace: &'static str,
    settings: &'static str,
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
            waiting_section: "待你应答",
            running_section: "运行中",
            timers_section: "定时器",
            approve: "授权：",
            answer: "回答：",
            cancel_timer: "取消",
            recent_section: "最近提醒",
            open_workspace: "打开工作区文件夹",
            settings: "设置…",
        },
        _ => Labels {
            new_chat: "New Chat",
            quit: "Quit Rabbit Chat Studio",
            waiting: "waiting for you",
            waiting_section: "Waiting for you",
            running_section: "Running",
            timers_section: "Timers",
            approve: "Approve: ",
            answer: "Answer: ",
            cancel_timer: "Cancel",
            recent_section: "Recent alerts",
            open_workspace: "Open Workspace Folder",
            settings: "Settings…",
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

/// Distance from `(x, y)` to the segment `(ax, ay)`–`(bx, by)`.
fn segment_distance(x: f32, y: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((x - ax) * dx + (y - ay) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (px, py) = (ax + dx * t, ay + dy * t);
    (x - px).hypot(y - py)
}

/// A quadratic Bézier sampled into a polyline in viewBox units — the shape an
/// SVG `Q` path draws, to the pixel the bitmap can hold.
fn quadratic_polyline(
    start: (f32, f32),
    ctrl: (f32, f32),
    end: (f32, f32),
    segments: u32,
) -> Vec<(f32, f32)> {
    (0..=segments)
        .map(|i| {
            let t = i as f32 / segments as f32;
            let u = 1.0 - t;
            (
                u * u * start.0 + 2.0 * u * t * ctrl.0 + t * t * end.0,
                u * u * start.1 + 2.0 * u * t * ctrl.1 + t * t * end.1,
            )
        })
        .collect()
}

/// Whether `(x, y)` lies within `half` of the polyline — a stroke of `2 *
/// half` width along it, its round caps included by the segment distance.
fn on_polyline(x: f32, y: f32, line: &[(f32, f32)], half: f32) -> bool {
    line.windows(2).any(|step| {
        segment_distance(x, y, step[0].0, step[0].1, step[1].0, step[1].1) <= half
    })
}

/// One frame of the menu bar rabbit as a template bitmap: black with the shape
/// in the alpha channel (macOS tints a template image itself, so it follows
/// the light/dark menu bar), the eyes — and, while smiling, the mouth — cut
/// out as transparent holes: the homepage draws them in `--c-bg`, the same
/// "let the background through" on a template icon.
fn render_rabbit(width: u32, height: u32, pose: Pose) -> Vec<u8> {
    let scale = HEAD_FILL_PX / (2.0 * HEAD_RY);
    let center_x = width as f32 / 2.0;
    let center_y = height as f32 / 2.0;
    let head = Ellipse {
        cx: center_x,
        cy: center_y,
        rx: HEAD_RX * scale,
        ry: HEAD_RY * scale,
    };
    // The eye pair moves as one: a look translates both eyes by the same
    // offset, the counterpart of the homepage's group `transform`.
    let eye_cx = center_x + pose.look_x * scale;
    let eye_cy = center_y + (EYE_CY_OFFSET + pose.look_y) * scale;
    // The eye holes: the two tall ellipses — or, smiling, the two upward arcs
    // the homepage cross-fades in (`.rabbit-hop-eye-smile`), a stroke along a
    // quadratic curve each. A closed eye is always the ellipse; the two are
    // never posed together.
    let eye_ry = if pose.eyes_closed {
        (EYE_RY * scale * EYE_CLOSED_SCALE).max(EYE_CLOSED_MIN_HALF_PX)
    } else {
        EYE_RY * scale
    };
    let eyes = [
        Ellipse {
            cx: eye_cx - EYE_CX_OFFSET * scale,
            cy: eye_cy,
            rx: EYE_RX * scale,
            ry: eye_ry,
        },
        Ellipse {
            cx: eye_cx + EYE_CX_OFFSET * scale,
            cy: eye_cy,
            rx: EYE_RX * scale,
            ry: eye_ry,
        },
    ];
    // The smile's arcs are laid out in viewBox units around each eye centre and
    // converted to pixel space once, outside the sampling loop.
    let arcs: Vec<Vec<(f32, f32)>> = if pose.smile {
        [-1.0f32, 1.0]
            .iter()
            .map(|side| {
                let cx = 32.0 + side * EYE_CX_OFFSET + pose.look_x;
                let cy = 32.0 + EYE_CY_OFFSET + pose.look_y;
                quadratic_polyline(
                    (cx - SMILE_EYE_HALF_W, cy + SMILE_EYE_BASE_DY),
                    (cx, cy + SMILE_EYE_CTRL_DY),
                    (cx + SMILE_EYE_HALF_W, cy + SMILE_EYE_BASE_DY),
                    ARC_SEGMENTS,
                )
                .into_iter()
                .map(|(vx, vy)| {
                    (
                        center_x + (vx - 32.0) * scale,
                        center_y + (vy - 32.0) * scale,
                    )
                })
                .collect()
            })
            .collect()
    } else {
        Vec::new()
    };
    let arc_half = SMILE_EYE_STROKE * scale / 2.0;
    let samples = (SUPERSAMPLE * SUPERSAMPLE) as f32;
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    for py in 0..height {
        for px in 0..width {
            let mut ink = 0u32;
            for sy in 0..SUPERSAMPLE {
                for sx in 0..SUPERSAMPLE {
                    let x = px as f32 + (sx as f32 + 0.5) / SUPERSAMPLE as f32;
                    let y = py as f32 + (sy as f32 + 0.5) / SUPERSAMPLE as f32;
                    let in_eye = if arcs.is_empty() {
                        eyes.iter().any(|eye| eye.contains(x, y))
                    } else {
                        arcs.iter().any(|arc| on_polyline(x, y, arc, arc_half))
                    };
                    if head.contains(x, y) && !in_eye {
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

fn rabbit_icon(pose: Pose) -> Image<'static> {
    Image::new_owned(
        render_rabbit(ICON_W_PX, ICON_H_PX, pose),
        ICON_W_PX,
        ICON_H_PX,
    )
}

/// The frames the idle task swaps between, rendered once at setup: the resting
/// face, the blink frame, one frame per rolled look and the smile — not one of
/// `actions`, because it is never rolled. Rendering is the expensive half
/// (analytic ellipses, 4×4 supersampled), so the task only moves `Image`
/// handles — and an `Image` clone is cheap.
struct TrayFrames {
    open: Image<'static>,
    closed: Image<'static>,
    smile: Image<'static>,
    actions: [Image<'static>; TRAY_ACTION_COUNT],
}

impl TrayFrames {
    fn render() -> Self {
        Self {
            open: rabbit_icon(Pose::default()),
            closed: rabbit_icon(Pose {
                eyes_closed: true,
                ..Pose::default()
            }),
            smile: rabbit_icon(pose_for(TrayAction::Smile)),
            actions: TRAY_ACTIONS.map(|action| rabbit_icon(pose_for(action))),
        }
    }

    fn action(&self, action: TrayAction) -> &Image<'static> {
        let index = TRAY_ACTIONS
            .iter()
            .position(|candidate| *candidate == action)
            .unwrap_or(0);
        &self.actions[index]
    }
}

/// A xorshift64 for the schedule's rolls — the tray needs a handful of
/// unpredictable numbers a minute, not a statistics library, and this keeps
/// the dependency list as it is (no RNG crate).
struct XorShift(u64);

impl XorShift {
    fn seeded() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        // Zero is xorshift's fixed point; any other seed diverges.
        Self(nanos | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// A roll in `[0, 1)` — the top 24 bits, so the float conversion is exact.
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u32 << 24) as f32
    }
}

/// One clickable row of the menu's live sections.
#[derive(Debug, Clone, PartialEq)]
struct MenuRow {
    id: String,
    label: String,
}

/// Collapse `text` to one line and clamp it to `MAX_ROW_CHARS`, ellipsised.
fn clamp_row(text: &str) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = flat.chars().take(MAX_ROW_CHARS).collect();
    if flat.chars().count() > MAX_ROW_CHARS {
        out.push('…');
    }
    out
}

/// The first non-blank line of `text`, trimmed.
fn first_line(text: &str) -> Option<&str> {
    text.lines().map(str::trim).find(|line| !line.is_empty())
}

/// Remaining time in a timer row: `12m`, `1h 5m`, `30s`.
fn remaining_text(seconds: u64) -> String {
    if seconds >= 3600 {
        format!("{}h {}m", seconds / 3600, (seconds % 3600) / 60)
    } else if seconds >= 60 {
        format!("{}m", seconds / 60)
    } else {
        format!("{seconds}s")
    }
}

/// A timer row's label: the verb says what the click does, then the timer's
/// own label and how long it has left — `Cancel: daily · 12m`.
fn timer_row_label(labels: &Labels, label: &str, remaining_secs: u64) -> String {
    format!(
        "{}: {} · {}",
        labels.cancel_timer,
        clamp_row(label),
        remaining_text(remaining_secs)
    )
}

/// A section header: the name and how many rows it has, e.g. `Running (2)`.
fn section_title(name: &str, count: usize) -> String {
    format!("{name} ({count})")
}

/// The gates blocked on the user, one row each: an approval shows the command
/// it wants to run (its first line), a question its first question's title.
/// Clicking the row opens the conversation the gate belongs to.
fn waiting_rows(app: &AppHandle, labels: &Labels) -> Vec<MenuRow> {
    let Some(state) = app.try_state::<crate::AppState>() else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    if let Ok(slots) = state.confirm.sender.lock() {
        for pending in slots.values() {
            let code = pending
                .payload
                .get("code")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let reason = pending
                .payload
                .get("reason")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let text = first_line(code).or_else(|| first_line(reason)).unwrap_or("");
            rows.push(MenuRow {
                id: format!("{OPEN_SESSION_PREFIX}{}", pending.session_id),
                label: format!("{}{}", labels.approve, clamp_row(text)),
            });
        }
    }
    if let Ok(slots) = state.confirm.todo_ask.lock() {
        for pending in slots.values() {
            let question = pending
                .payload
                .pointer("/questions/0/title")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let topic = pending
                .payload
                .get("topic")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let session_id = pending
                .payload
                .get("session_id")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let text = first_line(question)
                .or_else(|| first_line(topic))
                .unwrap_or("");
            rows.push(MenuRow {
                id: format!("{OPEN_SESSION_PREFIX}{session_id}"),
                label: format!("{}{}", labels.answer, clamp_row(text)),
            });
        }
    }
    rows
}

/// One running session's label: its custom title, else its first user
/// message (`crate::db::session_label`), else the short session id. The
/// database lock is only *tried*: a tray menu must never wait on a query that
/// is running elsewhere.
fn session_label(app: &AppHandle, session_id: &str) -> String {
    let short_id: String = session_id.chars().take(8).collect();
    let Some(state) = app.try_state::<crate::AppState>() else {
        return short_id;
    };
    let label = match state.db.try_lock() {
        Ok(conn) => crate::db::session_label(&conn, session_id),
        Err(_) => None,
    };
    label
        .map(|text| clamp_row(&text))
        .filter(|text| !text.is_empty())
        .unwrap_or(short_id)
}

/// The running turns, one row each, named by their conversation.
fn running_rows(app: &AppHandle) -> Vec<MenuRow> {
    let sessions: Vec<String> = crate::util::lock_recover(&RUNNING_SESSIONS).clone();
    sessions
        .into_iter()
        .map(|session_id| MenuRow {
            label: session_label(app, &session_id),
            id: format!("{OPEN_SESSION_PREFIX}{session_id}"),
        })
        .collect()
}

/// The pending timers, one row each; clicking the row cancels it.
fn timer_rows(app: &AppHandle, labels: &Labels) -> Vec<MenuRow> {
    let Some(registry) = app.try_state::<crate::tools::timer::TimerRegistry>() else {
        return Vec::new();
    };
    registry
        .list()
        .into_iter()
        .map(|timer| MenuRow {
            id: format!("{CANCEL_TIMER_PREFIX}{}", timer.id),
            label: timer_row_label(
                labels,
                &timer.label,
                (timer.remaining_ms() / 1000).max(0) as u64,
            ),
        })
        .collect()
}

/// One recent-alert row: the card's title and body in a single clamped line —
/// the body is what tells two "completed" cards apart.
fn recent_row_label(title: &str, body: &str) -> String {
    let title = title.trim();
    let body = body.trim();
    if title.is_empty() {
        clamp_row(body)
    } else if body.is_empty() {
        clamp_row(title)
    } else {
        clamp_row(&format!("{title} · {body}"))
    }
}

/// The last notification cards the app showed, newest first — the cards
/// themselves are gone by the time the user comes back, their announcement is
/// not.
fn recent_rows() -> Vec<MenuRow> {
    crate::notify::recent_cards()
        .into_iter()
        .map(|card| MenuRow {
            id: format!("{RECENT_MENU_PREFIX}{}", card.card_id),
            label: recent_row_label(&card.title, &card.body),
        })
        .collect()
}

/// Right-click menu: the live sections (waiting gates, running sessions,
/// pending timers) over the fixed rows. Rebuilt by [`refresh_status_menu`]
/// after every change the sections read, so the menu never offers a row for
/// something that already ended — and never misses something that just began.
fn build_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let labels = labels(app);
    let mut items: Vec<Box<dyn IsMenuItem<tauri::Wry>>> = Vec::new();

    let waiting = waiting_rows(app, &labels);
    let running = running_rows(app);
    for (rows, title) in [
        (&waiting, section_title(labels.waiting_section, waiting.len())),
        (&running, section_title(labels.running_section, running.len())),
    ] {
        if rows.is_empty() {
            continue;
        }
        // A disabled row is the section header: native menus have no other
        // way to say what a group of rows is.
        items.push(Box::new(MenuItem::new(app, title, false, None::<&str>)?));
        for row in rows {
            items.push(Box::new(MenuItem::with_id(
                app,
                row.id.as_str(),
                row.label.as_str(),
                true,
                None::<&str>,
            )?));
        }
    }
    if !waiting.is_empty() || !running.is_empty() {
        items.push(Box::new(PredefinedMenuItem::separator(app)?));
    }

    items.push(Box::new(MenuItem::with_id(
        app,
        NEW_CHAT_MENU_ID,
        labels.new_chat,
        true,
        None::<&str>,
    )?));

    let timers = timer_rows(app, &labels);
    if !timers.is_empty() {
        items.push(Box::new(PredefinedMenuItem::separator(app)?));
        let mut timer_items: Vec<MenuItem<tauri::Wry>> = Vec::new();
        for row in &timers {
            timer_items.push(MenuItem::with_id(
                app,
                row.id.as_str(),
                row.label.as_str(),
                true,
                None::<&str>,
            )?);
        }
        let refs: Vec<&dyn IsMenuItem<tauri::Wry>> = timer_items
            .iter()
            .map(|item| item as &dyn IsMenuItem<tauri::Wry>)
            .collect();
        items.push(Box::new(Submenu::with_items(
            app,
            labels.timers_section,
            true,
            &refs,
        )?));
    }

    // The cards that were shown while the window was in the background: the
    // announcement outlives the card, so a user coming back can see what
    // happened without walking every conversation.
    let recent = recent_rows();
    if !recent.is_empty() {
        let mut recent_items: Vec<MenuItem<tauri::Wry>> = Vec::new();
        for row in &recent {
            recent_items.push(MenuItem::with_id(
                app,
                row.id.as_str(),
                row.label.as_str(),
                true,
                None::<&str>,
            )?);
        }
        let refs: Vec<&dyn IsMenuItem<tauri::Wry>> = recent_items
            .iter()
            .map(|item| item as &dyn IsMenuItem<tauri::Wry>)
            .collect();
        items.push(Box::new(Submenu::with_items(
            app,
            labels.recent_section,
            true,
            &refs,
        )?));
    }

    items.push(Box::new(PredefinedMenuItem::separator(app)?));
    items.push(Box::new(MenuItem::with_id(
        app,
        OPEN_WORKSPACE_MENU_ID,
        labels.open_workspace,
        true,
        None::<&str>,
    )?));
    items.push(Box::new(MenuItem::with_id(
        app,
        SETTINGS_MENU_ID,
        labels.settings,
        true,
        None::<&str>,
    )?));
    items.push(Box::new(PredefinedMenuItem::separator(app)?));
    items.push(Box::new(PredefinedMenuItem::quit(app, Some(labels.quit))?));

    let refs: Vec<&dyn IsMenuItem<tauri::Wry>> = items
        .iter()
        .map(|item| item.as_ref())
        .collect();
    Menu::with_items(app, &refs)
}

/// What one click on the menu means, decoded from the item's id alone.
#[derive(Debug, PartialEq)]
enum MenuAction<'a> {
    NewChat,
    OpenWorkspace,
    Settings,
    /// Bring the window back on this conversation.
    OpenSession(&'a str),
    /// Cancel this pending timer.
    CancelTimer(&'a str),
    /// Open the conversation a recent alert was about (the card's id).
    OpenRecent(&'a str),
    /// Some other menu's row (the app menu, a window menu): not ours.
    Other,
}

fn menu_action(id: &str) -> MenuAction<'_> {
    if id == NEW_CHAT_MENU_ID {
        MenuAction::NewChat
    } else if id == OPEN_WORKSPACE_MENU_ID {
        MenuAction::OpenWorkspace
    } else if id == SETTINGS_MENU_ID {
        MenuAction::Settings
    } else if let Some(session_id) = id.strip_prefix(OPEN_SESSION_PREFIX) {
        MenuAction::OpenSession(session_id)
    } else if let Some(timer_id) = id.strip_prefix(CANCEL_TIMER_PREFIX) {
        MenuAction::CancelTimer(timer_id)
    } else if let Some(card_id) = id.strip_prefix(RECENT_MENU_PREFIX) {
        MenuAction::OpenRecent(card_id)
    } else {
        MenuAction::Other
    }
}

/// Bring the window back, landing on `session_id` when there is one — the same
/// two steps a click on a notification card takes.
fn open_session(app: &AppHandle, session_id: Option<&str>) {
    crate::focus_main_window(app);
    if let Some(session_id) = session_id.filter(|id| !id.is_empty()) {
        // The window opens it by id from the stored rows or a running driver.
        crate::events::emit_to(
            app,
            "main",
            crate::events::NOTIFY_OPEN_SESSION,
            crate::events::NotifyOpen {
                session_id: session_id.to_string(),
            },
        );
    }
}

/// One click on a tray menu row. The tray's `on_menu_event` is a global menu
/// listener, so ids that are not ours fall through to nothing.
fn handle_menu_event(app: &AppHandle, id: &str) {
    match menu_action(id) {
        MenuAction::NewChat => new_conversation(app),
        MenuAction::OpenWorkspace => {
            let _ = crate::app_open_workspace_dir(app.clone());
        }
        MenuAction::Settings => {
            crate::focus_main_window(app);
            crate::events::emit(
                app,
                crate::events::TRAY_OPEN_PANEL,
                crate::events::TrayOpenPanel {
                    panel: "settings".to_string(),
                },
            );
        }
        MenuAction::OpenSession(session_id) => {
            open_session(app, Some(session_id));
        }
        MenuAction::OpenRecent(card_id) => {
            // The card may have aged out of the recent list between the menu
            // being built and the click: then only the window comes back.
            let session_id = card_id
                .parse::<u64>()
                .ok()
                .and_then(|card_id| {
                    crate::notify::recent_cards()
                        .into_iter()
                        .find(|card| card.card_id == card_id)
                })
                .and_then(|card| card.session_id);
            open_session(app, session_id.as_deref());
        }
        MenuAction::CancelTimer(timer_id) => {
            // A timer that already fired is no longer in the registry: the
            // cancel answers "no pending timer" and nothing else happens.
            let _ = crate::tools::timer::cancel(app, timer_id);
        }
        MenuAction::Other => {}
    }
}

/// Rebuild the right-click menu from the live state.
///
/// The menu cannot be rebuilt *at* open time: `tray-icon` opens it on the
/// same mouse-down that reports the click, so the menu that opens is the one
/// set before it. Instead every funnel the sections read calls this —
/// `note_turn_state` (running turns), `note_gates` (waiting gates) and the
/// timer registry's `emit_state` (pending timers).
pub(crate) fn refresh_status_menu(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    match build_menu(app) {
        Ok(menu) => {
            if let Err(err) = tray.set_menu(Some(menu)) {
                eprintln!("status bar menu: {err}");
            }
        }
        Err(err) => eprintln!("status bar menu: {err}"),
    }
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
            .icon(rabbit_icon(Pose::default()))
            .icon_as_template(true)
            .tooltip("Rabbit Chat Studio")
            .menu(&menu)
            // Only the right click opens the menu; the left click stays a
            // plain event (focus the window).
            .show_menu_on_left_click(false)
            .on_tray_icon_event(|tray, event| match event {
                TrayIconEvent::Click {
                    button,
                    button_state: MouseButtonState::Up,
                    ..
                } => handle_click(tray.app_handle(), button),
                // The pointer arrived on the icon: the rabbit says hello.
                TrayIconEvent::Enter { .. } => tray_smile(),
                _ => {}
            })
            .on_menu_event(|app, event| {
                handle_menu_event(app, event.id().as_ref());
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
    // Same for the live sections: timers restored from disk and a gate that
    // was already open belong in the first menu the user can open.
    refresh_status_menu(app);

    // Blink: the same 4.6s cycle as the homepage face. Every frame is rendered
    // once; the task swaps them with the atomic template setter so a swap never
    // drops the template flag (which would flicker and lose the light/dark
    // tint).
    //
    // On every one or two blink cadences a look is inserted after the blink —
    // left / right / up / down from the homepage's table (4.6–9.2s between
    // looks there as well) — and the pose holds for its time before the
    // resting frame comes back: the tray swaps whole frames, it does not tween.
    //
    // The smile is not on that clock. A `tray_smile()` trigger interrupts the
    // resting phase before the blink (or a queued look) is due, holds the
    // smile frame, and the cadence starts over from there.
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let frames = TrayFrames::render();
        let (smile_tx, mut smile_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
        let _ = SMILE_TRIGGER.set(smile_tx);
        let mut rng = XorShift::seeded();
        let mut cycles_left = action_gap_cycles(rng.unit());
        loop {
            // The resting phase: the blink clock, or a smile moment.
            let triggered = tokio::select! {
                _ = tokio::time::sleep(std::time::Duration::from_millis(BLINK_OPEN_MS)) => false,
                Some(_) = smile_rx.recv() => true,
            };
            if triggered {
                // One smile answers the whole burst that queued up.
                while smile_rx.try_recv().is_ok() {}
                if !smile(&handle, &frames, &mut smile_rx).await {
                    break;
                }
                continue;
            }
            let Some(tray) = handle.tray_by_id(TRAY_ID) else {
                break;
            };
            let _ = tray.set_icon_with_as_template(Some(frames.closed.clone()), true);
            tokio::time::sleep(std::time::Duration::from_millis(BLINK_CLOSED_MS)).await;
            let _ = tray.set_icon_with_as_template(Some(frames.open.clone()), true);
            cycles_left -= 1;
            if cycles_left == 0 {
                cycles_left = action_gap_cycles(rng.unit());
                let action = pick_action(rng.unit());
                let _ = tray.set_icon_with_as_template(Some(frames.action(action).clone()), true);
                tokio::time::sleep(std::time::Duration::from_millis(action_hold_ms(action))).await;
                let _ = tray.set_icon_with_as_template(Some(frames.open.clone()), true);
            }
        }
    });
}

/// Show the smile frame and hold it (`SMILE_HOLD_MS`). A trigger arriving while
/// it is up restarts the hold, so the face answers the latest moment before it
/// settles. Returns `false` when the status item is gone and the task should
/// end.
async fn smile(
    handle: &AppHandle,
    frames: &TrayFrames,
    smile_rx: &mut tokio::sync::mpsc::UnboundedReceiver<()>,
) -> bool {
    let Some(tray) = handle.tray_by_id(TRAY_ID) else {
        return false;
    };
    let _ = tray.set_icon_with_as_template(Some(frames.smile.clone()), true);
    let hold = std::time::Duration::from_millis(SMILE_HOLD_MS);
    let mut deadline = tokio::time::Instant::now() + hold;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        tokio::select! {
            _ = tokio::time::sleep(remaining) => break,
            Some(_) = smile_rx.recv() => {
                // Another moment while it was smiling: hold on, but drain the
                // burst so a repeated event cannot chain visibly.
                while smile_rx.try_recv().is_ok() {}
                deadline = tokio::time::Instant::now() + hold;
            }
        }
    }
    let Some(tray) = handle.tray_by_id(TRAY_ID) else {
        return false;
    };
    let _ = tray.set_icon_with_as_template(Some(frames.open.clone()), true);
    true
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

/// Keep the running badge in step with one `turn-state` announcement — and
/// smile on it: a conversation started or settled is one of the face's
/// moments. A repeat announcement that changes nothing (the same session
/// re-started, or settled twice) is not a moment.
pub(crate) fn note_turn_state(app: &AppHandle, state: &crate::events::TurnState) {
    let changed = {
        let mut running = crate::util::lock_recover(&RUNNING_SESSIONS);
        let before = running.len();
        let after = track_running(&mut running, &state.session_id, state.running);
        after != before
    };
    if changed {
        tray_smile();
    }
    apply_badge(app);
    refresh_status_menu(app);
}

/// How many conversations are blocked on the user — an approval or a question
/// form. Called by `crate::note_gates` whenever a gate slot changes.
pub(crate) fn note_gates(app: &AppHandle, waiting: usize) {
    let changed = WAITING_GATES.swap(waiting, Ordering::SeqCst) != waiting;
    if changed {
        tray_smile();
    }
    apply_badge(app);
    refresh_status_menu(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha_at(rgba: &[u8], width: u32, x: u32, y: u32) -> u8 {
        rgba[((y * width + x) * 4 + 3) as usize]
    }

    #[test]
    fn the_icon_is_a_template_bitmap_with_transparent_corners() {
        let rgba = render_rabbit(ICON_W_PX, ICON_H_PX, Pose::default());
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
        let open = render_rabbit(ICON_W_PX, ICON_H_PX, Pose::default());
        let closed = render_rabbit(
            ICON_W_PX,
            ICON_H_PX,
            Pose {
                eyes_closed: true,
                ..Pose::default()
            },
        );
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

    /// The pixel the left eye sits at for a pose — the resting pair shifted by
    /// the pose's look offset.
    fn eye_pixel(pose: Pose) -> (u32, u32) {
        let scale = HEAD_FILL_PX / (2.0 * HEAD_RY);
        let x = ICON_W_PX as f32 / 2.0 + (pose.look_x - EYE_CX_OFFSET) * scale;
        let y = ICON_H_PX as f32 / 2.0 + (EYE_CY_OFFSET + pose.look_y) * scale;
        (x.round() as u32, y.round() as u32)
    }

    #[test]
    fn the_action_table_matches_the_homepage() {
        // Equal weights over the four looks, in `RABBIT_IDLE_ACTIONS` order:
        // a roll in each quarter picks that look.
        assert_eq!(pick_action(0.0), TrayAction::LookLeft);
        assert_eq!(pick_action(0.25), TrayAction::LookRight);
        assert_eq!(pick_action(0.5), TrayAction::LookUp);
        assert_eq!(pick_action(0.75), TrayAction::LookDown);
        assert_eq!(pick_action(0.999), TrayAction::LookDown);
        assert_eq!(pick_action(1.0), TrayAction::LookDown);
        assert_eq!(pick_action(-1.0), TrayAction::LookLeft);
        assert_eq!(pick_action(f32::NAN), TrayAction::LookLeft);
        // The smile is never rolled: it answers a moment, not the clock.
        assert!(TRAY_ACTIONS.iter().all(|action| *action != TrayAction::Smile));
        // Gaps: one or two 4.6s cadences, as on the homepage (4.6s / 9.2s).
        assert_eq!(action_gap_cycles(0.0), 1);
        assert_eq!(action_gap_cycles(0.49), 1);
        assert_eq!(action_gap_cycles(0.5), 2);
        assert_eq!(action_gap_cycles(0.99), 2);
        assert_eq!(action_gap_cycles(f32::NAN), 1);
        // Holds: a look briefly, a smile longer.
        assert_eq!(action_hold_ms(TrayAction::LookUp), LOOK_HOLD_MS);
        assert_eq!(action_hold_ms(TrayAction::Smile), SMILE_HOLD_MS);
        assert!(SMILE_HOLD_MS > LOOK_HOLD_MS);
        // A look points one way at a time, inside the clamp, and never
        // smiles; the smile only smiles.
        for action in TRAY_ACTIONS {
            let pose = pose_for(action);
            assert!(pose.look_x.abs() <= LOOK_MAX_X && pose.look_y.abs() <= LOOK_MAX_Y);
            assert!(pose.look_x == 0.0 || pose.look_y == 0.0, "{action:?} is diagonal");
            assert!(!pose.eyes_closed);
            assert!(!pose.smile, "{action:?} smiled on the clock");
        }
        let smile = pose_for(TrayAction::Smile);
        assert_eq!((smile.look_x, smile.look_y), (0.0, 0.0));
        assert!(smile.smile && !smile.eyes_closed);
        assert!(pose_for(TrayAction::LookLeft).look_x < 0.0);
        assert!(pose_for(TrayAction::LookRight).look_x > 0.0);
        assert!(pose_for(TrayAction::LookUp).look_y < 0.0);
        assert!(pose_for(TrayAction::LookDown).look_y > 0.0);
    }

    #[test]
    fn a_smile_trigger_without_a_status_item_is_harmless() {
        // No task is listening in tests: the trigger is dropped, and a burst
        // of them is no worse than one.
        tray_smile();
        tray_smile();
        tray_smile();
    }

    #[test]
    fn the_look_frames_move_the_eye_pair_inside_the_head() {
        let rest = Pose::default();
        let (rest_x, rest_y) = eye_pixel(rest);
        for action in [
            TrayAction::LookLeft,
            TrayAction::LookRight,
            TrayAction::LookUp,
            TrayAction::LookDown,
        ] {
            let pose = pose_for(action);
            // The eye pair's worst corner stays inside the head ellipse (the
            // head is convex, so a box of inside corners cannot poke out).
            let max_x = pose.look_x.abs() + EYE_CX_OFFSET + EYE_RX;
            let max_y = pose.look_y.abs() + EYE_CY_OFFSET.abs() + EYE_RY;
            let (nx, ny) = (max_x / HEAD_RX, max_y / HEAD_RY);
            assert!(nx * nx + ny * ny < 1.0, "{action:?} pokes out of the head");
            let frame = render_rabbit(ICON_W_PX, ICON_H_PX, pose);
            let (x, y) = eye_pixel(pose);
            assert_ne!((x, y), (rest_x, rest_y), "{action:?} did not move the eyes");
            // The eye hole is where the pose puts it; the silhouette is the
            // resting head.
            assert_eq!(alpha_at(&frame, ICON_W_PX, x, y), 0, "{action:?} lost its eye");
            assert_eq!(alpha_at(&frame, ICON_W_PX, 0, 0), 0);
            // Below the eyes the head stays solid ink whatever the look (the
            // centre itself is under a shifted eye once the pair looks sideways).
            assert_eq!(
                alpha_at(&frame, ICON_W_PX, ICON_W_PX / 2, ICON_H_PX / 2 + 8),
                255
            );
        }
        // A sideways look is the mirror image of the other side, and hands the
        // resting eye spot back to solid head.
        let left = render_rabbit(ICON_W_PX, ICON_H_PX, pose_for(TrayAction::LookLeft));
        let right = render_rabbit(ICON_W_PX, ICON_H_PX, pose_for(TrayAction::LookRight));
        for y in 0..ICON_H_PX {
            for x in 0..ICON_W_PX {
                assert_eq!(
                    alpha_at(&left, ICON_W_PX, x, y),
                    alpha_at(&right, ICON_W_PX, ICON_W_PX - 1 - x, y),
                    "look-left is not look-right mirrored at ({x}, {y})"
                );
            }
        }
        assert_eq!(alpha_at(&left, ICON_W_PX, rest_x, rest_y), 255);
        assert_eq!(alpha_at(&right, ICON_W_PX, rest_x, rest_y), 255);
    }

    #[test]
    fn the_smile_bends_the_eyes_into_arcs() {
        let open = render_rabbit(ICON_W_PX, ICON_H_PX, Pose::default());
        let smile = render_rabbit(ICON_W_PX, ICON_H_PX, pose_for(TrayAction::Smile));
        let scale = HEAD_FILL_PX / (2.0 * HEAD_RY);
        let ink = |rgba: &[u8]| rgba.chunks(4).map(|px| px[3] as u32).sum::<u32>();
        let (eye_x, eye_y) = eye_pixel(Pose::default());
        // The smile has no mouth: the tall eye hole is solid head in the smile
        // frame (the arc's lower lip clips the top edge of that pixel) ...
        assert_eq!(alpha_at(&open, ICON_W_PX, eye_x, eye_y), 0);
        assert!(alpha_at(&smile, ICON_W_PX, eye_x, eye_y) > 200);
        // ... and its hole sits just above, where the arc's apex is: the apex
        // of a quadratic is half way from the base to the control point.
        let apex = EYE_CY_OFFSET + (SMILE_EYE_BASE_DY + SMILE_EYE_CTRL_DY) / 2.0;
        let apex_y = (ICON_H_PX as f32 / 2.0 + apex * scale) as u32;
        assert_eq!(alpha_at(&smile, ICON_W_PX, eye_x, apex_y), 0);
        // Arcs are smaller than the ellipses they replace, so the frame
        // carries more ink (measured ~3 000 of the ~153 000); the head itself
        // is untouched.
        assert!(
            ink(&smile) > ink(&open) + 1500,
            "the smile did not shrink the eye holes into arcs"
        );
        assert_eq!(alpha_at(&smile, ICON_W_PX, 0, 0), 0);
        assert_eq!(
            alpha_at(&smile, ICON_W_PX, ICON_W_PX / 2, ICON_H_PX / 2 + 8),
            255
        );
        // The face is symmetric, so the smile is too — neither arc leans.
        for y in 0..ICON_H_PX {
            for x in 0..ICON_W_PX / 2 {
                assert_eq!(
                    alpha_at(&smile, ICON_W_PX, x, y),
                    alpha_at(&smile, ICON_W_PX, ICON_W_PX - 1 - x, y)
                );
            }
        }
    }

    #[test]
    fn the_xorshift_stays_in_range_and_reaches_every_action() {
        let mut rng = XorShift::seeded();
        let mut seen = std::collections::HashSet::new();
        for _ in 0..200 {
            let roll = rng.unit();
            assert!((0.0..1.0).contains(&roll), "roll {roll} out of range");
            seen.insert(pick_action(roll));
        }
        assert_eq!(seen.len(), TRAY_ACTION_COUNT);
        // Zero is xorshift's fixed point; `seeded` never makes one.
        assert_ne!(XorShift::seeded().0, 0);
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
    fn the_menu_decodes_each_row_id() {
        assert_eq!(menu_action(NEW_CHAT_MENU_ID), MenuAction::NewChat);
        assert_eq!(menu_action(OPEN_WORKSPACE_MENU_ID), MenuAction::OpenWorkspace);
        assert_eq!(menu_action(SETTINGS_MENU_ID), MenuAction::Settings);
        assert_eq!(
            menu_action("tray-open:session-42"),
            MenuAction::OpenSession("session-42")
        );
        assert_eq!(
            menu_action("tray-timer:timer-7"),
            MenuAction::CancelTimer("timer-7")
        );
        assert_eq!(
            menu_action("tray-recent:42"),
            MenuAction::OpenRecent("42")
        );
        // The app menu's ids and anything unknown are not the tray's rows.
        assert_eq!(menu_action("open-app-data-dir"), MenuAction::Other);
        assert_eq!(menu_action(""), MenuAction::Other);
    }

    #[test]
    fn the_live_rows_clamp_and_format() {
        // A waiting row shows the command's first line, not the risk report.
        assert_eq!(first_line("\n  rm -rf build\nsecond line"), Some("rm -rf build"));
        assert_eq!(first_line("  \n\t"), None);
        // Long text is clamped and ellipsised; whitespace collapses.
        assert_eq!(clamp_row("  rm -rf\n  build  "), "rm -rf build");
        let long = "x".repeat(MAX_ROW_CHARS + 4);
        assert_eq!(clamp_row(&long), format!("{}…", "x".repeat(MAX_ROW_CHARS)));
        // A timer row says what the click does and how long is left.
        let zh = labels_for(Some("zh-CN"));
        let en = labels_for(Some("en"));
        assert_eq!(timer_row_label(&en, "daily", 720), "Cancel: daily · 12m");
        assert_eq!(timer_row_label(&zh, "日报", 30), "取消: 日报 · 30s");
        assert_eq!(remaining_text(3600 + 300), "1h 5m");
        assert_eq!(section_title(&en.running_section, 2), "Running (2)");
        // A recent-alert row reads title · body, clamped as one line; a card
        // with no body is its title alone.
        assert_eq!(recent_row_label("⏰ daily", "collect the log"), "⏰ daily · collect the log");
        assert_eq!(recent_row_label("Task failed", "  "), "Task failed");
        assert_eq!(recent_row_label("", "only the body"), "only the body");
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
