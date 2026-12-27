//! Main-window geometry and state for the titlebar voice input capsule.
//!
//! The capsule drives whichever dictation engine `voice_input.engine` picks
//! (`crate::config::VoiceInputConfig`): `local` is the in-process SenseVoice
//! engine in `crate::asr` (works on every platform cpal has an input device
//! for), `system` is the OS dictation adapters under `crate::platform`
//! (`dictation.rs`) — Windows drives the OS voice-typing chord (`Win+H`),
//! macOS dispatches AppKit's `startDictation:` action, both leaving
//! recognition to the OS and typing into the capsule's focused textarea
//! (Windows and macOS only). This module owns the window geometry and the
//! engine switch; it never speaks to a model itself.

use std::sync::{Mutex, OnceLock};
use tauri::{Manager, PhysicalPosition, PhysicalSize, Position, Size, WebviewWindow};

pub(crate) const VOICE_BAR_WIDTH: f64 = 560.0;
pub(crate) const VOICE_BAR_MIN_HEIGHT: f64 = 72.0;
pub(crate) const VOICE_BAR_INITIAL_HEIGHT: f64 = 72.0;
pub(crate) const VOICE_BAR_MAX_HEIGHT: f64 = 540.0;
pub(crate) const VOICE_BAR_TOP_MARGIN: f64 = 24.0;
// Matches `create_main_window`'s `.min_inner_size(800.0, 500.0)`; Tauri has no
// min-size getter, so voice mode puts this exact pair back on exit.
pub(crate) const MAIN_MIN_WIDTH: f64 = 800.0;
pub(crate) const MAIN_MIN_HEIGHT: f64 = 500.0;

static SAVED_GEOMETRY: OnceLock<Mutex<Option<SavedGeometry>>> = OnceLock::new();

/// Which engine the open listening round is running: `stop` has to stay
/// symmetric with whichever `start` opened it, even when the setting changed
/// in between.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ActiveDictation {
    Off,
    System,
    Local,
}

static ACTIVE_DICTATION: OnceLock<Mutex<ActiveDictation>> = OnceLock::new();

fn active_slot() -> &'static Mutex<ActiveDictation> {
    ACTIVE_DICTATION.get_or_init(|| Mutex::new(ActiveDictation::Off))
}

/// The configured voice input block — already normalised by
/// `VoiceInputConfig::normalize`.
fn voice_input_config(window: &WebviewWindow) -> crate::config::VoiceInputConfig {
    window
        .app_handle()
        .try_state::<crate::state::AppState>()
        .map(|state| crate::util::lock_recover(&state.config).voice_input.clone())
        .unwrap_or_default()
}

/// The configured engine — anything that is not `system` means the local one.
fn voice_engine(window: &WebviewWindow) -> String {
    voice_input_config(window).engine
}

struct SavedGeometry {
    outer_position: PhysicalPosition<i32>,
    outer_size: PhysicalSize<u32>,
    was_maximized: bool,
    was_fullscreen: bool,
    glass_level: String,
    dark: bool,
}

fn saved_slot() -> &'static Mutex<Option<SavedGeometry>> {
    SAVED_GEOMETRY.get_or_init(|| Mutex::new(None))
}

pub(crate) fn clamp_voice_height(requested: f64, work_area_logical_height: f64) -> f64 {
    let ceiling = (work_area_logical_height * 0.72)
        .min(VOICE_BAR_MAX_HEIGHT)
        .max(VOICE_BAR_MIN_HEIGHT);
    if !requested.is_finite() {
        return VOICE_BAR_INITIAL_HEIGHT;
    }
    requested.clamp(VOICE_BAR_MIN_HEIGHT, ceiling)
}

pub(crate) fn voice_top_center_physical(
    work_x: i32,
    work_y: i32,
    work_width: u32,
    scale: f64,
    bar_width: f64,
) -> (i32, i32) {
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let x = work_x as f64 + (work_width as f64 - bar_width * scale) / 2.0;
    let y = work_y as f64 + VOICE_BAR_TOP_MARGIN * scale;
    (x.round() as i32, y.round() as i32)
}

fn work_area_logical_height(window: &WebviewWindow) -> f64 {
    let scale = window.scale_factor().unwrap_or(1.0);
    window
        .current_monitor()
        .ok()
        .flatten()
        .map(|m| m.work_area().size.height as f64 / scale)
        .unwrap_or(900.0)
}

fn place_at_top_center(window: &WebviewWindow, bar_width: f64) {
    let scale = window.scale_factor().unwrap_or(1.0);
    let area = window
        .current_monitor()
        .ok()
        .flatten()
        .map(|m| (m.work_area().position.x, m.work_area().position.y, m.work_area().size.width))
        .or_else(|| {
            window
                .app_handle()
                .primary_monitor()
                .ok()
                .flatten()
                .map(|m| (m.work_area().position.x, m.work_area().position.y, m.work_area().size.width))
        });
    let (x, y) = match area {
        Some((wx, wy, ww)) => voice_top_center_physical(wx, wy, ww, scale, bar_width),
        None => voice_top_center_physical(0, 0, (bar_width * scale) as u32, scale, bar_width),
    };
    let _ = window.set_position(Position::Physical(PhysicalPosition::new(x, y)));
}

pub(crate) fn enter_voice_bar(
    window: WebviewWindow,
    glass_level: String,
    dark: bool,
) -> Result<(), String> {
    // The master switch (Settings → Voice) hides the titlebar entry; the
    // command refuses too, in case a stale window still asks.
    if !voice_input_config(&window).enabled {
        return Err("语音输入已在 设置 → 语音 中关闭".to_string());
    }
    // The OS adapters exist on Windows and macOS only; the local engine runs
    // wherever cpal finds an input device.
    if voice_engine(&window) == "system" && !crate::platform::dictation_supported() {
        return Err("系统语音输入仅支持 Windows 和 macOS".to_string());
    }
    {
        let mut slot = saved_slot().lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_none() {
            let was_fullscreen = window.is_fullscreen().unwrap_or(false);
            if was_fullscreen {
                let _ = window.set_fullscreen(false);
            }
            let was_maximized = window.is_maximized().unwrap_or(false);
            if was_maximized {
                let _ = window.unmaximize();
            }
            if window.is_minimized().unwrap_or(false) {
                let _ = window.unminimize();
            }
            let outer_position = window
                .outer_position()
                .map_err(|e| format!("读取窗口位置失败: {e}"))?;
            let outer_size = window
                .outer_size()
                .map_err(|e| format!("读取窗口尺寸失败: {e}"))?;
            *slot = Some(SavedGeometry {
                outer_position,
                outer_size,
                was_maximized,
                was_fullscreen,
                glass_level: glass_level.clone(),
                dark,
            });
        }
    }

    // Clear native Acrylic / NSVisualEffectView and the rectangular window
    // shadow while the pill is up; CSS owns the capsule silhouette. Both are
    // restored on `exit_voice_bar`.
    let _ = crate::platform::apply_window_backdrop(&window, "off", dark);
    let _ = window.set_min_size(Some(Size::Logical(tauri::LogicalSize::new(
        200.0,
        VOICE_BAR_MIN_HEIGHT,
    ))));
    let _ = window.set_shadow(false);

    let height = clamp_voice_height(VOICE_BAR_INITIAL_HEIGHT, work_area_logical_height(&window));
    window
        .set_size(Size::Logical(tauri::LogicalSize::new(VOICE_BAR_WIDTH, height)))
        .map_err(|e| format!("调整语音条尺寸失败: {e}"))?;
    place_at_top_center(&window, VOICE_BAR_WIDTH);
    let _ = window.show();
    let _ = window.set_focus();
    Ok(())
}

pub(crate) fn resize_voice_bar(window: WebviewWindow, height: f64) -> Result<(), String> {
    let active = saved_slot().lock().map(|s| s.is_some()).unwrap_or(false);
    if !active {
        return Ok(());
    }
    let clamped = clamp_voice_height(height, work_area_logical_height(&window));
    window
        .set_size(Size::Logical(tauri::LogicalSize::new(VOICE_BAR_WIDTH, clamped)))
        .map_err(|e| format!("调整语音条高度失败: {e}"))?;
    place_at_top_center(&window, VOICE_BAR_WIDTH);
    Ok(())
}

pub(crate) fn exit_voice_bar(window: WebviewWindow) -> Result<Option<String>, String> {
    // Always runs through `stop_dictation` so parked system dictation windows
    // are restored even if the user toggled Win+H off themselves, and a local
    // engine stops listening; the engine thread then goes with the capsule.
    let _ = stop_dictation(window.clone());
    crate::asr::shutdown();
    let saved = saved_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    let Some(saved) = saved else {
        return Ok(None);
    };

    let _ = window.set_min_size(Some(Size::Logical(tauri::LogicalSize::new(
        MAIN_MIN_WIDTH,
        MAIN_MIN_HEIGHT,
    ))));
    let _ = window.set_shadow(true);
    window
        .set_size(Size::Physical(saved.outer_size))
        .map_err(|e| format!("恢复窗口尺寸失败: {e}"))?;
    window
        .set_position(Position::Physical(saved.outer_position))
        .map_err(|e| format!("恢复窗口位置失败: {e}"))?;
    if saved.was_maximized {
        let _ = window.maximize();
    } else if saved.was_fullscreen {
        let _ = window.set_fullscreen(true);
    }
    let kind = crate::platform::apply_window_backdrop(&window, &saved.glass_level, saved.dark)
        .map(str::to_string);
    let _ = window.set_focus();
    Ok(kind)
}

/// Open a listening round on the configured engine (`voice_input.engine`).
pub(crate) fn start_dictation(window: WebviewWindow) -> Result<(), String> {
    let voice_input = voice_input_config(&window);
    if !voice_input.enabled {
        return Err("语音输入已在 设置 → 语音 中关闭".to_string());
    }
    if voice_input.engine == "system" {
        if !crate::platform::dictation_supported() {
            return Err("系统语音输入仅支持 Windows 和 macOS".to_string());
        }
        crate::platform::start_dictation(&window)?;
        *crate::util::lock_recover(active_slot()) = ActiveDictation::System;
        return Ok(());
    }
    let app = window.app_handle().clone();
    let options = crate::asr::Options::from_config(&voice_input);
    crate::asr::start(&app, options)?;
    *crate::util::lock_recover(active_slot()) = ActiveDictation::Local;
    Ok(())
}

/// Close the listening round that `start_dictation` opened.
pub(crate) fn stop_dictation(window: WebviewWindow) -> Result<(), String> {
    let active = std::mem::replace(
        &mut *crate::util::lock_recover(active_slot()),
        ActiveDictation::Off,
    );
    match active {
        ActiveDictation::System => {
            let res = crate::platform::stop_dictation(&window);
            crate::platform::restore_dictation_windows();
            res
        }
        ActiveDictation::Local => {
            crate::asr::stop();
            Ok(())
        }
        ActiveDictation::Off => {
            crate::platform::restore_dictation_windows();
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_height_clamps_to_bounds_and_work_area() {
        assert_eq!(clamp_voice_height(20.0, 1080.0), 72.0);
        assert_eq!(clamp_voice_height(300.0, 1080.0), 300.0);
        assert_eq!(clamp_voice_height(900.0, 1080.0), 540.0);
        assert_eq!(clamp_voice_height(500.0, 400.0), 288.0);
        assert_eq!(clamp_voice_height(f64::NAN, 1080.0), 72.0);
    }

    #[test]
    fn top_center_centres_on_work_area_and_respects_scale() {
        assert_eq!(voice_top_center_physical(0, 0, 1920, 1.0, 560.0), (680, 24));
        assert_eq!(voice_top_center_physical(-2560, 0, 2560, 2.0, 560.0), (-1840, 48));
    }
}
