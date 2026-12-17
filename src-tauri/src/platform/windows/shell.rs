//! Windows shell conventions: PowerShell (`pwsh`, falling back to Windows
//! PowerShell) is the `run_shell` shell, UTF-8 output is forced explicitly, and
//! `.cmd`/`.bat` shims go through `cmd.exe`.

use std::path::{Path, PathBuf};

/// The shell every `run_shell` call uses on Windows.
pub(crate) const RUN_SHELL_TYPE: &str = "pwsh";
pub(crate) const RUN_SHELL_LANGUAGE: &str = "PowerShell (pwsh)";

/// The `bash`/`sh` command type on Windows runs through `cmd.exe` with the code
/// page switched to UTF-8.
pub(crate) fn posix_shell_command(code: &str) -> tokio::process::Command {
    let wrapped = format!("chcp 65001>nul & {code}");
    let mut cmd = tokio::process::Command::new("cmd.exe");
    cmd.args(["/D", "/S", "/C", &wrapped]);
    cmd
}

/// Force UTF-8 on the PowerShell console (input, output and pipeline).
pub(crate) fn wrap_powershell_script(code: &str) -> String {
    format!(
        "$utf8NoBom = New-Object System.Text.UTF8Encoding($false); \
[Console]::InputEncoding = $utf8NoBom; \
[Console]::OutputEncoding = $utf8NoBom; \
$OutputEncoding = $utf8NoBom; \
chcp 65001 > $null; \
{code}"
    )
}

fn shell_escape_powershell(s: &str) -> String {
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

/// A bare package-manager tool (an `.cmd` shim the shell must resolve) or a
/// `.cmd`/`.bat` script gets wrapped in PowerShell, which resolves PATH and
/// runs the shim; everything else starts directly.
pub(crate) fn stdio_wrapper(command: &str, args: &[String]) -> Option<tokio::process::Command> {
    let cmd_path = Path::new(command.trim());
    let file_stem = cmd_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(command.trim())
        .to_lowercase();
    let is_absolute = cmd_path.is_absolute() || command.contains('\\') || command.contains('/');

    let is_batch_script = cmd_path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.eq_ignore_ascii_case("cmd") || s.eq_ignore_ascii_case("bat"))
        .unwrap_or(false);

    // These are usually `.cmd` shims on Windows, needing the shell to resolve
    // PATH or to run at all.
    let is_shell_dependent_tool = matches!(
        file_stem.as_str(),
        "npx" | "npm" | "pnpm" | "yarn" | "uvx" | "ux" | "conda"
    );

    let needs_shell_wrap = (!is_absolute && is_shell_dependent_tool) || is_batch_script;
    if !needs_shell_wrap {
        return None;
    }

    let mut args_str = shell_escape_powershell(command);
    for arg in args {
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
    ]);
    Some(cmd)
}

/// The interpreter of a plugin's `shell` runtime on Windows: PowerShell 7+
/// (`pwsh`) when installed, else Windows PowerShell, running `-File`.
pub(crate) fn plugin_shell_interpreter(
    extra_dirs: &[PathBuf],
) -> Result<(String, Vec<String>), String> {
    ["pwsh", "powershell"]
        .iter()
        .find_map(|candidate| {
            crate::executable::resolve_executable_in(candidate, extra_dirs)
                .ok()
                .map(|program| {
                    (
                        program.display().to_string(),
                        ["-NoProfile", "-NonInteractive", "-File"]
                            .iter()
                            .map(|value| value.to_string())
                            .collect(),
                    )
                })
        })
        .ok_or_else(|| "PowerShell (pwsh) was not found on PATH".to_string())
}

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
        "python" => Ok((pick(&["python", "python3", "py"]), Vec::new(), "py")),
        "node" => Ok((pick(&["node", "nodejs"]), Vec::new(), "js")),
        "shell" => Ok((
            pick(&["powershell", "pwsh"]),
            [
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ]
            .iter()
            .map(|arg| arg.to_string())
            .collect(),
            "ps1",
        )),
        other => Err(format!(
            "unknown runtime '{other}'; use python | node | shell"
        )),
    }
}

/// PowerShell needs the call operator before a quoted program path.
pub(crate) fn shell_command_prefix() -> &'static str {
    "& "
}

fn quote_cmd_path(path: &Path) -> String {
    format!("\"{}\"", path.display().to_string().replace('"', "\"\""))
}

/// The non-PowerShell branch of a workspace-scoped shell script: `cd /d … &&`.
pub(crate) fn cd_prefixed_shell_code(start_dir: &Path, code: &str) -> String {
    format!("cd /d {} && {}", quote_cmd_path(start_dir), code)
}
