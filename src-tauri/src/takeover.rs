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

// Everything beyond the stub is the Windows path, and the arguments `Outcome`
// carries only exist to describe what it found. Off Windows the module reduces
// to `Outcome::Free`: those items are unreachable by design. Keep them compiled
// — `summary` and the tests exercise them — and tell the linter here instead of
// scattering `cfg` over every constant.
#![cfg_attr(not(windows), allow(dead_code))]

use std::time::{Duration, SystemTime};

/// How long a stale instance gets to quit on its own before it is terminated.
const CLOSE_GRACE: Duration = Duration::from_secs(6);
/// How long the terminate call waits for the process to disappear.
const TERMINATE_WAIT: Duration = Duration::from_millis(2000);
/// Poll interval while waiting for the old process to exit.
const POLL: Duration = Duration::from_millis(50);
/// How much newer than the process start the image file has to be before it
/// counts as replaced. Absorbs the 2 s granularity of FAT timestamps and a copy
/// that is still in flight.
const REPLACED_MARGIN: Duration = Duration::from_secs(2);

/// Window class and title the single-instance plugin registers for
/// `identifier` (`platform_impl/windows.rs`); neither carries the version.
const CLASS_SUFFIX: &str = "-sic";
const WINDOW_SUFFIX: &str = "-siw";

/// What [`close_stale`] found, and what it did about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing else was running.
    Free,
    /// Another instance runs the same, unchanged image: an ordinary second
    /// launch, left alone (the plugin hands over to it).
    Live(u32),
    /// A stale instance was asked to quit and did.
    Closed(u32),
    /// A stale instance ignored the request and was terminated.
    Killed(u32),
    /// A stale instance could not be closed; the string says why.
    Stuck(u32, String),
}

impl Outcome {
    /// One line for `crash.log` / the failure dialog, `None` when nothing was
    /// touched.
    pub fn summary(&self) -> Option<String> {
        match self {
            Outcome::Free => None,
            // Not touched, but this is exactly the launch that used to leave no
            // trace at all: the plugin hands over and exits 0.
            Outcome::Live(pid) => {
                Some(format!("另一个实例正在运行（pid {pid}），本次启动已交给它"))
            }
            Outcome::Closed(pid) => Some(format!("已关闭升级前遗留的实例（pid {pid}）")),
            Outcome::Killed(pid) => {
                Some(format!("旧实例（pid {pid}）未响应退出请求，已强制结束"))
            }
            Outcome::Stuck(pid, err) => Some(format!("旧实例（pid {pid}）无法关闭：{err}")),
        }
    }
}

/// True when the image on disk was written late enough after the process
/// started that the process cannot be running the current build.
///
/// The reverse direction (image older than the process) is the normal case and
/// has to stay `false`: a second launch of the *same* file must not be treated
/// as an upgrade.
fn image_replaced(started: SystemTime, image_modified: SystemTime) -> bool {
    match image_modified.duration_since(started) {
        Ok(gap) => gap > REPLACED_MARGIN,
        Err(_) => false,
    }
}

#[cfg(windows)]
pub use sys::close_stale;

/// Nothing to take over on other platforms: the mutex is per login session and
/// a replaced binary is not a running process.
#[cfg(not(windows))]
pub fn close_stale(_identifier: &str) -> Outcome {
    Outcome::Free
}

#[cfg(windows)]
mod sys {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::time::{Instant, UNIX_EPOCH};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, FILETIME, HWND},
        System::Threading::{
            GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
            WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            PROCESS_TERMINATE,
        },
        UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId, PostMessageW, WM_CLOSE},
    };

    /// Distance between the FILETIME epoch (1601-01-01) and the Unix epoch, in
    /// 100 ns ticks.
    const EPOCH_TICKS: u64 = 116_444_736_000_000_000;
    /// `PROCESS_NAME_WIN32`: a plain `C:\…\app.exe` path.
    const PROCESS_NAME_WIN32: u32 = 0;

    pub fn close_stale(identifier: &str) -> Outcome {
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
        let ok = unsafe {
            GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user)
        };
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
            return Err(format!(
                "无法打开进程：{}",
                std::io::Error::last_os_error()
            ));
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: u64) -> SystemTime {
        std::time::UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn an_untouched_image_is_not_replaced() {
        // The process started after its file was written: a normal launch.
        assert!(!image_replaced(at(1_000), at(900)));
        assert!(!image_replaced(at(1_000), at(1_000)));
    }

    #[test]
    fn a_small_difference_is_not_replaced() {
        // Installer copies the exe, the app starts immediately after: same
        // build, not an upgrade.
        assert!(!image_replaced(at(1_000), at(1_001)));
    }

    #[test]
    fn an_image_written_after_start_is_replaced() {
        // Installed at 09:53, started at 08:10 the same morning.
        assert!(image_replaced(at(1_000), at(1_000 + 3_600)));
    }

    #[test]
    fn every_other_instance_leaves_a_line() {
        assert_eq!(Outcome::Free.summary(), None);
        assert!(Outcome::Live(42).summary().unwrap().contains("42"));
        assert!(Outcome::Closed(42).summary().unwrap().contains("42"));
        assert!(Outcome::Killed(42).summary().unwrap().contains("强制"));
        assert!(Outcome::Stuck(42, "拒绝访问".into())
            .summary()
            .unwrap()
            .contains("拒绝访问"));
    }
}
