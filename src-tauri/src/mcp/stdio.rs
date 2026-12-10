use std::collections::{HashMap, VecDeque};
use std::path::Path;
use tokio::io::AsyncBufReadExt;
use super::types::*;
use crate::process_guard;
use crate::AppState;

// ─── Stdio process pool ───────────────────────────────────────────────────────

/// A live stdio MCP child process with its stdin/stdout handles.
/// Stored in `AppState.mcp_children` and shared across LLM turns.
pub struct StdioProcessHandle {
    pub child: tokio::process::Child,
    pub stdin: tokio::process::ChildStdin,
    pub stdout_reader: tokio::io::BufReader<tokio::process::ChildStdout>,
    pub next_id: u64,
    /// Removes the pid from the app-exit registry when the handle drops.
    pub tracked: crate::process_guard::TrackedProcess,
}

/// Private stdio pool for one owner: an `llm` sub-agent task or a chat
/// [`crate::turn::LlmTurn`] base.
///
/// The panel's warmup processes live in `AppState.mcp_children`; a turn or
/// task must never share those — each owns its own server processes and kills
/// them when it ends (success, error, max iterations or Stop). `Drop` is the
/// safety net for unwinding paths.
pub struct McpSession {
    pub(crate) children: HashMap<String, StdioProcessHandle>,
}

/// Historical name: the pool was first built for sub-agent tasks.
pub type AgentMcpSession = McpSession;

impl Default for McpSession {
    fn default() -> Self {
        Self {
            children: HashMap::new(),
        }
    }
}

impl McpSession {
    pub fn new() -> Self {
        Self::default()
    }

    /// Stop every process still running for this owner.
    pub fn shutdown(&mut self, state: &AppState) {
        let children = std::mem::take(&mut self.children);
        for (server_id, handle) in children {
            kill_stdio_handle(handle);
            append_mcp_log(
                state,
                &server_id,
                McpLogLevel::Info,
                "Private stdio process stopped (turn/task ended)".to_string(),
            );
        }
    }
}

impl Drop for McpSession {
    fn drop(&mut self) {
        for (_, handle) in self.children.drain() {
            kill_stdio_handle(handle);
        }
    }
}

/// Kill a process tree, but only when the child is still running: `try_wait`
/// reaps an already-exited child first, so a recycled pid can never be killed.
pub(super) fn kill_stdio_handle(mut handle: StdioProcessHandle) {
    let alive = handle
        .child
        .try_wait()
        .map(|status| status.is_none())
        .unwrap_or(true);
    if alive {
        process_guard::kill_process_tree(handle.tracked.pid());
        let _ = handle.child.start_kill();
    }
}

pub(super) fn owner_prefix(owner: Option<&str>) -> String {
    owner
        .map(|value| format!("[{value}] "))
        .unwrap_or_default()
}

/// Start a stdio MCP process for the main agent: validate → spawn →
/// initialize handshake → store in the shared pool.
pub async fn start_stdio_process(
    state: &AppState,
    server: &McpServer,
) -> Result<(), String> {
    let handle = spawn_stdio_process(state, server, None).await?;
    state
        .mcp_children
        .lock()
        .await
        .insert(server.id.clone(), handle);
    Ok(())
}

/// Spawn and initialize one stdio process, without deciding which pool it
/// belongs to. `owner` is only a log prefix (e.g. `agent:reviewer`).
pub(super) async fn spawn_stdio_process(
    state: &AppState,
    server: &McpServer,
    owner: Option<&str>,
) -> Result<StdioProcessHandle, String> {
    let id = server.id.clone();
    let name = server.name.clone();
    let logs = state.mcp_logs.clone();
    let prefix = owner_prefix(owner);
    // Children must start in the active workspace, never in the app's own
    // launch directory (see `build_stdio_cmd`).
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();

    // Pre-flight validation: check command exists BEFORE spawning
    if !super::command_exists(&server.command) {
        let msg = format!(
            "Command not found in PATH: {}. Make sure it is installed.",
            server.command
        );
        append_mcp_log(state, &id, McpLogLevel::Error, format!("{prefix}{msg}"));
        return Err(msg);
    }

    append_mcp_log(
        state,
        &id,
        McpLogLevel::Info,
        format!(
            "{prefix}Starting stdio process: {} {}",
            server.command,
            server.args.join(" ")
        ),
    );

    let (mut child, stdin_handle, stdout_reader, tracked) =
        stdio_init(server, &workspace_dir, |stderr| {
            spawn_stderr_drain(logs, id.clone(), name.clone(), prefix.clone(), stderr);
        })
        .await?;

    // Move the owned handles into the handle struct.
    child.stdin = None;
    child.stdout = None;

    let handle = StdioProcessHandle {
        child,
        stdin: stdin_handle,
        stdout_reader,
        next_id: 2, // id 1 was used by initialize
        tracked,
    };

    append_mcp_log(
        state,
        &id,
        McpLogLevel::Info,
        format!("{prefix}Stdio process started and initialized"),
    );

    Ok(handle)
}

/// Kill a running stdio process and remove it from the pool.
pub async fn stop_stdio_process(state: &AppState, server_id: &str) {
    let mut pool = state.mcp_children.lock().await;
    if let Some(handle) = pool.remove(server_id) {
        // Kill the whole tree, not just the shim (`npx`/`uvx`/`node` spawn
        // grandchildren). Dropping the handle unregisters the pid.
        kill_stdio_handle(handle);
        append_mcp_log(
            state,
            server_id,
            McpLogLevel::Info,
            "Stdio process stopped".to_string(),
        );
    }
}

/// Check whether a stdio process is still alive (hasn't exited).
pub(super) fn is_process_alive(handle: &mut StdioProcessHandle) -> bool {
    handle
        .child
        .try_wait()
        .map(|status| status.is_none())
        .unwrap_or(true)
}

/// Ensure the main agent's stdio process is running for the given server.
pub async fn ensure_stdio_process(state: &AppState, server: &McpServer) -> bool {
    let mut pool = state.mcp_children.lock().await;
    ensure_stdio_process_in(state, &mut pool, server, None).await
}

/// Ensure a process exists in `pool`, restarting it if it had exited.
/// Returns true if a process was (re)started.
pub(super) async fn ensure_stdio_process_in(
    state: &AppState,
    pool: &mut HashMap<String, StdioProcessHandle>,
    server: &McpServer,
    owner: Option<&str>,
) -> bool {
    let prefix = owner_prefix(owner);
    if let Some(handle) = pool.get_mut(&server.id) {
        if is_process_alive(handle) {
            return false; // Already running
        }
        // Dead process — remove (unregisters its pid) and restart.
        pool.remove(&server.id);
        append_mcp_log(
            state,
            &server.id,
            McpLogLevel::Warn,
            format!("{prefix}Previous process had exited; restarting"),
        );
    }

    // Start fresh
    match spawn_stdio_process(state, server, owner).await {
        Ok(handle) => {
            pool.insert(server.id.clone(), handle);
            true
        }
        Err(e) => {
            append_mcp_log(
                state,
                &server.id,
                McpLogLevel::Error,
                format!("{prefix}Failed to start process: {e}"),
            );
            false
        }
    }
}

/// Send a JSON-RPC request on the main agent's persistent stdio process.
pub async fn stdio_request_persistent(
    state: &AppState,
    server_id: &str,
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let mut pool = state.mcp_children.lock().await;
    stdio_request_in(&mut pool, server_id, method, params).await
}

/// Send a JSON-RPC request through the handle in `pool`.
pub(super) async fn stdio_request_in(
    pool: &mut HashMap<String, StdioProcessHandle>,
    server_id: &str,
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let handle = pool
        .get_mut(server_id)
        .ok_or_else(|| "Process not running".to_string())?;
    stdio_request(
        handle,
        method,
        params,
        std::time::Duration::from_secs(STDIO_REQUEST_TIMEOUT_SECS),
    )
    .await
}

/// Send a JSON-RPC request on an existing stdio process and wait for the
/// matching response. Requires exclusive access to the handle.
pub(super) async fn stdio_request(
    handle: &mut StdioProcessHandle,
    method: &str,
    params: serde_json::Value,
    timeout: std::time::Duration,
) -> Result<serde_json::Value, String> {
    let id = handle.next_id;
    handle.next_id += 1;

    let req = serde_json::json!({
        "jsonrpc": "2.0",
        "method": method,
        "params": params,
        "id": id,
    });
    stdio_write_json(&mut handle.stdin, &req).await?;
    stdio_read_response(&mut handle.stdout_reader, id, timeout).await
}


// ─── LLM integration helpers ──────────────────────────────────────────────────

/// Sanitize a string so it can be used as part of an OpenAI function name.
/// Allowed chars: ASCII letters, digits, underscores — `is_alphanumeric` would
/// keep CJK and the provider rejects the whole payload for it.
pub fn sanitize_fn_name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Build the command for a stdio MCP server, rooted at the active workspace.
///
/// MCP servers are workspace-scoped: a child started from the app's launch
/// directory would resolve relative paths (and report them to the model)
/// against the wrong tree, so `current_dir` is always the workspace.
/// `current_dir` alone leaves the inherited `PWD` stale — CLIs that derive
/// their project root from `PWD` would still see the old directory — so the
/// two are kept in sync (same rule as `agents/cli.rs`).
pub(super) fn build_stdio_cmd(
    server: &McpServer,
    pipe_stderr: bool,
    workspace_dir: &Path,
) -> tokio::process::Command {
    let mut cmd = build_stdio_cmd_inner(server, pipe_stderr);
    cmd.current_dir(workspace_dir);
    cmd.env("PWD", workspace_dir);
    #[cfg(unix)]
    {
        // Own process group, so app exit / stop can kill the whole tree.
        cmd.process_group(0);
    }
    cmd
}

/// Build a `tokio::process::Command` for a stdio MCP server.
///
/// On Windows, Tauri apps may not inherit the full system PATH, making
/// commands like `npx` or `uvx` fail with "program not found".
/// The fix is to route through `cmd.exe /C` so the shell resolves PATH.
/// On Unix, we wrap through a shell for the same reason.  We detect the
/// user's login shell (`$SHELL`) and run with `-l -c` so that shell init
/// files (`.profile`, `.bashrc`, `.zshrc`, etc.) are sourced, picking up
/// PATH modifications from nvm, Homebrew, rustup, pyenv, etc.  GUI apps
/// (or any non-terminal-launched process) don't inherit the full PATH of
/// an interactive shell, so wrapping through a login shell is the only
/// portable way to make commands like `npx` work.
///
/// `pipe_stderr` controls whether stderr is captured. Diagnostic paths
/// (test, stdio_init used by the LLM) pipe stderr so it can be drained
/// asynchronously and surfaced in the server's log buffer. Callers that
/// don't read stderr (i.e. would block on a noisy server) should pass
/// `false` and let stderr go to `/dev/null`.
pub(super) fn build_stdio_cmd_inner(server: &McpServer, pipe_stderr: bool) -> tokio::process::Command {

    use std::process::Stdio;

    



    let stderr_cfg = if pipe_stderr {
        Stdio::piped()
    } else {
        Stdio::null()
    };

    #[cfg(windows)]
    {
        use std::path::Path;
        // 提取文件名，例如 "python.exe" -> "python"
        let cmd_path = Path::new(server.command.trim());
        let file_stem = cmd_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(server.command.trim())
            .to_lowercase();
        let is_absolute =
            cmd_path.is_absolute() || server.command.contains('\\') || server.command.contains('/');

        // 判断是否是脚本命令（通常需要 Shell 才能运行）
        let is_batch_script = cmd_path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.eq_ignore_ascii_case("cmd") || s.eq_ignore_ascii_case("bat"))
            .unwrap_or(false);

        // 这些通常是 .cmd 封装（在 Windows 上），需要 Shell 帮忙解析 PATH 或执行
        let is_shell_dependent_tool = matches!(
            file_stem.as_str(),
            "npx" | "npm" | "pnpm" | "yarn" | "uvx" | "ux" | "conda"
        );

        let needs_shell_wrap = (!is_absolute && is_shell_dependent_tool) || is_batch_script;

        if needs_shell_wrap {
            // ==========================================
            // 进入 PowerShell 包装逻辑 (保留你原本的代码)
            // ==========================================
            let mut args_str = shell_escape_powershell(&server.command);
            for arg in &server.args {
                args_str.push(' ');
                args_str.push_str(&shell_escape_powershell(arg));
            }
            let wrapped = format!(
                "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; [Console]::InputEncoding = [System.Text.Encoding]::UTF8; & {args_str}"
            );
            let mut cmd = tokio::process::Command::new("powershell.exe");
            cmd.args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                &wrapped,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr_cfg);
            for (k, v) in &server.env {
                cmd.env(k, v);
            }
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
            return cmd;
        }
    }

    #[cfg(unix)]
    {
        let is_absolute = server.command.starts_with('/');
        if !is_absolute {
            let mut shell_cmd = server.command.clone();
            for arg in &server.args {
                shell_cmd.push(' ');
                shell_cmd.push_str(&shell_quote_unix(arg));
            }

            // Use the user's login shell (`$SHELL`) with `-l -c` so that
            // shell init files (`.profile`, `.bashrc`, `.zshrc`) are
            // sourced.  GUI apps don't inherit the full PATH from the
            // interactive shell, so wrapping through a login shell is the
            // only portable way to make commands like `npx` work.
            // `.zshrc` / `.bashrc` are normally NOT sourced by login
            // shells (only interactive ones), so we also source them
            // explicitly when the shell is zsh or bash.
            let shell = std::env::var("SHELL").unwrap_or_else(|_| {
                #[cfg(target_os = "macos")]
                {
                    "/bin/zsh".to_string()
                }
                #[cfg(not(target_os = "macos"))]
                {
                    "/bin/sh".to_string()
                }
            });
            let shell_name = std::path::Path::new(&shell)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("sh");
            let source_rc = match shell_name {
                "zsh" => "[ -r ~/.zshrc ] && source ~/.zshrc; ",
                "bash" => "[ -r ~/.bashrc ] && source ~/.bashrc; ",
                _ => "",
            };
            let full_cmd = format!("{}{}", source_rc, shell_cmd);
            let mut cmd = tokio::process::Command::new(&shell);
            cmd.args(["-l", "-c", &full_cmd])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(stderr_cfg);
            for (k, v) in &server.env {
                cmd.env(k, v);
            }
            return cmd;
        }
    }

    let mut cmd = tokio::process::Command::new(&server.command);
    cmd.args(&server.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(stderr_cfg);
    for (k, v) in &server.env {
        cmd.env(k, v);
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Spawn a background task that drains `stderr` from a child process and
/// appends each line to the server's diagnostic log. Returns immediately.
/// Exits naturally when the child closes stderr (typically on process exit).
pub(super) fn spawn_stderr_drain<R: tokio::io::AsyncRead + Unpin + Send + 'static>(
    state: std::sync::Arc<std::sync::Mutex<HashMap<String, VecDeque<McpLogEntry>>>>,
    id: String,
    name: String,
    prefix: String,
    stderr: R,
) {
    use tokio::io::BufReader;
    tokio::spawn(async move {
        let mut reader = BufReader::new(stderr);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let trimmed = line.trim_end();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let mut map = crate::util::lock_recover(&state);
                    let buf = map
                        .entry(id.clone())
                        .or_insert_with(|| VecDeque::with_capacity(MAX_MCP_LOG_ENTRIES));
                    if buf.len() >= MAX_MCP_LOG_ENTRIES {
                        buf.pop_front();
                    }
                    buf.push_back(McpLogEntry {
                        ts: crate::util::now_ms_u64(),
                        level: McpLogLevel::Warn,
                        message: format!("{prefix}[{name} stderr] {trimmed}"),
                    });
                }
            }
        }
    });
}

#[cfg(windows)]
pub(super) fn shell_escape_powershell(s: &str) -> String {
    if s.is_empty() {
        return "''".to_string();
    }
    let needs_quotes = s.contains(' ')
        || s.contains('"')
        || s.contains('\t')
        || s.contains('&')
        || s.contains('|')
        || s.contains(';')
        || s.contains('>')
        || s.contains('<')
        || s.contains('$')
        || s.contains('`')
        || s.contains('(')
        || s.contains(')');
    if needs_quotes {
        let escaped = s.replace('\'', "''");
        format!("'{}'", escaped)
    } else {
        s.to_string()
    }
}

#[cfg(unix)]
pub(super) fn shell_quote_unix(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}


/// Kill-on-drop owner for the isolated process, so cancellation or a timeout
/// cannot leave a server child behind (dropping the future skips the normal
/// cleanup path).
pub(super) struct IsolatedStdio {
    pub(super) handle: Option<StdioProcessHandle>,
}

impl Drop for IsolatedStdio {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            kill_stdio_handle(handle);
        }
    }
}

// ── stdio JSON-RPC helpers ──────────────────────────────────────────────────

pub(super) async fn stdio_write_json(
    stdin: &mut tokio::process::ChildStdin,
    value: &serde_json::Value,
) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    let line = format!("{}\n", value);
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|e| format!("stdin write: {e}"))
}

/// Timeout for a single JSON-RPC round trip on the shared stdio pool. A
/// background task does not use this pool (see `invoke_mcp_tool_isolated`), so
/// this stays short: a stuck server must not block the chat.
pub(super) const STDIO_REQUEST_TIMEOUT_SECS: u64 = 10;

/// Read lines from stdout until we get a JSON object whose `id` matches `expected_id`.
/// Notifications (messages without an `id` field, or with `method`) are skipped.
pub(super) async fn stdio_read_response(
    reader: &mut tokio::io::BufReader<tokio::process::ChildStdout>,
    expected_id: u64,
    timeout: std::time::Duration,
) -> Result<serde_json::Value, String> {
    use tokio::time::timeout as with_timeout;

    with_timeout(timeout, async {
        let mut line = String::new();
        loop {
            line.clear();
            reader
                .read_line(&mut line)
                .await
                .map_err(|e| format!("stdout read: {e}"))?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(parsed) = serde_json::from_str::<serde_json::Value>(trimmed) else {
                continue;
            };
            // Skip notifications (they have "method" but no matching id)
            if parsed.get("method").is_some() {
                continue;
            }
            if parsed["id"].as_u64() == Some(expected_id) {
                return Ok(parsed);
            }
        }
    })
    .await
    .map_err(|_| "MCP stdio timeout".to_string())?
}

/// Spawn an MCP stdio process and run `initialize` + `notifications/initialized`.
/// Returns (child, stdin, stdout_reader) ready for further RPC calls.
///
/// `on_stderr` is invoked once the child is spawned so the caller can move
/// `stderr` into a background drainer (logging each line to the per-server
/// diagnostic buffer). Pass `|_| {}` if you don't want stderr captured.
pub(super) async fn stdio_init(
    server: &McpServer,
    workspace_dir: &Path,
    on_stderr: impl FnOnce(tokio::process::ChildStderr) + Send,
) -> Result<
    (
        tokio::process::Child,
        tokio::process::ChildStdin,
        tokio::io::BufReader<tokio::process::ChildStdout>,
        process_guard::TrackedProcess,
    ),
    String,
> {
    let mut cmd = build_stdio_cmd(server, true, workspace_dir);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start process: {e}"))?;
    let tracked = process_guard::track_child(&child, format!("mcp stdio '{}'", server.name));

    if let Some(stderr) = child.stderr.take() {
        on_stderr(stderr);
    }
    let mut stdin = match child.stdin.take() {
        Some(stdin) => stdin,
        None => {
            process_guard::kill_process_tree(tracked.pid());
            return Err("no stdin".to_string());
        }
    };
    let stdout = match child.stdout.take() {
        Some(stdout) => stdout,
        None => {
            process_guard::kill_process_tree(tracked.pid());
            return Err("no stdout".to_string());
        }
    };
    let mut reader = tokio::io::BufReader::new(stdout);

    let handshake: Result<(), String> = async {
        // initialize
        let init_req = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": { "name": "rabbit-chat-studio", "version": "0.1.0" }
            },
            "id": 1
        });
        stdio_write_json(&mut stdin, &init_req).await?;
        stdio_read_response(
            &mut reader,
            1,
            std::time::Duration::from_secs(STDIO_REQUEST_TIMEOUT_SECS),
        )
        .await?;

        // send initialized notification (no response expected)
        let notif = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized",
            "params": {}
        });
        stdio_write_json(&mut stdin, &notif).await?;
        Ok(())
    }
    .await;

    if let Err(err) = handshake {
        // A process that never completed the handshake must not linger.
        process_guard::kill_process_tree(tracked.pid());
        return Err(err);
    }

    Ok((child, stdin, reader, tracked))
}
