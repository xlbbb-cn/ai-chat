//! Preparing the runtime a plugin needs on the machine it just landed on.
//!
//! A plugin folder travels well (a `.zip` package or a copied folder) but the
//! host does not: `runtime: python` needs an interpreter that resolves to
//! something other than the Windows Store stub,
//! and a plugin importing `yaml` needs that distribution inside *the*
//! environment its child runs with. [`prepare`] answers both, in the order the
//! spawn would hit them:
//!
//! 1. resolve the interpreter through `env::tool_path_dirs` — the same
//!    directories `plugins::instance` mounts, so "found" here means "found at
//!    spawn";
//! 2. install what the folder *declares* (`requirements.txt`, the
//!    `dependencies` block of `package.json`) into the mounted environment,
//!    through the same shell and mounts `run_shell` uses.
//!
//! Only declared dependencies are installed. A static import scan cannot tell
//! `yaml` (the PyYAML distribution) from a module of that name, so guessing
//! would install the wrong thing and then report success — the package
//! manifest's `requires` stays advisory, and a plugin that needs more says so
//! in its `requirements.txt`.
//!
//! Nothing here fails the copy: the folder is already in place and loads. A
//! `problem` means the plugin **cannot start yet**, and the report says which
//! command fixes it.

use super::{Plugin, PluginRuntime};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

/// Dependency files a plugin folder may declare.
pub const PYTHON_REQUIREMENTS: &str = "requirements.txt";
pub const NODE_PACKAGE: &str = "package.json";

/// Ceiling on one install command (a cold `npm install` is the slow one).
const INSTALL_TIMEOUT_SECS: u64 = 240;
/// How much of a failed command's output the report keeps.
const OUTPUT_TAIL_CHARS: usize = 1200;

/// What one preparation step found and did.
#[derive(Debug, Default, Clone, Serialize)]
pub struct RuntimeReport {
    /// One line per finding or command, in the order they were attempted.
    pub lines: Vec<String>,
    /// What still has to happen: the plugin is installed but cannot start.
    pub problems: Vec<String>,
}

impl RuntimeReport {
    pub fn is_ready(&self) -> bool {
        self.problems.is_empty()
    }

    fn line(&mut self, text: impl Into<String>) {
        self.lines.push(text.into());
    }

    fn problem(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.lines.push(format!("needs attention: {text}"));
        self.problems.push(text);
    }
}

/// Resolve (and, when `install` is set, install) everything the plugin folder
/// declares it needs.
///
/// `data_dir` is the app-data directory: the mounted environment and the
/// tool directories both come from it, so the check sees exactly what a spawn
/// will see.
pub async fn prepare(plugin: &Plugin, data_dir: &Path, install: bool) -> RuntimeReport {
    let mut report = RuntimeReport::default();
    let env_dirs = crate::env::tool_path_dirs(data_dir);
    let venv = crate::env::mounted_venv(data_dir);

    prepare_interpreter(plugin, &env_dirs, &mut report);
    prepare_python(plugin, &env_dirs, venv.as_deref(), install, &mut report).await;
    prepare_node(plugin, &env_dirs, install, &mut report).await;
    report
}

/// The interpreter the manifest asks for (`runtime`, or its own `command`).
fn prepare_interpreter(plugin: &Plugin, env_dirs: &[PathBuf], report: &mut RuntimeReport) {
    let command = plugin.manifest.command.trim();
    if !command.is_empty() {
        match crate::executable::resolve_executable_in(command, env_dirs) {
            Ok(path) => report.line(format!("runtime: `{command}` → {}", path.display())),
            Err(err) => report.problem(format!("`{command}`: {err}")),
        }
        return;
    }
    let runtime = plugin.manifest.resolved_runtime();
    if runtime == PluginRuntime::Exec {
        report.line("runtime: exec — the entry runs directly".to_string());
        return;
    }
    match runtime.interpreter(env_dirs) {
        Ok((program, flags)) => {
            let mut line = format!("runtime: {} → {program}", runtime.name());
            if !flags.is_empty() {
                line.push_str(&format!(" {}", flags.join(" ")));
            }
            report.line(line);
        }
        Err(err) => report.problem(err),
    }
}

async fn prepare_python(
    plugin: &Plugin,
    env_dirs: &[PathBuf],
    venv: Option<&Path>,
    install: bool,
    report: &mut RuntimeReport,
) {
    let file = plugin.dir.join(PYTHON_REQUIREMENTS);
    if !file.is_file() {
        return;
    }
    let count = declared_requirements(&file);
    if count == 0 {
        report.line(format!("python deps: `{PYTHON_REQUIREMENTS}` declares nothing"));
        return;
    }
    let Some(venv) = venv else {
        report.problem(format!(
            "python deps: `{PYTHON_REQUIREMENTS}` declares {count} package(s) but no Python \
             environment is mounted — read `.data/manuals/setup-env.md` first, then \
             `uv pip install -r {}`",
            file.display()
        ));
        return;
    };
    let python = crate::env::venv_interpreter(venv);
    let target = python.display().to_string();
    let requirements = file.display().to_string();
    let uv = crate::executable::resolve_executable_in("uv", env_dirs)
        .ok()
        .map(|path| path.display().to_string());
    let pip = crate::env::venv_bin_dir(venv).join(crate::platform::exe_name("pip"));
    let (program, args) = match uv {
        Some(uv) => (
            uv,
            vec![
                "pip".to_string(),
                "install".to_string(),
                "--python".to_string(),
                target.clone(),
                "-r".to_string(),
                requirements.clone(),
            ],
        ),
        None if pip.is_file() => (
            target.clone(),
            vec![
                "-m".to_string(),
                "pip".to_string(),
                "install".to_string(),
                "-r".to_string(),
                requirements.clone(),
            ],
        ),
        None => {
            report.problem(format!(
                "python deps: neither `uv` nor the venv's `pip` was found — install \
                 {count} package(s) from `{PYTHON_REQUIREMENTS}` by hand, e.g. \
                 `{target} -m pip install -r {requirements}`"
            ));
            return;
        }
    };
    let Ok(line) = shell_line(&program, &args) else {
        report.problem(format!(
            "python deps: the path carries a double quote — install {count} package(s) from \
             `{PYTHON_REQUIREMENTS}` by hand"
        ));
        return;
    };
    if !install {
        report.line(format!(
            "python deps: {count} package(s) in `{PYTHON_REQUIREMENTS}` — would run: {line}"
        ));
        return;
    }
    match run(&line, &plugin.dir, env_dirs, Some(venv)).await {
        Ok(()) => report.line(format!(
            "python deps: {count} package(s) installed into the mounted environment ({line})"
        )),
        Err(err) => report.problem(format!(
            "python deps: `{line}` failed: {err} — run it yourself once the cause is fixed"
        )),
    }
}

async fn prepare_node(
    plugin: &Plugin,
    env_dirs: &[PathBuf],
    install: bool,
    report: &mut RuntimeReport,
) {
    let file = plugin.dir.join(NODE_PACKAGE);
    if !file.is_file() {
        return;
    }
    let declared = declared_packages(&file);
    if declared == 0 {
        report.line(format!("node deps: `{NODE_PACKAGE}` declares no `dependencies`"));
        return;
    }
    if plugin.dir.join("node_modules").is_dir() {
        report.line(format!(
            "node deps: {declared} dependency(ies), `node_modules` already present"
        ));
        return;
    }
    let npm = match crate::executable::resolve_executable_in("npm", env_dirs) {
        Ok(path) => path.display().to_string(),
        Err(err) => {
            report.problem(format!(
                "node deps: `{NODE_PACKAGE}` declares {declared} dependency(ies) but npm is \
                 unusable ({err}) — install Node.js, then `npm install --omit=dev` in the \
                 plugin folder"
            ));
            return;
        }
    };
    let args: Vec<String> = ["install", "--omit=dev", "--no-audit", "--no-fund"]
        .iter()
        .map(|value| value.to_string())
        .collect();
    let Ok(line) = shell_line(&npm, &args) else {
        report.problem(format!(
            "node deps: the npm path carries a double quote — run `npm install --omit=dev` in {}",
            plugin.dir.display()
        ));
        return;
    };
    if !install {
        report.line(format!(
            "node deps: {declared} dependency(ies) — would run in the plugin folder: {line}"
        ));
        return;
    }
    match run(&line, &plugin.dir, env_dirs, None).await {
        Ok(()) => report.line(format!(
            "node deps: {declared} dependency(ies) installed ({line} in the plugin folder)"
        )),
        Err(err) => report.problem(format!(
            "node deps: `{line}` failed in {}: {err}",
            plugin.dir.display()
        )),
    }
}

/// Run one install command through the shell of this build, with the mounts
/// `run_shell` uses (`env_dirs` on `PATH`, the venv when one applies).
async fn run(
    line: &str,
    cwd: &Path,
    env_dirs: &[PathBuf],
    venv: Option<&Path>,
) -> Result<(), String> {
    let mounts = crate::tools::process::Mounts {
        scripts: None,
        env_dirs,
        venv,
    };
    let result = crate::tools::process::run_command_timed(
        crate::tools::RUN_SHELL_TYPE.to_string(),
        line.to_string(),
        Some(cwd.to_path_buf()),
        INSTALL_TIMEOUT_SECS,
        None,
        mounts,
        "The install command did not finish in time; the output tail above shows how far it \
got.",
    )
    .await;
    if result.is_error {
        return Err(tail(&result.text));
    }
    Ok(())
}

/// One command line for [`crate::tools::RUN_SHELL_TYPE`].
///
/// Every value is quoted because a workspace or app-data path routinely holds
/// a space. PowerShell needs the call operator in front of a quoted program
/// path; a path that itself carries a double quote is refused instead of
/// hand-escaped, so the caller prints the manual command rather than running
/// something it cannot express.
fn shell_line(program: &str, args: &[String]) -> Result<String, String> {
    let values: Vec<&str> = std::iter::once(program)
        .chain(args.iter().map(String::as_str))
        .collect();
    if values.iter().any(|value| value.contains('"')) {
        return Err("a path or argument carries a double quote".to_string());
    }
    let mut line = String::new();
    // `& ` on Windows, where `RUN_SHELL_TYPE` is `pwsh` and `&` starts a
    // quoted command; nothing on Unix.
    line.push_str(crate::platform::shell_command_prefix());
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            line.push(' ');
        }
        line.push('"');
        line.push_str(value);
        line.push('"');
    }
    Ok(line)
}

fn tail(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return "(no output)".to_string();
    }
    let count = trimmed.chars().count();
    if count <= OUTPUT_TAIL_CHARS {
        return trimmed.to_string();
    }
    let skipped = count - OUTPUT_TAIL_CHARS;
    let rest: String = trimmed.chars().skip(skipped).collect();
    format!("…({skipped} chars clipped) {rest}")
}

/// Non-empty, non-comment lines in a `requirements.txt`.
fn declared_requirements(file: &Path) -> usize {
    let Ok(text) = fs::read_to_string(file) else {
        return 0;
    };
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .count()
}

/// Entries under `dependencies` in a `package.json` (`devDependencies` are not
/// installed: the command runs with `--omit=dev`).
fn declared_packages(file: &Path) -> usize {
    let Ok(text) = fs::read_to_string(file) else {
        return 0;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return 0;
    };
    value
        .get("dependencies")
        .and_then(|deps| deps.as_object())
        .map(|deps| deps.len())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::PluginManifest;
    use serde_json::json;

    fn folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rabbit-plugin-runtime-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn plugin(dir: &Path, entry: &str, runtime: PluginRuntime) -> Plugin {
        Plugin {
            workspace: dir.to_path_buf(),
            dir: dir.to_path_buf(),
            manifest: PluginManifest {
                id: "demo".to_string(),
                entry: entry.to_string(),
                runtime,
                ..PluginManifest::default()
            },
        }
    }

    #[test]
    fn dependency_files_are_counted_without_running_anything() {
        let dir = folder("counts");
        fs::write(dir.join(PYTHON_REQUIREMENTS), "# comment\npyyaml\n\n python-docx \n").unwrap();
        fs::write(
            dir.join(NODE_PACKAGE),
            json!({ "dependencies": { "pdf-parse": "^1" }, "devDependencies": { "x": "^1" } })
                .to_string(),
        )
        .unwrap();
        assert_eq!(declared_requirements(&dir.join(PYTHON_REQUIREMENTS)), 2);
        assert_eq!(declared_packages(&dir.join(NODE_PACKAGE)), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn shell_line_quotes_every_value_and_refuses_a_quote() {
        let line = shell_line("C:\\a b\\uv.exe", &["pip".to_string()]).unwrap();
        assert!(line.contains("\"C:\\a b\\uv.exe\""), "{line}");
        assert!(line.contains("\"pip\""), "{line}");
        assert!(shell_line("C:\\a\\b\"c.exe", &[]).is_err());
    }

    /// `install: false` is the reporting path: it must describe the plan and
    /// never spawn a process (this test runs without an app, a venv or a net).
    #[tokio::test]
    async fn a_dry_run_reports_the_plan() {
        let dir = folder("dry");
        fs::write(dir.join("main.py"), "import yaml\n").unwrap();
        fs::write(dir.join(PYTHON_REQUIREMENTS), "pyyaml\n").unwrap();
        let data = folder("dry-data");
        let plugin = plugin(&dir, "main.py", PluginRuntime::Auto);

        let report = prepare(&plugin, &data, false).await;
        let text = report.lines.join("\n");
        assert!(text.contains("runtime: python"), "{text}");
        // No environment under the app-data root, so the packages cannot land.
        assert!(text.contains("no Python environment is mounted"), "{text}");
        assert!(!report.is_ready());
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn an_exec_entry_is_not_a_missing_interpreter() {
        let dir = folder("exec");
        let plugin = plugin(&dir, "server", PluginRuntime::Exec);
        let mut report = RuntimeReport::default();
        prepare_interpreter(&plugin, &[], &mut report);
        assert!(report.is_ready(), "{:?}", report.problems);
        assert!(report.lines[0].contains("exec"), "{:?}", report.lines);
        let _ = fs::remove_dir_all(&dir);
    }

    /// The wire shape the plugin manager reads after a zip import: two plain
    /// arrays, no derived fields.
    #[test]
    fn runtime_report_serializes_lines_and_problems() {
        let mut report = RuntimeReport::default();
        report.line("runtime: python → C:\\env\\python.exe");
        report.problem("python deps: `requirements.txt` declares 1 package(s)");
        let value = serde_json::to_value(&report).unwrap();
        assert_eq!(value["lines"].as_array().unwrap().len(), 2);
        assert_eq!(
            value["problems"].as_array().unwrap()[0],
            "python deps: `requirements.txt` declares 1 package(s)"
        );
    }
}