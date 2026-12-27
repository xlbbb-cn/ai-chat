//! Deterministic deployment of the shared `APP_RUN_ENV` Python runtime for
//! local voice features (SenseVoice ASR via `sherpa-onnx` and MOSS-TTS-Nano
//! ONNX inference via `onnxruntime`).
//!
//! Both features share the same venv the agent shells mount (`env/py313`,
//! resolved through `env::mounted_venv` / `ready.json`) but run in separate
//! child processes. This module prepares that environment *without* needing a
//! model turn: it locates (or fetches from PyPI) `uv`, creates the 3.13 venv
//! when missing, merges `ready.json` in place (never clobbering other keys the
//! agent wrote), installs `sherpa-onnx==2.0.4 onnxruntime numpy sentencepiece`
//! through `uv pip install` (a uv venv seeds no `pip`), and publishes the
//! environment variables.

use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};
use tauri::AppHandle;

use crate::env;
use crate::events::{self, SpeechEnvProgress};

/// Packages installed into the shared Python 3.13 venv.
const VOICE_PACKAGES: &[&str] = &[
    "sherpa-onnx==2.0.4",
    "onnxruntime",
    "numpy",
    "sentencepiece",
];
const TUNA_INDEX: &str = "https://pypi.tuna.tsinghua.edu.cn/simple";
/// Process-local cache of the interpreter that passed the import check.
static READY_PYTHON: Mutex<Option<PathBuf>> = Mutex::new(None);

fn emit_progress(app: &AppHandle, stage: &str, percent: u8, message: &str) {
    events::emit(
        app,
        events::SPEECH_ENV_PROGRESS,
        SpeechEnvProgress {
            stage: stage.to_string(),
            percent,
            message: message.to_string(),
        },
    );
}

/// Whether a venv interpreter is already mounted for this install (cheap,
/// non-spawning check for `status` endpoints).
pub(crate) fn venv_ready(app: &AppHandle) -> bool {
    let Some(data_dir) = env::data_dir_from_app(app) else {
        return false;
    };
    env::mounted_venv(&data_dir)
        .map(|venv| env::venv_interpreter(&venv).is_file())
        .unwrap_or(false)
}

/// Ensure the shared Python environment exists and has all voice packages.
/// Concurrent callers are serialized by an async mutex so only one of them
/// ever runs `uv venv` / `uv pip install`.
pub(crate) async fn ensure_voice_python(app: AppHandle) -> Result<PathBuf, String> {
    if let Some(cached) = crate::util::lock_recover(&READY_PYTHON).clone() {
        if cached.is_file() {
            return Ok(cached);
        }
    }

    static ASYNC_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    let _guard = ASYNC_LOCK
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await;
    if let Some(cached) = crate::util::lock_recover(&READY_PYTHON).clone() {
        if cached.is_file() {
            return Ok(cached);
        }
    }

    let data_dir = env::data_dir_from_app(&app)
        .ok_or_else(|| "无法定位应用数据目录".to_string())?;
    match ensure_inner(&app, &data_dir).await {
        Ok(python) => {
            *crate::util::lock_recover(&READY_PYTHON) = Some(python.clone());
            emit_progress(&app, "ready", 100, "本地语音 Python 环境已就绪");
            Ok(python)
        }
        Err(err) => {
            emit_progress(&app, "error", 0, &err);
            Err(err)
        }
    }
}

async fn ensure_inner(app: &AppHandle, data_dir: &Path) -> Result<PathBuf, String> {
    let env_root = env::root(data_dir);
    tokio::fs::create_dir_all(&env_root)
        .await
        .map_err(|e| format!("创建环境目录失败: {e}"))?;

    let mut interpreter = env::mounted_venv(data_dir)
        .map(|venv| env::venv_interpreter(&venv))
        .filter(|p| p.is_file());

    let mut uv_path = find_uv(data_dir, &env_root);
    if uv_path.is_none() {
        emit_progress(app, "venv", 5, "正在准备 uv 包管理器…");
        uv_path = Some(bootstrap_uv(app, &env_root).await?);
    }
    let uv = uv_path.unwrap();

    if interpreter.is_none() {
        emit_progress(app, "venv", 12, "正在安装 Python 3.13 运行环境（首次约 1 分钟）…");
        let venv_str = env::venv_dir(&env_root).to_string_lossy().into_owned();
        let py_install = run_tool(&uv, &["python", "install", "3.13"], Duration::from_secs(600)).await;
        if let Err(err) = py_install {
            // Fall back to an already-installed system Python 3.13 when GitHub
            // is unreachable for uv's standalone CPython archive.
            if let Some(system_py) = find_system_python313().await {
                let sys_str = system_py.to_string_lossy().into_owned();
                run_tool(
                    &uv,
                    &["venv", "--python", &sys_str, &venv_str],
                    Duration::from_secs(120),
                )
                .await
                .map_err(|e| format!("{err}；回退系统 Python 建环境也失败: {e}"))?;
            } else {
                return Err(err);
            }
        } else {
            run_tool(
                &uv,
                &["venv", "--python", "3.13", &venv_str],
                Duration::from_secs(180),
            )
            .await?;
        }
        interpreter = Some(env::venv_python(&env_root));
    }

    let python = interpreter.unwrap();
    if !python.is_file() {
        return Err(format!("未找到虚拟环境解释器：{}", python.display()));
    }
    write_ready_merged(&env_root, &python, &uv).await?;
    env::publish(data_dir);

    if !deps_importable(&python).await {
        emit_progress(app, "deps", 25, "正在安装本地语音识别与合成组件（约 200 MB）…");
        let mut args = vec!["pip", "install", "--python"];
        let py_str = python.to_string_lossy().into_owned();
        args.push(&py_str);
        args.extend(VOICE_PACKAGES.iter().copied());
        if run_tool(&uv, &args, Duration::from_secs(900)).await.is_err() {
            emit_progress(app, "deps", 30, "默认源较慢，切换镜像源重试安装…");
            let mut mirror_args = args.clone();
            mirror_args.push("--index-url");
            mirror_args.push(TUNA_INDEX);
            run_tool(&uv, &mirror_args, Duration::from_secs(900))
                .await
                .map_err(|e| format!("安装语音依赖失败：{e}"))?;
        }
        if !deps_importable(&python).await {
            return Err("语音 Python 组件安装后仍无法导入，请重试或在设置中检查环境".to_string());
        }
    }
    note_voice_packages_in_ready(&env_root);
    Ok(python)
}

async fn deps_importable(python: &Path) -> bool {
    let mut cmd = tokio::process::Command::new(python);
    cmd.arg("-B")
        .arg("-c")
        .arg("import sherpa_onnx, onnxruntime, numpy, sentencepiece")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    crate::platform::configure_spawn(&mut cmd);
    matches!(
        tokio::time::timeout(Duration::from_secs(45), cmd.output()).await,
        Ok(Ok(out)) if out.status.success()
    )
}

async fn find_system_python313() -> Option<PathBuf> {
    for cand in ["python3.13", "python"] {
        let mut cmd = tokio::process::Command::new(cand);
        cmd.arg("-c")
            .arg("import sys; sys.exit(0 if sys.version_info[:2] == (3, 13) else 1)")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        crate::platform::configure_spawn(&mut cmd);
        if let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(15), cmd.output()).await {
            if out.status.success() {
                return Some(PathBuf::from(cand));
            }
        }
    }
    None
}

fn find_uv(data_dir: &Path, env_root: &Path) -> Option<PathBuf> {
    if let Some(dir) = env::flagged_uv_dir(data_dir) {
        let candidate = dir.join(crate::platform::exe_name("uv"));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let local_bin = env_root.join("bin").join(crate::platform::exe_name("uv"));
    if local_bin.is_file() {
        return Some(local_bin);
    }
    // `uv` on PATH — probe with --version and keep its resolved absolute path.
    let mut probe = std::process::Command::new("uv");
    probe.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    crate::platform::no_window(&mut probe);
    if probe.output().map(|o| o.status.success()).unwrap_or(false) {
        if let Ok(where_out) = run_where_uv() {
            if where_out.is_file() {
                return Some(where_out);
            }
        }
        return Some(PathBuf::from(crate::platform::exe_name("uv")));
    }
    None
}

fn run_where_uv() -> std::io::Result<PathBuf> {
    #[cfg(windows)]
    let mut c = std::process::Command::new("where");
    #[cfg(not(windows))]
    let mut c = std::process::Command::new("which");
    c.arg(crate::platform::exe_name("uv"))
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    let out = c.output()?;
    let first = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    Ok(PathBuf::from(first))
}

/// Fetch `uv` itself from PyPI (a wheel ships the native binary), so this never
/// depends on GitHub Releases connectivity.
async fn bootstrap_uv(app: &AppHandle, env_root: &Path) -> Result<PathBuf, String> {
    let client = crate::http::build_stream_client()?;
    let index_urls = [
        "https://pypi.org/pypi/uv/json",
        "https://pypi.tuna.tsinghua.edu.cn/pypi/uv/json",
    ];
    let mut meta: Option<Value> = None;
    let mut last_err = String::new();
    for url in index_urls {
        match client.get(url).send().await {
            Ok(resp) if resp.status().is_success() => match resp.json::<Value>().await {
                Ok(v) => {
                    meta = Some(v);
                    break;
                }
                Err(e) => last_err = e.to_string(),
            },
            Ok(resp) => last_err = format!("HTTP {}", resp.status()),
            Err(e) => last_err = e.to_string(),
        }
    }
    let meta = meta.ok_or_else(|| format!("无法从 PyPI 获取 uv 下载信息：{last_err}"))?;
    let urls = meta
        .get("urls")
        .and_then(Value::as_array)
        .ok_or_else(|| "PyPI uv 元数据缺少 urls".to_string())?;
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    let wheel_url = urls
        .iter()
        .filter_map(|u| {
            let name = u.get("filename")?.as_str()?;
            let url = u.get("url")?.as_str()?;
            if name.ends_with(".whl") && wheel_matches_platform(name, os, arch) {
                Some(url.to_string())
            } else {
                None
            }
        })
        .next()
        .ok_or_else(|| format!("没有匹配当前平台 ({os}/{arch}) 的 uv 安装包"))?;

    emit_progress(app, "venv", 8, "正在下载 uv…");
    let bytes = client
        .get(&wheel_url)
        .send()
        .await
        .map_err(|e| format!("下载 uv 失败: {e}"))?
        .bytes()
        .await
        .map_err(|e| format!("读取 uv 安装包失败: {e}"))?;

    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| format!("解析 uv 安装包失败: {e}"))?;
    let want_name = crate::platform::exe_name("uv");
    let mut bin_bytes: Option<Vec<u8>> = None;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("读取 uv 安装包条目失败: {e}"))?;
        if entry.name().rsplit('/').next() == Some(want_name.as_str()) && !entry.is_dir() {
            let mut buf = Vec::with_capacity(entry.size() as usize);
            entry
                .read_to_end(&mut buf)
                .map_err(|e| format!("解压 uv 可执行文件失败: {e}"))?;
            bin_bytes = Some(buf);
            break;
        }
    }
    let Some(bin_bytes) = bin_bytes else {
        return Err("uv 安装包内未找到可执行文件".to_string());
    };
    let bin_dir = env_root.join("bin");
    std::fs::create_dir_all(&bin_dir).map_err(|e| format!("创建 bin 目录失败: {e}"))?;
    let target = bin_dir.join(&want_name);
    std::fs::write(&target, bin_bytes).map_err(|e| format!("写入 uv 失败: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755));
    }
    Ok(target)
}

fn wheel_matches_platform(filename: &str, os: &str, arch: &str) -> bool {
    match (os, arch) {
        ("windows", "x86_64") => filename.contains("win_amd64"),
        ("windows", "aarch64") => filename.contains("win_arm64"),
        ("macos", "aarch64") => filename.contains("macosx") && filename.contains("arm64"),
        ("macos", "x86_64") => filename.contains("macosx") && filename.contains("x86_64"),
        ("linux", "x86_64") => filename.contains("manylinux") && filename.contains("x86_64"),
        ("linux", "aarch64") => filename.contains("manylinux") && filename.contains("aarch64"),
        _ => false,
    }
}

async fn run_tool(exe: &Path, args: &[&str], timeout: Duration) -> Result<(), String> {
    let mut cmd = tokio::process::Command::new(exe);
    cmd.args(args)
        .env("PYTHONUTF8", "1")
        .env("UV_NO_PROGRESS", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    crate::platform::configure_spawn(&mut cmd);
    let result = tokio::time::timeout(timeout, cmd.output()).await;
    match result {
        Ok(Ok(out)) if out.status.success() => Ok(()),
        Ok(Ok(out)) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let tail: String = stderr
                .chars()
                .rev()
                .take(800)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            Err(format!("{} 执行失败（退出码 {:?}）：{tail}", exe.display(), out.status.code()))
        }
        Ok(Err(e)) => Err(format!("无法启动 {}：{e}", exe.display())),
        Err(_) => Err(format!("{} 执行超时（超过 {} 秒）", exe.display(), timeout.as_secs())),
    }
}

/// Merge our interpreter + uv facts into `ready.json` while keeping every key
/// the agent may already have written (the schema is read leniently by
/// `env::read_ready`, supporting both string and object `python`).
async fn write_ready_merged(env_root: &Path, python: &Path, uv: &Path) -> Result<(), String> {
    let ready_path = env::ready_path(env_root);
    let mut root = tokio::fs::read_to_string(&ready_path)
        .await
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();

    let py_str = python.to_string_lossy().into_owned();
    let version = env::venv_version(env_root).unwrap_or_else(|| "3.13".to_string());
    match root.get_mut("python") {
        Some(Value::Object(obj)) => {
            obj.insert("exe".to_string(), json!(py_str));
            obj.insert(
                "venv".to_string(),
                json!(env::venv_dir(env_root).to_string_lossy()),
            );
            obj.insert("version".to_string(), json!(version));
        }
        _ => {
            root.insert("python".to_string(), json!(py_str));
            root.insert("version".to_string(), json!(version));
        }
    }
    if uv.is_absolute() {
        root.insert("uv".to_string(), json!(uv.to_string_lossy()));
    }

    let tmp = env_root.join("ready.json.voice.tmp");
    let pretty = serde_json::to_string_pretty(&Value::Object(root))
        .map_err(|e| format!("序列化 ready.json 失败: {e}"))?;
    tokio::fs::write(&tmp, format!("{pretty}\n"))
        .await
        .map_err(|e| format!("写入 ready.json 失败: {e}"))?;
    match tokio::fs::rename(&tmp, &ready_path).await {
        Ok(()) => Ok(()),
        Err(_) => tokio::fs::write(&ready_path, format!("{pretty}\n"))
            .await
            .map_err(|e| format!("保存 ready.json 失败: {e}")),
    }
}

/// Record the voice packages in the human-readable `description` field once,
/// so the prompt block (`env::prompt_block`) tells the model what is installed.
fn note_voice_packages_in_ready(env_root: &Path) {
    let ready_path = env::ready_path(env_root);
    let Ok(text) = std::fs::read_to_string(&ready_path) else {
        return;
    };
    let Ok(Value::Object(mut map)) = serde_json::from_str::<Value>(&text) else {
        return;
    };
    let desc = map
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if desc.contains("sherpa-onnx") {
        return;
    }
    let line = "- py313 (voice: sherpa-onnx 2.0.4, onnxruntime, numpy, sentencepiece)";
    let next = if desc.trim().is_empty() {
        line.to_string()
    } else {
        format!("{}\n{}", desc.trim_end(), line)
    };
    map.insert("description".to_string(), json!(next));
    if let Ok(pretty) = serde_json::to_string_pretty(&Value::Object(map)) {
        let _ = std::fs::write(&ready_path, format!("{pretty}\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uv_wheel_platform_matching() {
        assert!(wheel_matches_platform(
            "uv-0.9.0-py3-none-win_amd64.whl",
            "windows",
            "x86_64"
        ));
        assert!(wheel_matches_platform(
            "uv-0.9.0-py3-none-macosx_11_0_arm64.whl",
            "macos",
            "aarch64"
        ));
        assert!(!wheel_matches_platform(
            "uv-0.9.0-py3-none-win_amd64.whl",
            "macos",
            "x86_64"
        ));
    }
}
