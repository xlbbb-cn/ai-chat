//! The last resort when the app cannot start at all.
//!
//! `main.rs` compiles with `windows_subsystem = "windows"` outside debug
//! builds, so the process owns no console: a panic on the way up leaves nothing
//! behind. `AppLogger` is created inside `setup`, i.e. *after* the riskiest step
//! there is — Tauri creates the webview before the setup hook runs — so a
//! failure there writes no `app-*.log` line, shows no window and does not reach
//! the Windows event log either (the process just exits through a normal panic).
//! From the outside it is a flash and a disappearance.
//!
//! Two entry points cover that gap:
//!
//! * [`init`] installs a panic hook that appends to `crash.log` and, while the
//!   app is still starting, puts the message in a native message box;
//! * [`fatal`] does the same for a caller that holds the error itself — the main
//!   window creation in `setup` is the case that matters.
//!
//! `crash.log` deliberately sits beside the dated `app-*.log` files instead of
//! inside that rotation: a start failure is worth reading later.

use std::error::Error;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

/// Appended to on every start failure.
const CRASH_LOG: &str = "crash.log";

static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Cleared once `setup` has run to the end. Before that a panic means the app
/// will not come up at all and is worth a modal box; after it the window exists
/// and a background panic must not steal the screen.
static STARTING: AtomicBool = AtomicBool::new(true);

/// Point the module at the app data directory and take over panics.
///
/// Must run before anything can panic — in practice the first thing in
/// [`crate::run`].
pub fn init(data_dir: Option<PathBuf>) {
    if let Some(dir) = data_dir {
        let _ = DATA_DIR.set(dir);
    }
    std::panic::set_hook(Box::new(|info| {
        // Not naming the payload type keeps this compiling across the
        // `PanicInfo` / `PanicHookInfo` rename.
        let payload = if let Some(text) = info.payload().downcast_ref::<&str>() {
            (*text).to_string()
        } else if let Some(text) = info.payload().downcast_ref::<String>() {
            text.clone()
        } else {
            "<non-text panic>".to_string()
        };
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "<unknown>".to_string());
        on_panic(&payload, &location);
    }));
}

/// Startup is over: from here on a panic goes to `crash.log` only.
pub fn startup_finished() {
    STARTING.store(false, Ordering::SeqCst);
}

fn on_panic(payload: &str, location: &str) {
    let mut report = format!(
        "版本 {}\n线程 {} @ {location}\n{payload}",
        env!("CARGO_PKG_VERSION"),
        std::thread::current().name().unwrap_or("<unnamed>"),
    );
    if let Some(hint) = hint_for(payload) {
        report.push_str(&format!("\n提示：{hint}"));
    }
    // Only captured with `RUST_BACKTRACE=1`; the hook runs on the panicking
    // thread, so these are the frames that matter.
    let backtrace = std::backtrace::Backtrace::capture();
    if backtrace.status() == std::backtrace::BacktraceStatus::Captured {
        report.push_str(&format!("\n\n{backtrace}"));
    }
    append("PANIC", &report);
    if STARTING.load(Ordering::SeqCst) {
        show(
            "Rabbit Chat Studio 启动失败 / failed to start",
            &format!("{report}\n\n日志 / log：{}", crash_log_path().display()),
        );
    }
}

/// Report a failure the caller already holds, and put it on screen.
pub fn fatal(title: &str, body: &str) {
    append("FATAL", body);
    show(
        title,
        &format!("{body}\n\n日志 / log：{}", crash_log_path().display()),
    );
}

/// Record a step that happens before there is a logger to record it in (the
/// single-instance takeover is the only one today).
pub fn note(scope: &str, message: &str) {
    append(scope, message);
}

/// The whole `source()` chain, one line per level — the innermost line is
/// usually where the OS put its `0x…` code.
pub fn error_chain(err: &(dyn Error + 'static)) -> String {
    let mut text = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        text.push_str(&format!("\n  ← {cause}"));
        source = cause.source();
    }
    text
}

/// A plain-language line for the OS codes that account for most start failures.
pub fn hint_for(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase();
    EXPLAIN
        .iter()
        .find(|(code, _)| lower.contains(code))
        .map(|(_, hint)| *hint)
}

const EXPLAIN: &[(&str, &str)] = &[
    ("0x8007007e", "缺少 DLL —— WebView2 运行库或 VC++ 运行库不完整"),
    ("0x80070002", "找不到文件 —— WebView2 运行库可能已被卸载"),
    ("0x80040154", "组件未注册 —— 需要安装 WebView2 Evergreen 运行库"),
    ("0x80004005", "WebView2 通用失败 —— 重启一次，或重装 WebView2 运行库"),
    ("0xc0000139", "入口点找不到 —— 某个 DLL 的版本与程序不匹配"),
    ("0xc0000135", "缺少依赖 DLL —— 常见于 VC++ 运行库"),
    ("0xc0000005", "访问冲突 —— 启动早期崩溃，见上面的调用位置"),
];

/// Append to `crash.log`. Best effort: a failure to write must never recurse
/// through the panic hook.
fn append(level: &str, text: &str) {
    let Some(dir) = DATA_DIR.get() else { return };
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    let Ok(mut file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(CRASH_LOG))
    else {
        return;
    };
    let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    let _ = writeln!(file, "{stamp} [{level}] {}", text.trim_end());
}

fn crash_log_path() -> PathBuf {
    DATA_DIR
        .get()
        .map(|dir| dir.join(CRASH_LOG))
        .unwrap_or_default()
}

/// A native message box: the only thing that works with no app handle, no
/// window and no console.
fn show(title: &str, body: &str) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            MessageBoxW, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MB_TOPMOST,
        };
        let caption = wide(title);
        let text = wide(body);
        // SAFETY: both buffers are NUL-terminated UTF-16 that outlive the call;
        // a null owner makes it a free-standing box, which is what we need
        // before any window exists. Topmost, because the app has no window the
        // user would notice otherwise.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                caption.as_ptr(),
                MB_OK | MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST,
            );
        }
    }
    #[cfg(not(windows))]
    {
        eprintln!("{title}\n{body}");
    }
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct Inner;

    impl std::fmt::Display for Inner {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "inner cause")
        }
    }

    impl Error for Inner {}

    #[derive(Debug)]
    struct Outer(Inner);

    impl std::fmt::Display for Outer {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "outer failure")
        }
    }

    impl Error for Outer {
        fn source(&self) -> Option<&(dyn Error + 'static)> {
            Some(&self.0)
        }
    }

    #[test]
    fn error_chain_keeps_every_level() {
        let text = error_chain(&Outer(Inner));
        assert!(text.starts_with("outer failure"), "{text}");
        assert!(text.contains("inner cause"), "{text}");
        assert_eq!(text.matches('←').count(), 1, "{text}");
    }

    #[test]
    fn hint_finds_the_code_in_any_case() {
        assert!(hint_for("WebView2 error 0x80040154").is_some());
        assert!(hint_for("0X80040154").is_some());
        assert!(hint_for("Failed to setup app: nope").is_none());
    }

    #[test]
    fn hint_names_what_to_install() {
        assert!(hint_for("0x8007007e").unwrap().contains("WebView2"));
    }
}
