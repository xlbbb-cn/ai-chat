//! Linux process / file-lock primitives.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use crate::platform::DecodeHint;

/// `kill(pid, 0)`: existence probe; EPERM still means "alive, owned by
/// somebody else".
pub(crate) fn pid_alive(pid: u32) -> bool {
    match unsafe { libc::kill(pid as libc::pid_t, 0) } {
        0 => true,
        _ => io::Error::last_os_error().raw_os_error() == Some(libc::EPERM),
    }
}

/// Linux: `/proc/<pid>/stat` state — a zombie means the process is dead
/// (every resource freed except the pid slot), so it counts as gone.
#[cfg(target_os = "linux")]
pub(crate) fn pid_gone(pid: u32) -> bool {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return true; // No /proc entry: the process is gone.
    };
    // Format: `pid (comm) state ...` — comm may contain spaces/parens, so
    // locate the state after the LAST ')'.
    let Some(rest) = stat.rsplit_once(')').map(|(_, rest)| rest) else {
        return true;
    };
    // State is the first non-space field; 'Z' = zombie = dead.
    !rest.trim_start().starts_with('Z')
}

/// Other unix desktops: `kill(pid, 0)`.
#[cfg(not(target_os = "linux"))]
pub(crate) fn pid_gone(pid: u32) -> bool {
    let delivered = unsafe { libc::kill(pid as i32, 0) };
    delivered == -1 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

/// `flock(LOCK_EX | LOCK_NB)`: `Ok(true)` taken, `Ok(false)` held elsewhere.
pub(crate) fn try_lock_file(file: &File) -> io::Result<bool> {
    use std::os::unix::io::AsRawFd;
    let acquired = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if acquired == 0 {
        return Ok(true);
    }
    let err = io::Error::last_os_error();
    if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
        return Ok(false);
    }
    Err(err)
}

/// Own process group, so a timeout/cancel can kill the whole tree.
pub(crate) fn configure_spawn(cmd: &mut tokio::process::Command) {
    cmd.process_group(0);
}

/// Unix has no console window to suppress.
pub(crate) fn no_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    cmd
}

/// No job object on Unix: the process group covers the tree.
pub(crate) fn assign_job(_child: &tokio::process::Child) -> bool {
    false
}

pub(crate) fn terminate_job() -> bool {
    false
}

/// Negative pid = whole process group.
pub(crate) fn kill_tree(pid: u32) {
    unsafe {
        let _ = libc::kill(-(pid as i32), libc::SIGKILL);
        let _ = libc::kill(pid as i32, libc::SIGKILL);
    }
}

/// Absolute path, a `PATH` entry, or a command the user's login shell can
/// find (bare names are launched through that shell — see
/// `shell::stdio_wrapper`).
pub(crate) fn command_exists(cmd: &str) -> bool {
    let path = Path::new(cmd);
    if path.is_absolute() {
        return path.exists();
    }
    if crate::platform::command_exists_via_login_shell(cmd) {
        return true;
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in path_var.split(':') {
            if Path::new(dir).join(cmd).exists() {
                return true;
            }
        }
    }
    false
}

/// No `PATHEXT` on Linux: the file either exists or it does not.
pub(crate) fn find_with_extension(_candidate: &Path) -> Option<PathBuf> {
    None
}

/// Linux starts the program directly.
pub(crate) fn script_command(program: &Path, args: &[String]) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    command.args(args);
    command
}


pub(crate) fn command_line_limit(_program: &Path) -> usize {
    usize::MAX
}

pub(crate) fn decode_hint_for_shell(cmd_type: &str) -> DecodeHint {
    match cmd_type {
        "powershell" | "pwsh" => DecodeHint::PowerShell,
        _ => DecodeHint::Default,
    }
}

pub(crate) fn decode_hint_for_program(_program: &Path) -> DecodeHint {
    DecodeHint::Default
}

/// No native code pages to try.
pub(crate) fn decode_native(_bytes: &[u8], _hint: DecodeHint) -> Option<String> {
    None
}

/// `tokio::process::Command` for a plugin's resolved entry program.
pub(crate) fn plugin_command(program: &Path, args: &[String]) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    command.args(args);
    command
}
