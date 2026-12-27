//! Platform-specific code — one folder per OS, dispatched by `cfg`.
//!
//! Only the active target's folder is compiled: `macos/` on macOS, `windows/`
//! on Windows, `linux/` on Linux (and any other non-macOS/non-Windows target).
//! This file is the one place the rest of the crate talks to; callers never
//! write a `target_os` check themselves.
//!
//! - `macos/` — window glass (`backdrop.rs`), the menu bar status item
//!   (`status_bar.rs`), the native app menu (`menu.rs`), locale, sleep lock
//!   (IOKit), browser candidates, process / shell / file-system helpers
//! - `windows/` — window glass + DWM rounding (`backdrop.rs`), the WebView2
//!   context-menu switch (`context_menu.rs`), stale-instance takeover
//!   (`takeover.rs`), locale (UI language), sleep lock, browser candidates,
//!   process / shell / file-system helpers, the fatal-error dialog (`dialog.rs`)
//! - `linux/` — no window backdrop, locale (environment variables), sleep lock
//!   (logind + screen savers over D-Bus), browser candidates, process / shell /
//!   file-system helpers

use std::path::{Path, PathBuf};
use tauri::{AppHandle, WebviewWindow};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as os;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as os;

#[cfg(not(any(windows, target_os = "macos")))]
mod linux;
#[cfg(not(any(windows, target_os = "macos")))]
use linux as os;

// ─── Window / app-level OS integration ───────────────────────────────────────

/// Whether this platform can drive native system dictation into a text field
/// (Windows `Win+H` voice typing, macOS AppKit Dictation).
pub(crate) fn dictation_supported() -> bool {
    os::dictation::SUPPORTED
}

/// Start OS dictation for the window's already-focused text field.
pub(crate) fn start_dictation(window: &WebviewWindow) -> Result<(), String> {
    os::dictation::start(window)
}

/// Stop OS dictation previously started by this window.
pub(crate) fn stop_dictation(window: &WebviewWindow) -> Result<(), String> {
    os::dictation::stop(window)
}

/// Restore any OS dictation floating windows that were parked off-screen
/// while keeping recognition state untouched (never toggles `Win+H`).
pub(crate) fn restore_dictation_windows() {
    os::dictation::restore_hidden();
}

/// Paint the window-level backdrop for one frosted-glass level and report
/// what ended up in effect (`mica` / `acrylic` / `vibrancy`), or `None` when
/// no backdrop is in effect. Called on startup and from
/// [`crate::set_window_vibrancy`]; `None` keeps the opaque canvas.
pub(crate) fn apply_window_backdrop(
    window: &WebviewWindow,
    level: &str,
    dark: bool,
) -> Option<&'static str> {
    os::apply_window_backdrop(window, level, dark)
}

/// The notification card's own material for one glass level: Windows reuses
/// the window recipe and rounds the card, macOS picks `Popover`, Linux has
/// none (the card falls back to its painted wash).
pub(crate) fn apply_card_backdrop(
    window: &WebviewWindow,
    level: &str,
    dark: bool,
) -> Option<&'static str> {
    os::apply_card_backdrop(window, level, dark)
}

/// Global-physical bottom-right corner of the usable area, plus any extra
/// margin the platform shell needs at the bottom.
pub(crate) fn card_work_area(app: &AppHandle) -> Result<(i32, i32, i32), String> {
    os::card_work_area(app)
}

/// Turn the webview's built-in right-click menu off — release builds only.
pub(crate) fn disable_default_context_menu(window: &WebviewWindow) {
    os::disable_default_context_menu(window)
}

/// Add the platform's persistent app entry point: the macOS menu bar status
/// item (the blinking rabbit). No-op on the other platforms.
pub(crate) fn setup_status_bar(app: &AppHandle) {
    os::setup_status_bar(app)
}

/// One session's turn started or settled — the macOS status bar keeps its
/// running-session badge in step with the same `turn-state` stream the
/// History panel reads. No-op on the other platforms.
pub(crate) fn note_turn_state(app: &AppHandle, state: &crate::events::TurnState) {
    os::note_turn_state(app, state)
}

/// How many conversations are blocked on the user right now (an approval or a
/// `todos ask` form). The macOS status bar shows the count on the badge,
/// ahead of the running-session count; no-op on the other platforms.
pub(crate) fn note_gates(app: &AppHandle, waiting: usize) {
    os::note_gates(app, waiting)
}

/// The status bar rabbit's smile, for the moments it cannot see itself: a
/// conversation starting or settling and a gate opening (`note_turn_state` /
/// `note_gates` call it directly), a notification card going up, the window
/// regaining focus — the same moments the homepage face smiles on. No-op on the
/// platforms without a status item.
pub(crate) fn tray_smile() {
    os::tray_smile()
}

/// Rebuild the status bar's right-click menu from the live state. Called by
/// the funnels the menu's sections read (a turn starting or settling, a gate
/// opening or closing, a timer being scheduled or cancelled) — a tray menu
/// cannot be rebuilt at open time. No-op on the other platforms.
pub(crate) fn refresh_status_menu(app: &AppHandle) {
    os::refresh_status_menu(app)
}

/// Re-show the app in the Dock before focusing its window: on macOS a window
/// brought forward from the status bar must not leave the app hidden behind
/// another one. No-op elsewhere.
pub(crate) fn restore_app_in_dock(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    {
        os::restore_app_in_dock(app);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
    }
}

/// Present the window the user asked for: un-minimize it and give it focus.
///
/// macOS starts the Dock's genie and only asks for focus once it has landed —
/// ordering the window front while it is still miniaturized is the flash
/// (see `platform/macos/mod.rs::present_window`). The other platforms send
/// the three setters straight through, which is what the single-instance
/// callback on the Windows main thread needs.
pub(crate) fn present_window(window: &WebviewWindow) {
    os::present_window(window)
}

/// Install the native app menu bar: only macOS has one (it lands in the
/// system-wide bar). On GTK/Win32 `set_menu` would draw a bar *inside* the
/// window above the decorations-less titlebar, so those platforms rely on the
/// titlebar's `⋯` menu, which carries the same entries.
pub(crate) fn install_app_menu(app: &tauri::App) {
    #[cfg(target_os = "macos")]
    {
        os::menu::install(app);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
    }
}

// ─── Locale ──────────────────────────────────────────────────────────────────

/// Raw OS user-interface language tag (`zh_CN`, `en-US`, …), or `None` when
/// the platform reads nothing. See `system_locale::detect`.
pub(crate) fn locale_tag() -> Option<String> {
    os::locale::locale_tag()
}

// ─── Sleep lock ──────────────────────────────────────────────────────────────

/// Ask the OS not to idle-suspend (`on`) or release that request. Best effort:
/// an error degrades to no sleep prevention, never to a broken app.
pub(crate) fn sleep_lock_apply(on: bool) -> Result<(), String> {
    os::sleep_lock::apply(on)
}

// ─── PDF engine candidates ───────────────────────────────────────────────────

/// Every Chromium engine location this OS uses, in preference order.
pub(crate) fn chromium_candidates() -> Vec<PathBuf> {
    os::browser::chromium_candidates()
}

/// Shared tail of the candidate lists: browser executables installed on `PATH`.
pub(crate) fn path_named(names: &[&str]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            for name in names {
                out.push(dir.join(name));
            }
        }
    }
    out
}

// ─── Process ─────────────────────────────────────────────────────────────────

/// Whether a process with `pid` is still running (zombies count as alive).
pub(crate) fn pid_alive(pid: u32) -> bool {
    os::process::pid_alive(pid)
}

/// Whether a process with `pid` has finished (a zombie counts as gone).
pub(crate) fn pid_gone(pid: u32) -> bool {
    os::process::pid_gone(pid)
}

/// Take an exclusive, non-blocking lock on `file`'s first byte:
/// `Ok(true)` taken, `Ok(false)` held elsewhere.
pub(crate) fn try_lock_file(file: &std::fs::File) -> std::io::Result<bool> {
    os::process::try_lock_file(file)
}

/// The process-wide spawn settings every child of this app gets: no console
/// window on Windows, an own process group on Unix so a cancel can kill the
/// whole tree.
pub(crate) fn configure_spawn(cmd: &mut tokio::process::Command) {
    os::process::configure_spawn(cmd);
}

/// Start a `std::process::Command` child without a console window (Windows).
pub(crate) fn no_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    os::process::no_window(cmd)
}

/// Put a freshly spawned child into the app's kill-on-exit job (Windows).
/// `false` on Unix, where the process group covers it.
pub(crate) fn assign_job(child: &tokio::process::Child) -> bool {
    os::process::assign_job(child)
}

/// Terminate the app's job object (Windows); `false` when there is none.
pub(crate) fn terminate_job() -> bool {
    os::process::terminate_job()
}

/// Kill a child and everything it spawned.
pub(crate) fn kill_tree(pid: u32) {
    os::process::kill_tree(pid);
}

/// Whether `cmd` resolves: an absolute path, a `PATH` entry (with `PATHEXT` on
/// Windows), or on Unix a command the user's login shell can find.
pub(crate) fn command_exists(cmd: &str) -> bool {
    os::process::command_exists(cmd)
}

/// Whether the user's login shell resolves `cmd` (Unix only; `false` on
/// Windows). The pre-flight check of a stdio MCP server's command.
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) fn command_exists_via_login_shell(cmd: &str) -> bool {
    #[cfg(unix)]
    {
        os::shell::command_exists_via_login_shell(cmd)
    }
    #[cfg(not(unix))]
    {
        let _ = cmd;
        false
    }
}

/// The `Command` for a plugin's resolved entry program (batch shims wrapped on
/// Windows).
pub(crate) fn plugin_command(program: &Path, args: &[String]) -> tokio::process::Command {
    os::process::plugin_command(program, args)
}

/// `candidate` with the platform's executable extensions tried (`PATHEXT` on
/// Windows; `None` elsewhere — the file either exists or it does not).
pub(crate) fn find_with_extension(candidate: &Path) -> Option<PathBuf> {
    os::process::find_with_extension(candidate)
}

/// The `Command` that starts `program` with `args` the way this OS needs for a
/// CLI agent: Windows routes `.cmd`/`.bat` shims through `cmd.exe` and `.ps1`
/// scripts through `powershell -File`; Unix starts it directly.
pub(crate) fn script_command(program: &Path, args: &[String]) -> tokio::process::Command {
    os::process::script_command(program, args)
}

/// Longest command line `program` can take before the OS refuses it: the
/// `cmd.exe` limit for shims, `CreateProcess`'s limit for executables, and no
/// limit on Unix (so the check never fires there).
pub(crate) fn command_line_limit(program: &Path) -> usize {
    os::process::command_line_limit(program)
}

/// How a child's output should be decoded (`OutputDecodeHint` in
/// `tools::process` is this type).
#[derive(Clone, Copy)]
pub(crate) enum DecodeHint {
    Default,
    /// Only Windows constructs this one (the `bash`/`sh` cmd_type runs in a
    /// cmd.exe window there); the variant exists on every target.
    #[cfg_attr(not(windows), allow(dead_code))]
    CmdShell,
    PowerShell,
}

/// Decode hint matching how a `run_shell` command of `cmd_type` was launched.
pub(crate) fn decode_hint_for_shell(cmd_type: &str) -> DecodeHint {
    os::process::decode_hint_for_shell(cmd_type)
}

/// Decode hint matching how a program was launched (`script_command`).
pub(crate) fn decode_hint_for_program(program: &Path) -> DecodeHint {
    os::process::decode_hint_for_program(program)
}

/// Decode bytes that are not UTF-8 and carry no BOM using the platform's
/// native code pages (Windows); `None` when the platform has no such step.
pub(crate) fn decode_native(bytes: &[u8], hint: DecodeHint) -> Option<String> {
    os::process::decode_native(bytes, hint)
}

/// Windows code-page decode with an explicit code-page order (tests pin GBK
/// this way); `None` on platforms without code pages.
#[cfg(windows)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn decode_with_code_pages(bytes: &[u8], code_pages: &[u32]) -> Option<String> {
    os::process::decode_with_code_pages(bytes, code_pages)
}

// ─── Shell ───────────────────────────────────────────────────────────────────

/// The shell every `run_shell` call uses in this build: `bash` on macOS/Linux,
/// `pwsh` on Windows.
pub(crate) use os::shell::{RUN_SHELL_LANGUAGE, RUN_SHELL_TYPE};

/// The command for the `bash`/`sh` command type: a login shell on Unix, a
/// `cmd.exe` wrapper with the code page switched to UTF-8 on Windows.
pub(crate) fn posix_shell_command(code: &str) -> tokio::process::Command {
    os::shell::posix_shell_command(code)
}

/// The command for the `powershell`/`pwsh` command type. `modern` prefers
/// PowerShell 7+ (`pwsh`) when installed; UTF-8 output is forced on Windows.
pub(crate) fn powershell_command(modern: bool, code: &str) -> tokio::process::Command {
    let program = if modern { pwsh_program() } else { "powershell" };
    let wrapped = os::shell::wrap_powershell_script(code);
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", &wrapped]);
    cmd
}

/// PowerShell 7+ (`pwsh`) when it is installed, else the built-in Windows
/// PowerShell.
fn pwsh_program() -> &'static str {
    static PROGRAM: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    PROGRAM.get_or_init(|| {
        if crate::executable::resolve_executable("pwsh").is_ok() {
            "pwsh"
        } else {
            "powershell"
        }
    })
}

/// The shell wrapper for a stdio MCP server, when this OS needs one: Windows
/// wraps `.cmd`/`.bat` shims and package-manager tools through PowerShell,
/// Unix routes non-absolute commands through the user's login shell (`-l -c`)
/// so init files supply `nvm` / `Homebrew` / `rustup` on `PATH`. `None` means
/// start `command` directly.
pub(crate) fn stdio_wrapper(command: &str, args: &[String]) -> Option<tokio::process::Command> {
    os::shell::stdio_wrapper(command, args)
}

/// The shell interpreter a plugin's `shell` runtime runs under: PowerShell on
/// Windows, bash/sh elsewhere.
pub(crate) fn plugin_shell_interpreter(
    extra_dirs: &[PathBuf],
) -> Result<(String, Vec<String>), String> {
    os::shell::plugin_shell_interpreter(extra_dirs)
}

/// The interpreter for one `mcp_self` runtime (`python` / `node` / `shell`) as
/// `(command, leading_args, script_ext)`.
pub(crate) fn runtime_spec(runtime: &str) -> Result<(String, Vec<String>, &'static str), String> {
    os::shell::runtime_spec(runtime)
}

/// Prefix a shell command line needs before a quoted program path
/// (`& ` on PowerShell, nothing on a POSIX shell).
pub(crate) fn shell_command_prefix() -> &'static str {
    os::shell::shell_command_prefix()
}

/// The non-PowerShell branch of a workspace-scoped shell script: `cd /d … &&`
/// on Windows, `cd '…'` plus a newline on Unix.
pub(crate) fn cd_prefixed_shell_code(start_dir: &Path, code: &str) -> String {
    os::shell::cd_prefixed_shell_code(start_dir, code)
}

// ─── File system ─────────────────────────────────────────────────────────────

/// Key for the file-lock registry's per-path maps (the Windows folding is what
/// makes one file one entry across verbatim and plain spellings).
pub(crate) fn lock_key(path: &Path) -> PathBuf {
    os::fs::lock_key(path)
}

/// Hide a directory (`FILE_ATTRIBUTE_HIDDEN` on Windows; a dot-prefixed name is
/// already hidden on Unix).
pub(crate) fn mark_hidden(path: &Path) {
    os::fs::mark_hidden(path)
}

/// Give an unpacked plugin entry back the executable bit it was packed with
/// (Unix; no-op on Windows).
pub(crate) fn restore_exec_mode(target: &Path, mode: Option<u32>) {
    os::fs::restore_exec_mode(target, mode)
}

/// The OS-specific spelling clean-up of a model-supplied path: Windows turns
/// `\` into `/` and drops a lone leading `/`; Unix leaves it.
pub(crate) fn normalize_input_spelling(value: String) -> String {
    os::fs::normalize_input_spelling(value)
}

/// Whether two paths name the same place: Windows compares case- and
/// separator-insensitively.
pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    os::fs::same_path(a, b)
}

/// `bin` or `Scripts` — the directory inside a venv that holds its
/// executables.
pub(crate) fn venv_bin_dir_name() -> &'static str {
    os::fs::venv_bin_dir_name()
}

/// `name` with the platform's executable extension (`python` → `python.exe` on
/// Windows).
pub(crate) fn exe_name(name: &str) -> String {
    os::fs::exe_name(name)
}

// ─── Last-resort dialog / stale-instance takeover ────────────────────────────

/// Put a start failure on screen when there is no window and no console: a
/// native message box on Windows, stderr everywhere else.
pub(crate) fn fatal_dialog(title: &str, body: &str) {
    #[cfg(windows)]
    {
        os::dialog::fatal_dialog(title, body);
    }
    #[cfg(not(windows))]
    {
        eprintln!("{title}\n{body}");
    }
}

/// Ask a stale instance (image replaced on disk since it started) to quit and
/// terminate it if it will not; `Outcome::Free` everywhere but Windows.
pub(crate) fn close_stale_instance(identifier: &str) -> crate::takeover::Outcome {
    #[cfg(windows)]
    {
        os::takeover::close_stale(identifier)
    }
    #[cfg(not(windows))]
    {
        let _ = identifier;
        crate::takeover::Outcome::Free
    }
}

/// Separator between `PATH`-like entries (`;` on Windows, `:` elsewhere).
pub(crate) fn path_list_separator() -> &'static str {
    os::fs::path_list_separator()
}

/// Rewrite path separators to the forward-slash display form.
pub(crate) fn forward_slashes(text: String) -> String {
    os::fs::forward_slashes(text)
}
