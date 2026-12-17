//! macOS process / file-lock primitives.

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

/// Size of the kernel's `struct kinfo_proc` on macOS (64-bit). The `libc`
/// crate exports no `kinfo_proc` for macOS, so [`KinfoProcHead`] restates
/// only its head and pads the rest out to this size.
const KINFO_PROC_SIZE: usize = 648;

/// The head of macOS's `struct kinfo_proc` up to `p_pid`; the remaining bytes
/// are padding. The offsets are pinned by the compile-time asserts below and
/// were verified against the macOS SDK (`p_stat` at 36, `p_pid` at 40).
#[repr(C)]
struct KinfoProcHead {
    /// `p_un` (16 bytes), `p_vmspace`, `p_sigacts`.
    _head: [u8; 32],
    _p_flag: libc::c_int,
    p_stat: libc::c_char,
    p_pid: libc::c_int,
    _rest: [u8; KINFO_PROC_SIZE - 44],
}

const _: () = {
    assert!(std::mem::size_of::<KinfoProcHead>() == KINFO_PROC_SIZE);
    assert!(std::mem::offset_of!(KinfoProcHead, p_stat) == 36);
    assert!(std::mem::offset_of!(KinfoProcHead, p_pid) == 40);
};

/// A zombie means the process is dead (every resource freed except the pid
/// slot), so it counts as gone — the reaper may not have run yet when
/// turn-end shutdown verifies a kill.
pub(crate) fn pid_gone(pid: u32) -> bool {
    use libc::{c_int, c_void, sysctl, CTL_KERN, KERN_PROC, KERN_PROC_PID};

    let mut info: KinfoProcHead = unsafe { std::mem::zeroed() };
    let mut mib: [c_int; 4] = [CTL_KERN, KERN_PROC, KERN_PROC_PID, pid as c_int];
    let mut len = std::mem::size_of::<KinfoProcHead>();
    let ok = unsafe {
        sysctl(
            mib.as_mut_ptr(),
            4,
            &mut info as *mut KinfoProcHead as *mut c_void,
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    // sysctl returns success with a zeroed entry when no such pid exists.
    if ok == 0 {
        return info.p_pid == 0 || info.p_stat as u32 == libc::SZOMB;
    }

    // sysctl refused (sandbox / EPERM): fall back to the signal check, which
    // only errs on the side of "still alive".
    let delivered = unsafe { libc::kill(pid as i32, 0) };
    delivered == -1 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

/// `flock(LOCK_EX | LOCK_NB)`: `Ok(true)` taken, `Ok(false)` held elsewhere.
/// The kernel drops the lock when the handle closes or the process dies — the
/// same "dropping the guard is this process exiting" semantics.
pub(crate) fn try_lock_file(file: &File) -> io::Result<bool> {
    use std::os::unix::io::AsRawFd;
    let acquired = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if acquired == 0 {
        return Ok(true);
    }
    let err = io::Error::last_os_error();
    // EWOULDBLOCK and EAGAIN are the same number on Linux and on macOS.
    if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
        return Ok(false);
    }
    Err(err)
}

/// Own process group, so a timeout/cancel can kill the whole tree (see
/// `crate::process_guard::kill_process_tree`).
pub(crate) fn configure_spawn(cmd: &mut tokio::process::Command) {
    cmd.process_group(0);
}

/// macOS has no console window to suppress.
pub(crate) fn no_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    cmd
}

/// No job object on macOS: the process group covers the tree.
pub(crate) fn assign_job(_child: &tokio::process::Child) -> bool {
    false
}

pub(crate) fn terminate_job() -> bool {
    false
}

/// Negative pid = whole process group (children call `process_group(0)`). Fall
/// back to the single pid when the child was not a group leader.
pub(crate) fn kill_tree(pid: u32) {
    unsafe {
        let _ = libc::kill(-(pid as i32), libc::SIGKILL);
        let _ = libc::kill(pid as i32, libc::SIGKILL);
    }
}

/// Absolute path, or a `PATH` entry, or — because `shell::stdio_wrapper`
/// launches bare names through the user's login shell, which sources the init
/// files — a command that login shell can find.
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

/// No `PATHEXT` on macOS: the file either exists or it does not.
pub(crate) fn find_with_extension(_candidate: &Path) -> Option<PathBuf> {
    None
}

/// macOS starts the program directly.
pub(crate) fn script_command(program: &Path, args: &[String]) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    command.args(args);
    command
}


/// No OS command-line limit worth checking here.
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

/// No native code pages to try: UTF-8 then lossy is the whole story.
pub(crate) fn decode_native(_bytes: &[u8], _hint: DecodeHint) -> Option<String> {
    None
}

/// `tokio::process::Command` for a plugin's resolved entry program.
pub(crate) fn plugin_command(program: &Path, args: &[String]) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    command.args(args);
    command
}
