//! macOS shell conventions: the user's login shell (`$SHELL`, `/bin/zsh` when
//! unset), argument quoting and the interpreter tables of this build.

use std::path::{Path, PathBuf};
use std::process::Stdio;

/// The shell every `run_shell` call uses on macOS.
pub(crate) const RUN_SHELL_TYPE: &str = "bash";
pub(crate) const RUN_SHELL_LANGUAGE: &str = "bash";

/// The login shell the app launches commands through: `$SHELL`, or `/bin/zsh`
/// (macOS's default) when the variable is unset.
fn login_shell() -> String {
    std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string())
}

/// Init file a non-interactive `-l -c` invocation does not read, sourced
/// explicitly so `nvm` / Homebrew / `rustup` PATH additions apply.
fn source_rc(shell: &str) -> &'static str {
    match Path::new(shell)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("sh")
    {
        "zsh" => "[ -r ~/.zshrc ] && source ~/.zshrc; ",
        "bash" => "[ -r ~/.bashrc ] && source ~/.bashrc; ",
        _ => "",
    }
}

/// `$SHELL -l -c '<rc> <code>'`: a GUI app does not inherit the interactive
/// shell's PATH, so the login shell is the portable way to resolve `npx`,
/// `brew`, `uv`, ….
pub(crate) fn posix_shell_command(code: &str) -> tokio::process::Command {
    let shell = login_shell();
    let full_cmd = format!("{}{}", source_rc(&shell), code);
    let mut cmd = tokio::process::Command::new(&shell);
    cmd.args(["-l", "-c", &full_cmd]);
    cmd
}

/// macOS has no code page to switch: the script runs as written.
pub(crate) fn wrap_powershell_script(code: &str) -> String {
    code.to_string()
}

fn shell_quote_unix(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// A bare command names something the login shell must resolve; an absolute
/// path starts directly.
pub(crate) fn stdio_wrapper(command: &str, args: &[String]) -> Option<tokio::process::Command> {
    if command.starts_with('/') {
        return None;
    }
    let mut shell_cmd = command.to_string();
    for arg in args {
        shell_cmd.push(' ');
        shell_cmd.push_str(&shell_quote_unix(arg));
    }
    let shell = login_shell();
    let full_cmd = format!("{}{}", source_rc(&shell), shell_cmd);
    let mut cmd = tokio::process::Command::new(&shell);
    cmd.args(["-l", "-c", &full_cmd]);
    Some(cmd)
}

/// The pre-flight probe matching [`stdio_wrapper`]: can the login shell find
/// `cmd`?
pub(crate) fn command_exists_via_login_shell(cmd: &str) -> bool {
    let cmd = cmd.trim();
    if cmd.is_empty() || cmd.contains('/') {
        return false;
    }
    let shell = login_shell();
    let probe = format!("{}command -v -- {cmd} >/dev/null 2>&1", source_rc(&shell));
    std::process::Command::new(&shell)
        .args(["-l", "-c", &probe])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// The interpreter of a plugin's `shell` runtime on macOS: bash, else sh.
pub(crate) fn plugin_shell_interpreter(
    extra_dirs: &[PathBuf],
) -> Result<(String, Vec<String>), String> {
    ["bash", "sh"]
        .iter()
        .find_map(|candidate| {
            crate::executable::resolve_executable_in(candidate, extra_dirs)
                .ok()
                .map(|path| path.display().to_string())
        })
        .map(|program| (program, Vec::new()))
        .ok_or_else(|| "bash was not found on PATH".to_string())
}

/// First interpreter of `candidates` that exists on PATH. An inconclusive
/// probe returns the first candidate instead of failing: `tools/list` then
/// reports the real error with the spawn output.
fn pick(candidates: &[&str]) -> String {
    candidates
        .iter()
        .find(|candidate| crate::platform::command_exists(candidate))
        .or_else(|| candidates.first())
        .map(|candidate| (*candidate).to_string())
        .unwrap_or_default()
}

/// The interpreter for one `mcp_self` runtime as
/// `(command, leading_args, script_ext)`.
pub(crate) fn runtime_spec(runtime: &str) -> Result<(String, Vec<String>, &'static str), String> {
    match runtime {
        "python" => Ok((pick(&["python3", "python"]), Vec::new(), "py")),
        "node" => Ok((pick(&["node", "nodejs"]), Vec::new(), "js")),
        "shell" => Ok((pick(&["bash", "sh"]), Vec::new(), "sh")),
        other => Err(format!(
            "unknown runtime '{other}'; use python | node | shell"
        )),
    }
}

/// POSIX shells need no call operator before a quoted program path.
pub(crate) fn shell_command_prefix() -> &'static str {
    ""
}

fn quote_posix_literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

/// The `bash` branch of a workspace-scoped shell script: `cd '…'` then the
/// code.
pub(crate) fn cd_prefixed_shell_code(start_dir: &Path, code: &str) -> String {
    format!(
        "cd {}\n{}",
        quote_posix_literal(&start_dir.display().to_string()),
        code
    )
}
