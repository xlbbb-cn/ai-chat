// Child-process execution and output decoding: `run_command_timed`, and the
// Windows code-page aware decoding of child stdout/stderr.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::result::ToolResult;

/// Which code page the child's output most likely speaks, so Windows can
/// decode it before falling back to lossy UTF-8 (`platform::DecodeHint`).
pub(crate) use crate::platform::DecodeHint as OutputDecodeHint;

pub(crate) fn decode_process_bytes(bytes: &[u8], hint: OutputDecodeHint) -> String {
    if bytes.is_empty() {
        return String::new();
    }

    if let Some(decoded) = decode_with_bom(bytes) {
        return decoded;
    }

    if let Ok(decoded) = std::str::from_utf8(bytes) {
        return decoded.to_string();
    }

    if let Some(decoded) = crate::platform::decode_native(bytes, hint) {
        return decoded;
    }

    String::from_utf8_lossy(bytes).to_string()
}

fn decode_with_bom(bytes: &[u8]) -> Option<String> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return std::str::from_utf8(&bytes[3..])
            .ok()
            .map(|text| text.to_string());
    }

    if bytes.starts_with(&[0xFF, 0xFE]) {
        return Some(String::from_utf16_lossy(&utf16_units_le(&bytes[2..])));
    }

    if bytes.starts_with(&[0xFE, 0xFF]) {
        return Some(String::from_utf16_lossy(&utf16_units_be(&bytes[2..])));
    }

    None
}

fn utf16_units_le(bytes: &[u8]) -> Vec<u16> {
    bytes
        .chunks_exact(2)
        .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
        .collect()
}

fn utf16_units_be(bytes: &[u8]) -> Vec<u16> {
    bytes
        .chunks_exact(2)
        .map(|chunk| u16::from_be_bytes([chunk[0], chunk[1]]))
        .collect()
}

// Only the test build decodes with an explicit code-page order; a shipping
// build decodes through `decode_process_bytes` and never names this alias.
#[cfg(windows)]
#[cfg_attr(not(test), allow(unused_imports))]
pub(super) use crate::platform::decode_with_code_pages as decode_windows_process_bytes_with_code_pages;

fn format_process_output(output: std::process::Output, hint: OutputDecodeHint) -> ToolResult {
    let stdout = decode_process_bytes(&output.stdout, hint);
    let stderr = decode_process_bytes(&output.stderr, hint);

    let mut result = String::new();
    if !stdout.is_empty() {
        result.push_str(&stdout);
    }
    if !stderr.is_empty() {
        if !result.is_empty() {
            result.push('\n');
        }
        result.push_str("STDERR:\n");
        result.push_str(&stderr);
    }
    // The exit status is the verdict. Nothing above looked at whether stdout
    // begins with "Error" — a `grep -h Error app.log` that found its lines is a
    // successful call whose output happens to start with the word.
    let exit_code = output.status.code();
    let success = output.status.success();
    if !output.status.success() {
        result.push_str(&format!(
            "\nExit code: {}",
            exit_code.unwrap_or(-1)
        ));
    }
    if result.is_empty() {
        result = "(no output)".to_string();
    }
    ToolResult::process(result, exit_code, success).clipped_to_budget()
}

pub(crate) fn decode_hint_for_shell(cmd_type: &str) -> OutputDecodeHint {
    crate::platform::decode_hint_for_shell(cmd_type)
}

/// Extra environment mounted into a child this module launches.
///
/// Every entry is optional and independent:
///
/// - `scripts` — the workspace script library; prepended to the child's `PATH`
///   so a script resolves library entries (and programs they spawn) there.
/// - `env_dirs` — the host environment root from app data (`env/bin`, for
///   tools the assistant installed), mounted right behind the script library.
/// - `venv` — the host Python venv (`<app data>/env/py313`); its `bin/`
///   (`Scripts/` on Windows) joins the child's `PATH` right behind the script
///   library, and `VIRTUAL_ENV` names it, so `python` / `python3` inside a
///   child is the 3.13 interpreter and `sys.prefix` points at the venv.
///
/// `run_shell` (including its `serve` processes) passes all three; every other
/// caller passes `Mounts::default()`.
#[derive(Clone, Copy, Default)]
pub(crate) struct Mounts<'a> {
    pub scripts: Option<&'a Path>,
    /// Host directories from app data `env/` (e.g. `env/bin` for tools the
    /// assistant installed), mounted behind the script library —
    /// `run_shell` passes `env::tool_path_dirs`.
    pub env_dirs: &'a [PathBuf],
    /// The 3.13 venv `VIRTUAL_ENV` names and whose `bin/` goes on `PATH`.
    pub venv: Option<&'a Path>,
}

/// Build a command for `cmd_type` rooted at `cwd`, without running it, with the
/// [`Mounts`] the caller wants in the child's environment (`run_shell` and its
/// `serve` processes pass the workspace mounts, every other caller
/// `Mounts::default()`).
pub(crate) fn build_command_with_path(
    cmd_type: &str,
    code: &str,
    cwd: Option<PathBuf>,
    mounts: Mounts<'_>,
) -> Result<tokio::process::Command, String> {
    let mut cmd = match cmd_type {
        "bash" | "sh" => crate::platform::posix_shell_command(code),
        // `pwsh` (the Windows build's shell) runs PowerShell 7+ when it is
        // installed and falls back to Windows PowerShell; the explicit
        // `powershell` cmd_type keeps the built-in shell, so existing
        // 5.1-only scripts are not silently moved to a different engine.
        "powershell" | "pwsh" => crate::platform::powershell_command(cmd_type == "pwsh", code),
        _ => return Err(format!("Unsupported command type: {}", cmd_type)),
    };

    finish_command(&mut cmd, cwd, mounts);
    Ok(cmd)
}

/// Apply the process-wide launch options shared by every child this module
/// starts: working directory, `PWD`, the [`Mounts`] `PATH` entries, and the
/// platform-specific process-group/console settings.
fn finish_command(
    cmd: &mut tokio::process::Command,
    cwd: Option<PathBuf>,
    mounts: Mounts<'_>,
) {
    if let Some(dir) = cwd {
        cmd.current_dir(&dir);
        // `current_dir` does not update the inherited `PWD`, and programs that
        // resolve their project root from it would keep seeing the app's launch
        // directory. Keep the two in sync for the shell types (same rule as
        // `agents/cli.rs` and `mcp.rs`).
        cmd.env("PWD", &dir);
    }

    // Mounted in order: the script library first (a library script beats a
    // same-named program), then the app-data environment directories
    // (`<env root>/bin`, the venv's `bin/`), then the inherited `PATH`.
    // `env::prepend_to_path` de-duplicates, so a directory named twice is
    // harmless (the venv's `bin/` arrives both mounted and inside `env_dirs`).
    let mut mounted: Vec<PathBuf> = Vec::new();
    if let Some(dir) = mounts.scripts {
        mounted.push(dir.to_path_buf());
    }
    mounted.extend(mounts.env_dirs.iter().cloned());
    if let Some(venv) = mounts.venv {
        mounted.push(crate::env::venv_bin_dir(venv));
        // A venv on `PATH` without `VIRTUAL_ENV` is half an activation: tools
        // that resolve their environment from it would still see the host.
        cmd.env("VIRTUAL_ENV", venv);
        // `PYTHONHOME` overrides the venv's own prefix, so the "mounted" python
        // would silently load the host stdlib — a real activation clears it.
        cmd.env_remove("PYTHONHOME");
    }
    if !mounted.is_empty() {
        let dirs: Vec<&Path> = mounted.iter().map(PathBuf::as_path).collect();
        cmd.env("PATH", crate::env::prepend_to_path(&dirs));
    }

    crate::platform::configure_spawn(cmd);

    // A dropped run (e.g. the 30s timeout future in `execute_tool`) must not
    // leave the child running.
    cmd.kill_on_drop(true);
}

/// Run a command with a timeout, optionally in a cancellable background-task
/// mode.
///
/// One runner serves both modes. The child goes into its own process group and
/// its two pipes are drained by reader tasks, so a timeout (or a background
/// task's cancel flag) kills the whole process tree through
/// `process_guard::kill_process_tree` — the same kill the Stop button and app
/// exit use — and still reports what the command had already printed. A
/// `bash` / `pwsh` script routinely spawns grandchildren, and dropping a future
/// only reaches it through `kill_on_drop`, which terminates the direct child
/// alone.
///
/// A timeout result carries the tail of that partial output plus the caller's
/// `timeout_advice` (what to do next): a bare "timed out" leaves the model
/// with no data and no way forward, so it tends to wrap the turn up there.
///
/// `mounts` is what `run_shell` passes: the workspace script library plus the
/// host environment (its `bin/` and the 3.13 venv).
pub(crate) async fn run_command_timed(
    cmd_type: String,
    code: String,
    cwd: Option<PathBuf>,
    timeout_secs: u64,
    cancel: Option<Arc<AtomicBool>>,
    mounts: Mounts<'_>,
    timeout_advice: &str,
) -> ToolResult {
    let decode_hint = decode_hint_for_shell(&cmd_type);
    let cmd = match build_command_with_path(&cmd_type, &code, cwd, mounts) {
        Ok(cmd) => cmd,
        Err(err) => return ToolResult::error(format!("Error: {err}")),
    };
    let label = format!("{cmd_type} shell command");
    run_prepared_raced(
        cmd,
        timeout_secs,
        cancel,
        decode_hint,
        label,
        timeout_advice,
    )
    .await
}

/// How much of one stream a timed-out command keeps in its result.
const TIMEOUT_OUTPUT_TAIL_BYTES: usize = 4096;

/// Spawn the prepared command, then race its exit against the timeout and the
/// optional cancel flag. Both pipes are drained by their own tasks while the
/// child runs: a full pipe buffer cannot hold it up, and the bytes already
/// printed are still in the buffers when a kill ends the run.
async fn run_prepared_raced(
    mut cmd: tokio::process::Command,
    timeout_secs: u64,
    cancel: Option<Arc<AtomicBool>>,
    decode_hint: OutputDecodeHint,
    label: String,
    timeout_advice: &str,
) -> ToolResult {
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => return ToolResult::error(format!("Error: failed to start command: {err}")),
    };
    let pid = child.id();
    // Registered for app-exit cleanup even though this task is turn-scoped:
    // a crash must not leave the child running.
    let tracked = crate::process_guard::track_child(&child, label);

    let stdout_buf: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
    let stderr_buf: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
    let stdout_reader = child
        .stdout
        .take()
        .map(|pipe| tokio::spawn(pump_output(pipe, stdout_buf.clone())));
    let stderr_reader = child
        .stderr
        .take()
        .map(|pipe| tokio::spawn(pump_output(pipe, stderr_buf.clone())));

    // Reaping stays in its own task; the select below only decides whether to
    // kill the tree first.
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let _ = tx.send(child.wait().await);
    });

    enum End {
        Exited(std::io::Result<std::process::ExitStatus>),
        /// The wait task went away without an answer.
        Lost,
        TimedOut,
        Cancelled,
    }
    let interrupted = async {
        match cancel.as_ref() {
            Some(flag) => wait_cancelled(flag).await,
            None => std::future::pending::<()>().await,
        }
    };
    tokio::pin!(interrupted);
    let end = tokio::select! {
        received = rx => match received {
            Ok(status) => End::Exited(status),
            Err(_) => End::Lost,
        },
        _ = tokio::time::sleep(Duration::from_secs(timeout_secs)) => End::TimedOut,
        _ = &mut interrupted => End::Cancelled,
    };

    match end {
        End::Exited(Ok(status)) => {
            // The child is reaped, so both pipes reach EOF and the readers
            // finish: joining them collects everything it ever printed.
            drain_output((stdout_reader, stderr_reader)).await;
            drop(tracked);
            format_process_output(
                std::process::Output {
                    status,
                    stdout: buffer_bytes(&stdout_buf),
                    stderr: buffer_bytes(&stderr_buf),
                },
                decode_hint,
            )
        }
        End::Exited(Err(_)) | End::Lost => {
            drop(tracked);
            ToolResult::error(
                "Error: the command could not be awaited (process handle lost).".to_string(),
            )
        }
        End::TimedOut => {
            crate::process_guard::kill_process_tree(pid);
            drain_output_within((stdout_reader, stderr_reader)).await;
            drop(tracked);
            timed_out_result(
                timeout_secs,
                &tail_bytes(&stdout_buf, TIMEOUT_OUTPUT_TAIL_BYTES),
                &tail_bytes(&stderr_buf, TIMEOUT_OUTPUT_TAIL_BYTES),
                decode_hint,
                timeout_advice,
            )
        }
        End::Cancelled => {
            crate::process_guard::kill_process_tree(pid);
            drain_output_within((stdout_reader, stderr_reader)).await;
            drop(tracked);
            ToolResult::error(
                "Error: Background task cancelled — the process tree was terminated.".to_string(),
            )
        }
    }
}

/// Read a child pipe to EOF, appending every chunk to `sink`.
async fn pump_output<R>(mut pipe: R, sink: Arc<Mutex<Vec<u8>>>)
where
    R: tokio::io::AsyncRead + Unpin,
{
    use tokio::io::AsyncReadExt;
    let mut chunk = [0u8; 8192];
    loop {
        match pipe.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(read) => {
                if let Ok(mut buf) = sink.lock() {
                    buf.extend_from_slice(&chunk[..read]);
                }
            }
        }
    }
}

type OutputReaders = (
    Option<tokio::task::JoinHandle<()>>,
    Option<tokio::task::JoinHandle<()>>,
);

/// Wait for both pipe readers to reach EOF.
async fn drain_output(readers: OutputReaders) {
    if let Some(reader) = readers.0 {
        let _ = reader.await;
    }
    if let Some(reader) = readers.1 {
        let _ = reader.await;
    }
}

/// After a kill, give the readers a moment to reach EOF so what was printed
/// just before the kill lands in the buffers — but never hold the result on a
/// pipe a killed process left open.
async fn drain_output_within(readers: OutputReaders) {
    let _ = tokio::time::timeout(Duration::from_millis(500), drain_output(readers)).await;
}

fn buffer_bytes(buf: &Arc<Mutex<Vec<u8>>>) -> Vec<u8> {
    buf.lock().map(|buf| buf.clone()).unwrap_or_default()
}

/// The last `max` bytes of a buffer, and whether the head was cut off (a cut
/// can land mid-character; the lossy decode turns that into one replacement
/// character, which `tail_text` trims).
fn tail_bytes(buf: &Arc<Mutex<Vec<u8>>>, max: usize) -> (Vec<u8>, bool) {
    let Ok(buf) = buf.lock() else {
        return (Vec::new(), false);
    };
    let start = buf.len().saturating_sub(max);
    (buf[start..].to_vec(), start > 0)
}

fn tail_text(tail: &(Vec<u8>, bool), hint: OutputDecodeHint) -> String {
    let text = decode_process_bytes(&tail.0, hint);
    if tail.1 {
        text.trim_start_matches('\u{FFFD}').to_string()
    } else {
        text
    }
}

/// The result of a run whose tree was killed at the deadline. The first
/// sentence keeps the wording the background-task status check looks for
/// (`llm_complete::background` matches "timed out after").
fn timed_out_result(
    timeout_secs: u64,
    stdout: &(Vec<u8>, bool),
    stderr: &(Vec<u8>, bool),
    decode_hint: OutputDecodeHint,
    advice: &str,
) -> ToolResult {
    let mut text = format!(
        "Command timed out after {timeout_secs} seconds — the process tree was terminated."
    );
    if !advice.is_empty() {
        text.push('\n');
        text.push_str(advice);
    }
    let stdout = tail_text(stdout, decode_hint);
    let stderr = tail_text(stderr, decode_hint);
    if stdout.is_empty() && stderr.is_empty() {
        text.push_str("\nIt printed nothing before the timeout.");
    } else {
        text.push_str("\nOutput printed before the timeout (tail):");
        if !stdout.is_empty() {
            text.push('\n');
            text.push_str(&stdout);
        }
        if !stderr.is_empty() {
            text.push_str("\nSTDERR:\n");
            text.push_str(&stderr);
        }
    }
    ToolResult::error(text)
}

/// Resolve once `flag` is set. Never completes otherwise, so `select!` uses it
/// purely as an interrupt.
async fn wait_cancelled(flag: &Arc<AtomicBool>) {
    loop {
        if flag.load(Ordering::SeqCst) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[cfg(test)]
mod tests {

    /// The background runner must react to the task's cancel flag: the whole
    /// process tree is killed and a cancellation marker is returned instead of
    /// the command's normal output.
    #[cfg(windows)]
    #[tokio::test]
    async fn cancelled_background_command_reports_cancellation() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        use std::time::Duration;

        let flag = Arc::new(AtomicBool::new(false));
        let trigger = flag.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            trigger.store(true, Ordering::SeqCst);
        });

        let started = std::time::Instant::now();
        let output = super::run_command_timed(
            "powershell".to_string(),
            "Start-Sleep -Seconds 30".to_string(),
            None,
            60,
            Some(flag),
            super::Mounts::default(),
            "",
        )
        .await;

        assert!(
            output.text.contains("cancelled"),
            "unexpected output: {}",
            output.text
        );
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "cancellation did not interrupt the command"
        );
    }

    /// Whether `pid` still answers signals. A zombie still does — the outer
    /// shell was killed with the tree and the grandchild is reaped by init.
    #[cfg(unix)]
    fn process_alive(pid: i32) -> bool {
        unsafe { libc::kill(pid, 0) == 0 }
    }

    /// A timed-out command returns what it had already printed plus the
    /// caller's advice: a bare "timed out" leaves the model with no data and
    /// no way forward, so it wraps the turn up there.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_timed_out_command_reports_its_partial_output_and_advice() {
        let started = std::time::Instant::now();
        let output = super::run_command_timed(
            "bash".to_string(),
            "printf 'partial-line\\n'; printf 'oops-line\\n' >&2; sleep 30".to_string(),
            None,
            6,
            None,
            super::Mounts::default(),
            "ADVICE-MARKER",
        )
        .await;

        assert!(output.is_error, "a timeout is an error result");
        assert!(
            output.text.contains("Command timed out after 6 seconds"),
            "unexpected output: {}",
            output.text
        );
        assert!(
            output.text.contains("partial-line"),
            "partial stdout missing: {}",
            output.text
        );
        assert!(
            output.text.contains("oops-line"),
            "partial stderr missing: {}",
            output.text
        );
        assert!(
            output.text.contains("ADVICE-MARKER"),
            "advice missing: {}",
            output.text
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "the timeout did not interrupt the command"
        );
    }

    /// The timeout kills the whole tree, not just the shell. Killing only the
    /// direct child leaves a grandchild writing to the workspace while the
    /// model has already been told the command failed.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_timeout_kills_the_whole_process_tree() {
        let output = super::run_command_timed(
            "bash".to_string(),
            "sleep 300 & printf 'grandchild-pid=%s\\n' $!; wait".to_string(),
            None,
            4,
            None,
            super::Mounts::default(),
            "",
        )
        .await;

        let pid: i32 = output
            .text
            .lines()
            .find_map(|line| line.trim().strip_prefix("grandchild-pid="))
            .and_then(|raw| raw.trim().parse().ok())
            .unwrap_or_else(|| panic!("no grandchild pid in output: {}", output.text));

        let mut alive = true;
        for _ in 0..20 {
            if !process_alive(pid) {
                alive = false;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        assert!(!alive, "the grandchild {pid} survived the timeout");
    }
}

