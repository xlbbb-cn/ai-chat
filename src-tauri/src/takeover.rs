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
pub(crate) const CLOSE_GRACE: Duration = Duration::from_secs(6);
/// How long the terminate call waits for the process to disappear.
pub(crate) const TERMINATE_WAIT: Duration = Duration::from_millis(2000);
/// Poll interval while waiting for the old process to exit.
pub(crate) const POLL: Duration = Duration::from_millis(50);
/// How much newer than the process start the image file has to be before it
/// counts as replaced. Absorbs the 2 s granularity of FAT timestamps and a copy
/// that is still in flight.
const REPLACED_MARGIN: Duration = Duration::from_secs(2);

/// Window class and title the single-instance plugin registers for
/// `identifier` (`platform_impl/windows.rs`); neither carries the version.
pub(crate) const CLASS_SUFFIX: &str = "-sic";
pub(crate) const WINDOW_SUFFIX: &str = "-siw";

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
pub(crate) fn image_replaced(started: SystemTime, image_modified: SystemTime) -> bool {
    match image_modified.duration_since(started) {
        Ok(gap) => gap > REPLACED_MARGIN,
        Err(_) => false,
    }
}

pub fn close_stale(identifier: &str) -> Outcome {
    crate::platform::close_stale_instance(identifier)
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
