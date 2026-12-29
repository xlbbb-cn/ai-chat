//! macOS system Dictation via AppKit's Edit-menu responder actions.
//!
//! `startDictation:` sent to `NSApplication` (target `nil`) travels the key
//! window's responder chain to WKWebView's content view, which inserts the
//! dictated text into the focused DOM textarea — no Accessibility permission
//! or global keyboard shortcut hook needed. `stop` tries the stop/cancel
//! selectors; the caller blurs the field right after as a fallback.
//!
//! Hiding the floating dictation bubble: Apple renders it in a separate
//! process with no public "hide bubble, keep listening" API. When the user
//! has *already* granted this app Accessibility trust (`AXIsProcessTrusted`
//! — checked read-only, never prompting for access) we move the Dictation
//! agent's AX windows off-screen via AXUIElement position and restore their
//! original positions on stop. Without trust it silently leaves the bubble
//! where macOS puts it.

use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use objc2::{sel, MainThreadMarker};
use objc2_app_kit::NSApplication;
use tauri::WebviewWindow;

pub(crate) const SUPPORTED: bool = true;

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXUIElementCreateApplication(pid_t: i32) -> *mut c_void;
    fn AXUIElementCopyAttributeValue(
        element: *mut c_void,
        attribute: *const c_void,
        value: *mut *mut c_void,
    ) -> i32;
    fn AXUIElementSetAttributeValue(
        element: *mut c_void,
        attribute: *const c_void,
        value: *const c_void,
    ) -> i32;
    fn AXValueCreate(value_type: u32, value_ptr: *const c_void) -> *mut c_void;
    fn AXValueGetValue(value: *const c_void, value_type: u32, value_ptr: *mut c_void) -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: *mut c_void);
    fn CFRetain(cf: *const c_void) -> *mut c_void;
    fn CFStringCreateWithCString(
        allocator: *const c_void,
        c_str: *const c_char,
        encoding: u32,
    ) -> *mut c_void;
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, idx: isize) -> *const c_void;
}

struct ParkedAxWindow {
    element: usize,
    x: f64,
    y: f64,
}

static PARK_SESSION: AtomicU64 = AtomicU64::new(0);
static PARKED_AX: OnceLock<Mutex<Vec<ParkedAxWindow>>> = OnceLock::new();
static STR_WINDOWS: OnceLock<usize> = OnceLock::new();
static STR_POSITION: OnceLock<usize> = OnceLock::new();

fn parked_slot() -> &'static Mutex<Vec<ParkedAxWindow>> {
    PARKED_AX.get_or_init(|| Mutex::new(Vec::new()))
}

fn cf_str(slot: &OnceLock<usize>, text: &[u8]) -> *const c_void {
    let ptr = *slot.get_or_init(|| unsafe {
        CFStringCreateWithCString(std::ptr::null(), text.as_ptr() as *const c_char, 0x0800_0100)
            as usize
    });
    ptr as *const c_void
}

fn candidate_pids() -> Vec<i32> {
    let mut pids = Vec::new();
    for name in ["Dictation", "DictationIM", "SpeechDictation"] {
        if let Ok(out) = std::process::Command::new("/usr/bin/pgrep")
            .args(["-x", name])
            .output()
        {
            if out.status.success() {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    if let Ok(pid) = line.trim().parse::<i32>() {
                        if pid > 0 && !pids.contains(&pid) {
                            pids.push(pid);
                        }
                    }
                }
            }
        }
    }
    pids
}

unsafe fn move_window_offscreen(win: *mut c_void) -> Option<CGPoint> {
    let mut pos_val: *mut c_void = std::ptr::null_mut();
    let pos_attr = cf_str(&STR_POSITION, b"AXPosition\0");
    if AXUIElementCopyAttributeValue(win, pos_attr, &mut pos_val) != 0 || pos_val.is_null() {
        return None;
    }
    let mut origin = CGPoint { x: 0.0, y: 0.0 };
    let ok = AXValueGetValue(pos_val, 1, &mut origin as *mut CGPoint as *mut c_void);
    CFRelease(pos_val);
    if !ok || origin.x > 9000.0 {
        return None;
    }
    let target = CGPoint { x: 12_000.0, y: origin.y };
    let new_val = AXValueCreate(1, &target as *const CGPoint as *const c_void);
    if new_val.is_null() {
        return None;
    }
    let set_err = AXUIElementSetAttributeValue(win, pos_attr, new_val);
    CFRelease(new_val);
    if set_err == 0 {
        Some(origin)
    } else {
        None
    }
}

unsafe fn park_tick(session: u64) {
    if !AXIsProcessTrusted() || session != PARK_SESSION.load(Ordering::SeqCst) {
        return;
    }
    let windows_attr = cf_str(&STR_WINDOWS, b"AXWindows\0");
    for pid in candidate_pids() {
        if session != PARK_SESSION.load(Ordering::SeqCst) {
            return;
        }
        let app = AXUIElementCreateApplication(pid);
        if app.is_null() {
            continue;
        }
        let mut wins: *mut c_void = std::ptr::null_mut();
        let err = AXUIElementCopyAttributeValue(app, windows_attr, &mut wins);
        CFRelease(app);
        if err != 0 || wins.is_null() {
            continue;
        }
        let count = CFArrayGetCount(wins).min(8);
        for i in 0..count {
            let raw = CFArrayGetValueAtIndex(wins, i);
            if raw.is_null() {
                continue;
            }
            let win = raw as *mut c_void;
            if let Some(origin) = move_window_offscreen(win) {
                CFRetain(win);
                if let Ok(mut guard) = parked_slot().lock() {
                    guard.push(ParkedAxWindow {
                        element: win as usize,
                        x: origin.x,
                        y: origin.y,
                    });
                }
            }
        }
        CFRelease(wins);
    }
}

fn restore_parked_inner() {
    let drained: Vec<ParkedAxWindow> = match parked_slot().lock() {
        Ok(mut g) => g.drain(..).collect(),
        Err(_) => Vec::new(),
    };
    for item in drained {
        unsafe {
            let element = item.element as *mut c_void;
            let pos_attr = cf_str(&STR_POSITION, b"AXPosition\0");
            let origin = CGPoint { x: item.x, y: item.y };
            let val = AXValueCreate(1, &origin as *const CGPoint as *const c_void);
            if !val.is_null() {
                AXUIElementSetAttributeValue(element, pos_attr, val);
                CFRelease(val);
            }
            CFRelease(element);
        }
    }
}

pub(crate) fn restore_hidden() {
    PARK_SESSION.fetch_add(1, Ordering::SeqCst);
    restore_parked_inner();
}

fn run_on_main(
    window: &WebviewWindow,
    f: impl FnOnce() -> bool + Send + 'static,
) -> Result<bool, String> {
    if MainThreadMarker::new().is_some() {
        return Ok(f());
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    window
        .run_on_main_thread(move || {
            let _ = tx.send(f());
        })
        .map_err(|e| e.to_string())?;
    rx.recv().map_err(|e| e.to_string())
}

fn send_action(action: objc2::runtime::Sel, window: &WebviewWindow) -> Result<bool, String> {
    run_on_main(window, move || unsafe {
        let mtm = MainThreadMarker::new().expect("already on main thread");
        let app = NSApplication::sharedApplication(mtm);
        app.sendAction_to_from(action, None, None)
    })
}

pub(crate) fn start(window: &WebviewWindow) -> Result<(), String> {
    let handled = send_action(sel!(startDictation:), window)?;
    if !handled {
        return Err("未找到可接收听写的输入框，请确认系统设置 → 键盘 → 听写已开启".to_string());
    }

    let session = PARK_SESSION.fetch_add(1, Ordering::SeqCst) + 1;
    restore_parked_inner();
    // Only runs when Accessibility trust was granted earlier — never prompts.
    std::thread::spawn(move || {
        for _ in 0..120 {
            if session != PARK_SESSION.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
            if session != PARK_SESSION.load(Ordering::SeqCst) {
                break;
            }
            unsafe { park_tick(session) };
        }
    });
    Ok(())
}

pub(crate) fn stop(window: &WebviewWindow) -> Result<(), String> {
    let stopped = send_action(sel!(stopDictation:), window)?;
    if !stopped {
        let _ = send_action(sel!(cancelDictation:), window)?;
    }
    restore_hidden();
    Ok(())
}
