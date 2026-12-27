//! Windows system dictation via the OS voice-typing chord (`Win+H`).
//!
//! `SendInput` posts the chord to the foreground WebView2 text control (the
//! voice capsule's focused textarea). The OS panel owns the microphone and
//! inserts recognised text through normal text input; `stop` toggles the
//! same chord to end it.
//!
//! Hiding the panel: WinRT `SpeechRecognizer` requires MSIX package identity,
//! so desktop Tauri apps drive `Win+H` instead. Hiding or closing the voice
//! typing HWND (`SW_HIDE` / `WM_CLOSE`) can end the recognition session, so
//! instead we **park** newly appeared `TextInputHost` top-level windows far
//! outside the virtual screen (`SetWindowPos` + `HWND_NOTOPMOST` +
//! `SWP_NOACTIVATE`) and keep re-parking them while dictation is on, then
//! restore their exact original rectangles on stop/exit.

use std::collections::HashMap;
use std::mem::size_of;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::WebviewWindow;
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_H, VK_LWIN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetSystemMetrics, GetWindowRect, GetWindowThreadProcessId,
    IsWindowVisible, SetWindowPos, HWND_NOTOPMOST, SM_CXVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, SWP_NOACTIVATE, SWP_NOSIZE,
};

pub(crate) const SUPPORTED: bool = true;

#[derive(Clone)]
struct WindowRectSnapshot {
    hwnd: isize,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    class_name: String,
}

static PARK_SESSION: AtomicU64 = AtomicU64::new(0);
static PARKED: OnceLock<Mutex<Vec<WindowRectSnapshot>>> = OnceLock::new();

fn parked_slot() -> &'static Mutex<Vec<WindowRectSnapshot>> {
    PARKED.get_or_init(|| Mutex::new(Vec::new()))
}

fn send_win_h() -> Result<(), String> {
    let key = |vk: u16, flags: u32| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [
        key(VK_LWIN as u16, 0),
        key(VK_H as u16, 0),
        key(VK_H as u16, KEYEVENTF_KEYUP),
        key(VK_LWIN as u16, KEYEVENTF_KEYUP),
    ];
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
    if sent != inputs.len() as u32 {
        return Err("无法触发系统听写快捷键 Win+H".to_string());
    }
    Ok(())
}

unsafe extern "system" fn collect_window(hwnd: HWND, lparam: LPARAM) -> i32 {
    let list = &mut *(lparam as *mut Vec<WindowRectSnapshot>);
    if IsWindowVisible(hwnd) == 0 {
        return 1;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid == std::process::id() || pid == 0 {
        return 1;
    }
    let mut rect: RECT = std::mem::zeroed();
    if GetWindowRect(hwnd, &mut rect) == 0 {
        return 1;
    }
    if rect.right - rect.left < 8 || rect.bottom - rect.top < 8 {
        return 1;
    }
    let mut buf = [0u16; 128];
    let len = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
    let class_name = if len > 0 {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        String::new()
    };
    list.push(WindowRectSnapshot {
        hwnd: hwnd as isize,
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
        class_name,
    });
    1
}

fn visible_windows() -> Vec<WindowRectSnapshot> {
    let mut list: Vec<WindowRectSnapshot> = Vec::new();
    unsafe {
        EnumWindows(
            Some(collect_window),
            &mut list as *mut Vec<WindowRectSnapshot> as LPARAM,
        );
    }
    list
}

fn is_dictation_like_window(snap: &WindowRectSnapshot) -> bool {
    let cls = snap.class_name.as_str();
    cls.contains("CoreWindow")
        || cls.contains("TextInput")
        || cls.contains("VoiceTyping")
        || cls.contains("InputApp")
}

/// Find windows owned by the OS input host (`TextInputHost` etc.) among new or
/// moved candidates by class signature. New top-level shell popup windows
/// right after `Win+H` have a `Windows.UI.Core.CoreWindow` class and are not
/// part of our own process; ordinary desktop apps have Win32/WPF/Qt classes.
fn looks_like_shell_popup(snap: &WindowRectSnapshot) -> bool {
    is_dictation_like_window(snap)
}

fn virtual_screen_right() -> i32 {
    unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) + GetSystemMetrics(SM_CXVIRTUALSCREEN) }
}

fn virtual_screen_top() -> i32 {
    unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) }
}

fn park_windows(candidates: &[WindowRectSnapshot], session: u64) {
    if session != PARK_SESSION.load(Ordering::SeqCst) {
        return;
    }
    let mut guard = match parked_slot().lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    if session != PARK_SESSION.load(Ordering::SeqCst) {
        return;
    }
    for snap in candidates {
        if guard.iter().any(|p| p.hwnd == snap.hwnd) {
            continue;
        }
        let target_x = virtual_screen_right() + 240;
        let target_y = if snap.top >= virtual_screen_top() {
            snap.top
        } else {
            virtual_screen_top()
        };
        let ok = unsafe {
            SetWindowPos(
                snap.hwnd as HWND,
                HWND_NOTOPMOST,
                target_x,
                target_y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            )
        };
        if ok != 0 {
            guard.push(snap.clone());
        }
    }
}

fn restore_parked_inner() {
    let drained: Vec<WindowRectSnapshot> = match parked_slot().lock() {
        Ok(mut g) => g.drain(..).collect(),
        Err(_) => Vec::new(),
    };
    for snap in drained {
        unsafe {
            // Only restore position; leave z-order flags alone so closing the
            // voice panel does not flicker a topmost window in front.
            SetWindowPos(
                snap.hwnd as HWND,
                0 as HWND,
                snap.left,
                snap.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

/// Restore any parked windows and stop the parking guard without sending
/// `Win+H` (safe to call even if the user toggled `Win+H` off themselves).
pub(crate) fn restore_hidden() {
    PARK_SESSION.fetch_add(1, Ordering::SeqCst);
    restore_parked_inner();
}

pub(crate) fn start(_window: &WebviewWindow) -> Result<(), String> {
    let baseline: HashMap<isize, WindowRectSnapshot> = visible_windows()
        .into_iter()
        .map(|s| (s.hwnd, s))
        .collect();
    let session = PARK_SESSION.fetch_add(1, Ordering::SeqCst) + 1;
    // Clean up anything stranded by an earlier session before starting fresh.
    restore_parked_inner();

    send_win_h()?;

    std::thread::spawn(move || {
        let mut tick = 0u32;
        loop {
            if session != PARK_SESSION.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(if tick < 12 { 250 } else { 700 }));
            if session != PARK_SESSION.load(Ordering::SeqCst) {
                break;
            }
            let current = visible_windows();
            let mut candidates: Vec<WindowRectSnapshot> = current
                .iter()
                .filter(|s| !baseline.contains_key(&s.hwnd) && looks_like_shell_popup(s))
                .cloned()
                .collect();

            // Some Win11 builds reuse the long-lived `Windows 输入体验`
            // CoreWindow instead of creating a new HWND. If nothing new was
            // parked after ~1s, park a baseline shell window whose rectangle
            // changed once voice typing started.
            if candidates.is_empty() && tick >= 4 {
                for s in &current {
                    if let Some(orig) = baseline.get(&s.hwnd) {
                        if is_dictation_like_window(s)
                            && (orig.left != s.left
                                || orig.top != s.top
                                || orig.right != s.right
                                || orig.bottom != s.bottom)
                        {
                            candidates.push(orig.clone());
                        }
                    }
                }
            }
            park_windows(&candidates, session);
            tick += 1;
        }
    });

    Ok(())
}

pub(crate) fn stop(_window: &WebviewWindow) -> Result<(), String> {
    let res = send_win_h();
    restore_hidden();
    // Some shell builds re-centre the popup once more while animating closed;
    // do one delayed best-effort restore of any stragglers? Only restore ones
    // we recorded — the list is already empty here, so no further action.
    res
}
