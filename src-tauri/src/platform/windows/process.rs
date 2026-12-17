//! Windows process / file-lock primitives, code-page decoding, the job object
//! and PATHEXT resolution.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::platform::DecodeHint;

/// `CREATE_NO_WINDOW`: start the child without a console window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `cmd.exe /C` gives up well before the OS command-line limit.
const CMD_LINE_LIMIT: usize = 8_000;
/// `CreateProcess` accepts at most 32767 UTF-16 code units.
const CREATE_PROCESS_LIMIT: usize = 32_000;

/// `PROCESS_SYNCHRONIZE` is the cheapest access right that lets us wait on the
/// process, and it is enough to tell "running" from "exited".
pub(crate) fn pid_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return false;
    }
    let wait = unsafe { WaitForSingleObject(handle, 0) };
    unsafe { CloseHandle(handle) };
    wait == WAIT_TIMEOUT
}

/// Wait on a fresh `PROCESS_SYNCHRONIZE` handle; an unreachable `OpenProcess`
/// (invalid pid, exited and reaped) counts as gone. Signal happens at process
/// termination, independent of any reaping.
pub(crate) fn pid_gone(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            return true;
        }
        let waited = WaitForSingleObject(handle, 0);
        let _ = CloseHandle(handle);
        waited == WAIT_OBJECT_0
    }
}

/// `LockFileEx(LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY)` on the
/// first byte: `Ok(true)` taken, `Ok(false)` held elsewhere.
///
/// A byte-range lock belongs to the open handle, conflicts are reported between
/// handles (also within one process), and the kernel drops it when the handle
/// closes or the process dies — the same "dropping the guard is this process
/// exiting" semantics.
pub(crate) fn try_lock_file(file: &File) -> io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        LockFileEx, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY,
    };
    use windows_sys::Win32::System::IO::OVERLAPPED;

    // All-zero is the documented "one byte at offset 0, no event" request.
    let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
    let acquired = unsafe {
        LockFileEx(
            file.as_raw_handle() as _,
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            1,
            0,
            &mut overlapped,
        )
    };
    if acquired != 0 {
        return Ok(true);
    }
    let err = io::Error::last_os_error();
    // ERROR_LOCK_VIOLATION: another handle holds the byte range. Every other
    // failure (a file system that cannot lock) stays an error, because the
    // caller must not read "cannot tell" as "the role is free".
    const ERROR_LOCK_VIOLATION: i32 = 33;
    if err.raw_os_error() == Some(ERROR_LOCK_VIOLATION) {
        Ok(false)
    } else {
        Err(err)
    }
}

/// No console window for every child of this app.
pub(crate) fn configure_spawn(cmd: &mut tokio::process::Command) {
    cmd.creation_flags(CREATE_NO_WINDOW);
}

/// Start a `std::process::Command` child without a console window.
pub(crate) fn no_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(CREATE_NO_WINDOW)
}

// ─── Job object ──────────────────────────────────────────────────────────────

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};

/// Raw `HANDLE` stored as `usize` so it can live in a `OnceLock` (raw
/// pointers are not `Send`/`Sync`).
static JOB: OnceLock<usize> = OnceLock::new();

fn job_handle() -> Option<HANDLE> {
    let raw = JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return 0;
        }

        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const core::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 {
            windows_sys::Win32::Foundation::CloseHandle(job);
            return 0;
        }

        job as usize
    });

    (*raw != 0).then_some(*raw as HANDLE)
}

/// Put a freshly spawned child into the app's kill-on-exit job.
pub(crate) fn assign_job(child: &tokio::process::Child) -> bool {
    let Some(job) = job_handle() else {
        return false;
    };
    let Some(handle) = child.raw_handle() else {
        return false;
    };
    unsafe {
        // Nested jobs are supported on Windows 8+. Failure is non-fatal: the
        // pid stays tracked and `kill_all` terminates it explicitly.
        AssignProcessToJobObject(job, handle as HANDLE) != 0
    }
}

/// Terminate every process in the job at once.
pub(crate) fn terminate_job() -> bool {
    match job_handle() {
        Some(job) => unsafe { TerminateJobObject(job, 1) != 0 },
        None => false,
    }
}

/// `taskkill /F /T` — kill the child and everything it spawned.
pub(crate) fn kill_tree(pid: u32) {
    let mut command = std::process::Command::new("taskkill");
    command.args(["/F", "/T", "/PID", &pid.to_string()]);
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    no_window(&mut command);
    let _ = command.status();
}

/// Absolute path, or a `PATH` entry — with the `.exe` / `.cmd` / `.bat`
/// extensions `CreateProcess` would try.
pub(crate) fn command_exists(cmd: &str) -> bool {
    let path = Path::new(cmd);
    if path.is_absolute() {
        return path.exists();
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in path_var.split(';') {
            let candidate = Path::new(dir).join(cmd);
            if candidate.exists() {
                return true;
            }
            for suffix in ["exe", "cmd", "bat"] {
                if Path::new(dir).join(format!("{cmd}.{suffix}")).exists() {
                    return true;
                }
            }
        }
    }
    false
}

/// `candidate` with the `PATHEXT` extensions tried (`.ps1` appended: the app
/// launches PowerShell scripts too).
pub(crate) fn find_with_extension(candidate: &Path) -> Option<PathBuf> {
    let ext = candidate
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase());
    let already_has_extension =
        matches!(ext.as_deref(), Some("exe" | "cmd" | "bat" | "com" | "ps1"));
    if !already_has_extension {
        for extension in path_extensions() {
            let with_ext = PathBuf::from(format!("{}{}", candidate.display(), extension));
            if with_ext.is_file() {
                return Some(with_ext);
            }
        }
    }
    None
}

fn path_extensions() -> Vec<String> {
    let raw = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
    let mut extensions: Vec<String> = raw
        .split(';')
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .map(|value| value.to_lowercase())
        .collect();
    if !extensions.iter().any(|value| value == ".ps1") {
        extensions.push(".ps1".to_string());
    }
    if extensions.is_empty() {
        extensions.push(".exe".to_string());
    }
    extensions
}

enum ScriptKind {
    Direct,
    CmdShim,
    PsFile,
}

fn script_kind(program: &Path) -> ScriptKind {
    let ext = program
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "cmd" | "bat" => ScriptKind::CmdShim,
        "ps1" => ScriptKind::PsFile,
        _ => ScriptKind::Direct,
    }
}

/// The `Command` that starts a CLI program: `.cmd`/`.bat` shims go through
/// `cmd.exe`, `.ps1` scripts through `powershell -File`, everything else
/// directly.
pub(crate) fn script_command(program: &Path, args: &[String]) -> tokio::process::Command {
    match script_kind(program) {
        ScriptKind::CmdShim => {
            // `cmd.exe /D /S /C "<quoted program> <quoted args>"` — the outer
            // quote pair is required for `/S` to strip exactly one level.
            let inner = std::iter::once(quote_windows_argument(&program.to_string_lossy()))
                .chain(args.iter().map(|arg| quote_windows_argument(arg)))
                .collect::<Vec<_>>()
                .join(" ");
            let wrapped = format!("\"{}\"", inner);
            let comspec = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_string());
            let mut command = tokio::process::Command::new(comspec);
            command.args(["/D", "/S", "/C", &wrapped]);
            command
        }
        ScriptKind::PsFile => {
            let mut command = tokio::process::Command::new("powershell.exe");
            command.args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ]);
            command.arg(program);
            // Everything after `-File <script>` is passed through to the script
            // as literal strings: PowerShell parses none of it, so the arguments
            // must NOT be quoted for PowerShell (adding `'…'` would hand the
            // script a value that literally contains the quotes).
            command.args(args);
            command
        }
        ScriptKind::Direct => {
            let mut command = tokio::process::Command::new(program);
            command.args(args);
            command
        }
    }
}

/// Whether `program` is a `.cmd`/`.bat` shim (the `cmd.exe` length limit
/// applies to those).
fn is_cmd_shim(program: &Path) -> bool {
    matches!(script_kind(program), ScriptKind::CmdShim)
}

/// `tokio::process::Command` for a plugin's resolved entry program: a
/// `.cmd`/`.bat` shim goes through `cmd.exe /C`.
pub(crate) fn plugin_command(program: &Path, args: &[String]) -> tokio::process::Command {
    let mut command = if is_cmd_shim(program) {
        let mut command = tokio::process::Command::new("cmd.exe");
        command.arg("/C").arg(program);
        command
    } else {
        tokio::process::Command::new(program)
    };
    command.args(args);
    command
}

/// Longest command line `program` can take before the OS refuses it.
pub(crate) fn command_line_limit(program: &Path) -> usize {
    if is_cmd_shim(program) {
        CMD_LINE_LIMIT
    } else {
        CREATE_PROCESS_LIMIT
    }
}

/// Quote one argument for the Windows command line as re-parsed by
/// `CommandLineToArgvW` (the CRT/Go/Rust convention): wrap in double quotes and
/// escape embedded quotes, doubling any run of backslashes directly before a
/// quote. Inside the quotes cmd.exe treats `& | < > ^ ( )` literally, so only
/// `%VAR%` expansion (rare in prompts) can still alter the text — that is what
/// the `stdin` prompt mode is for.
fn quote_windows_argument(argument: &str) -> String {
    if argument.is_empty() {
        return "\"\"".to_string();
    }
    let needs_quotes = argument
        .chars()
        .any(|ch| ch.is_whitespace() || "\"&|<>^()".contains(ch));
    if !needs_quotes {
        return argument.to_string();
    }

    let mut out = String::with_capacity(argument.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in argument.chars() {
        match ch {
            '\\' => {
                backslashes += 1;
                out.push('\\');
            }
            '"' => {
                for _ in 0..backslashes {
                    out.push('\\');
                }
                out.push_str("\\\"");
                backslashes = 0;
            }
            _ => {
                backslashes = 0;
                out.push(ch);
            }
        }
    }
    for _ in 0..backslashes {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Windows code-page hint: a `bash`/`sh` command runs through `cmd.exe` here.
pub(crate) fn decode_hint_for_shell(cmd_type: &str) -> DecodeHint {
    match cmd_type {
        "bash" | "sh" => DecodeHint::CmdShell,
        "powershell" | "pwsh" => DecodeHint::PowerShell,
        _ => DecodeHint::Default,
    }
}

pub(crate) fn decode_hint_for_program(program: &Path) -> DecodeHint {
    match script_kind(program) {
        ScriptKind::CmdShim => DecodeHint::CmdShell,
        ScriptKind::PsFile => DecodeHint::PowerShell,
        ScriptKind::Direct => DecodeHint::Default,
    }
}

/// Try UTF-8 first, then the console/ANSI code pages (OEM before ACP for cmd,
/// ACP before OEM otherwise).
pub(crate) fn decode_native(bytes: &[u8], hint: DecodeHint) -> Option<String> {
    use windows_sys::Win32::Globalization::{GetACP, GetOEMCP};

    let mut code_pages = vec![65001];
    match hint {
        DecodeHint::CmdShell => {
            code_pages.push(unsafe { GetOEMCP() });
            code_pages.push(unsafe { GetACP() });
        }
        _ => {
            code_pages.push(unsafe { GetACP() });
            code_pages.push(unsafe { GetOEMCP() });
        }
    }

    decode_with_code_pages(bytes, &code_pages)
}

/// Decode `bytes` trying each code page in order (`None` when all fail).
pub(crate) fn decode_with_code_pages(bytes: &[u8], code_pages: &[u32]) -> Option<String> {
    let mut attempted = Vec::new();
    for &code_page in code_pages {
        if code_page == 0 || attempted.contains(&code_page) {
            continue;
        }
        attempted.push(code_page);
        if let Some(decoded) = decode_code_page(bytes, code_page) {
            return Some(decoded);
        }
    }
    None
}

fn decode_code_page(bytes: &[u8], code_page: u32) -> Option<String> {
    use windows_sys::Win32::Globalization::{MultiByteToWideChar, MB_ERR_INVALID_CHARS};

    let flags = if code_page == 65001 {
        MB_ERR_INVALID_CHARS
    } else {
        0
    };

    let wide_len = unsafe {
        MultiByteToWideChar(
            code_page,
            flags,
            bytes.as_ptr(),
            bytes.len() as i32,
            std::ptr::null_mut(),
            0,
        )
    };
    if wide_len <= 0 {
        return None;
    }

    let mut wide = vec![0u16; wide_len as usize];
    let written = unsafe {
        MultiByteToWideChar(
            code_page,
            flags,
            bytes.as_ptr(),
            bytes.len() as i32,
            wide.as_mut_ptr(),
            wide_len,
        )
    };
    if written <= 0 {
        return None;
    }

    Some(String::from_utf16_lossy(&wide[..written as usize]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_quoting_handles_quotes_and_backslashes() {
        assert_eq!(quote_windows_argument("plain"), "plain");
        assert_eq!(quote_windows_argument("two words"), "\"two words\"");
        assert_eq!(quote_windows_argument("say \"hi\""), "\"say \\\"hi\\\"\"");
        // Trailing backslash must be doubled so it does not escape the quote.
        assert_eq!(
            quote_windows_argument("C:\\dir with space\\"),
            "\"C:\\dir with space\\\\\""
        );
    }

    #[test]
    fn decodes_gbk_output_with_explicit_code_page() {
        let decoded = decode_with_code_pages(&[0x54, 0x65, 0x73, 0x74], &[936]).unwrap();
        assert_eq!(decoded, "Test");
    }
}
