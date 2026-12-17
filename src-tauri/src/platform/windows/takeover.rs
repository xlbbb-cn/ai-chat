//! Closing the instance an in-place upgrade left behind.
//!
//! `tauri-plugin-single-instance` keys both its mutex and its message window on
//! the bundle identifier alone (`<id>-sim`, `<id>-sic` / `<id>-siw`), so a
//! process of *any* version counts as "the instance". An upgrade that starts the
//! new exe while the previous version is still open therefore lands in the
//! plugin's hand-over path: it forwards its command line to a window that
//! belongs to the old build and calls `std::process::exit(0)`. No window, no
//! `app-*.log` line, exit code 0 — indistinguishable from a crash.
//!
//! [`close_stale`] removes that dead end for the upgrade case only: a process
//! whose image has been *replaced on disk since it started* is asked to quit
//! (and terminated if it will not). A normal second launch runs the same,
//! unchanged image, is left alone, and is handed over to the plugin exactly as
//! before.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::{
    Foundation::{CloseHandle, FILETIME, HWND},
    System::Threading::{
        GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
        WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        PROCESS_TERMINATE,
    },
    UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId, PostMessageW, WM_CLOSE},
};

use crate::takeover::{
    image_replaced, Outcome, CLASS_SUFFIX, CLOSE_GRACE, POLL, TERMINATE_WAIT, WINDOW_SUFFIX,
};

/// Distance between the FILETIME epoch (1601-01-01) and the Unix epoch, in
/// 100 ns ticks.
const EPOCH_TICKS: u64 = 116_444_736_000_000_000;
/// `PROCESS_NAME_WIN32`: a plain `C:\…\app.exe` path.
const PROCESS_NAME_WIN32: u32 = 0;

pub(crate) fn close_stale(identifier: &str) -> Outcome {
    let Some((hwnd, pid)) = holder(identifier) else {
        return Outcome::Free;
    };
    // Same image, unchanged: an ordinary second launch. Focusing the
    // running window is the right answer there, so leave it to the plugin.
    if !image_replaced_since_start(pid) {
        return Outcome::Live(pid);
    }
    if let Err(err) = request_close(hwnd) {
        return Outcome::Stuck(pid, err);
    }
    if wait_exit(pid, CLOSE_GRACE) {
        return Outcome::Closed(pid);
    }
    match terminate(pid) {
        Ok(()) => Outcome::Killed(pid),
        Err(err) => Outcome::Stuck(pid, err),
    }
}

/// The single-instance message window, and the process that owns it.
fn holder(identifier: &str) -> Option<(HWND, u32)> {
    let class = wide(&format!("{identifier}{CLASS_SUFFIX}"));
    let window = wide(&format!("{identifier}{WINDOW_SUFFIX}"));
    // SAFETY: both strings are NUL-terminated UTF-16 and outlive the call;
    // a null result simply means no instance is running.
    let hwnd = unsafe { FindWindowW(class.as_ptr(), window.as_ptr()) };
    if hwnd.is_null() {
        return None;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    (pid != 0).then_some((hwnd, pid))
}

/// Whether `pid` is running an image that has been overwritten since it
/// started. `false` whenever that cannot be established — a process we may
/// not inspect is not one to kill.
fn image_replaced_since_start(pid: u32) -> bool {
    let (Some(image), Some(started)) = (image_path(pid), started_at(pid)) else {
        return false;
    };
    let Ok(modified) = std::fs::metadata(&image).and_then(|meta| meta.modified()) else {
        return false;
    };
    image_replaced(started, modified)
}

fn image_path(pid: u32) -> Option<PathBuf> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let mut buffer = vec![0u16; 32 * 1024];
    let mut len = buffer.len() as u32;
    // SAFETY: the buffer is `len` u16s and `len` is updated by the call.
    let ok = unsafe {
        QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, buffer.as_mut_ptr(), &mut len)
    };
    unsafe { CloseHandle(handle) };
    if ok == 0 || len == 0 {
        return None;
    }
    buffer.truncate(len as usize);
    Some(PathBuf::from(String::from_utf16_lossy(&buffer)))
}

fn started_at(pid: u32) -> Option<SystemTime> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let mut created = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut exited = created;
    let mut kernel = created;
    let mut user = created;
    // SAFETY: every pointer refers to a live local `FILETIME`.
    let ok =
        unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) };
    unsafe { CloseHandle(handle) };
    (ok != 0).then(|| filetime_to_system_time(created))
}

fn filetime_to_system_time(time: FILETIME) -> SystemTime {
    let ticks = ((time.dwHighDateTime as u64) << 32) | time.dwLowDateTime as u64;
    let unix_ticks = ticks.saturating_sub(EPOCH_TICKS);
    UNIX_EPOCH + Duration::from_nanos(unix_ticks.saturating_mul(100))
}

/// `WM_CLOSE` rather than `TerminateProcess`: the old build's quit path
/// checkpoints its database and removes its shadow directories.
fn request_close(hwnd: HWND) -> Result<(), String> {
    // SAFETY: the handle came from `FindWindowW` and is still alive there.
    let posted = unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
    if posted == 0 {
        return Err(format!(
            "PostMessage(WM_CLOSE) 失败：{}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

fn wait_exit(pid: u32, grace: Duration) -> bool {
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline {
        if !is_alive(pid) {
            return true;
        }
        std::thread::sleep(POLL);
    }
    !is_alive(pid)
}

fn is_alive(pid: u32) -> bool {
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return false;
    }
    // `WAIT_OBJECT_0` (0) means the process object is signalled, i.e. it has
    // exited; anything else (a timeout) means it is still running.
    let wait = unsafe { WaitForSingleObject(handle, 0) };
    unsafe { CloseHandle(handle) };
    wait != 0
}

fn terminate(pid: u32) -> Result<(), String> {
    let handle = unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return Err(format!("无法打开进程：{}", std::io::Error::last_os_error()));
    }
    let killed = unsafe { TerminateProcess(handle, 1) };
    let err = std::io::Error::last_os_error();
    if killed != 0 {
        unsafe { WaitForSingleObject(handle, TERMINATE_WAIT.as_millis() as u32) };
    }
    unsafe { CloseHandle(handle) };
    if killed == 0 {
        return Err(format!("TerminateProcess 失败：{err}"));
    }
    Ok(())
}

fn wide(text: &str) -> Vec<u16> {
    OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}
