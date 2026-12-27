//! Local voice dictation: SenseVoice-Small int8 + Silero VAD on the shared
//! Python environment (`sherpa-onnx` package via `engine`'s Python worker),
//! with `cpal` microphone capture in Rust.
//!
//! The voice capsule (`crate::voice_input`) runs the engine chosen in
//! `AppConfig::voice_input`: `local` comes here, `system` goes to the OS
//! dictation adapters in `crate::platform`. Nothing is trained and no model
//! ships in the bundle — the three files below are downloaded on demand
//! (`download`) from the sherpa-onnx maintainer's official releases into
//! `<app_data>/env/asr/` (`crate::env::root` + `asr`), where the engine
//! (`engine`) then loads them.
//!
//! Lifecycle, as the capsule drives it: `start` when a listening round opens
//! (the first one spawns the engine thread and loads the model; later rounds
//! reuse it and only reset the transcript), `stop` when the round closes (the
//! microphone stream is dropped, the loaded recognizer is kept), `shutdown`
//! when the capsule exits.
//!
//! The engine emits [`crate::events::ASR_TEXT`] while it listens and
//! [`crate::events::ASR_ERROR`] for anything that goes wrong on its thread —
//! the command that asked for `start` has already returned by then.

mod download;
mod engine;

use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

pub(crate) use download::{download_model, is_downloading};
pub(crate) use engine::{is_running, shutdown, start, stop};

/// One file of the SenseVoice set: where it goes, how big it must be, and the
/// official URLs that serve exactly those bytes.
pub(crate) struct ModelFile {
    /// File name inside the model directory.
    pub name: &'static str,
    /// Expected size in bytes — checked on download and before every start,
    /// so a truncated file cannot reach the recognizer.
    pub bytes: u64,
    /// Tried in order. `hf-mirror.com` first: the app is used from networks
    /// where `huggingface.co` is unreachable; both host the same
    /// `csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17` repo
    /// (the sherpa-onnx maintainer's export of FunAudioLLM's SenseVoiceSmall).
    /// The VAD model comes from the `asr-models` GitHub release the sherpa-onnx
    /// docs point at.
    pub urls: &'static [&'static str],
}

const MODEL_FILE_NAME: &str = "model.int8.onnx";
const VAD_FILE_NAME: &str = "silero_vad.onnx";

pub(crate) const MODEL_FILES: &[ModelFile] = &[
    ModelFile {
        name: MODEL_FILE_NAME,
        bytes: 239_233_841,
        urls: &[
            "https://hf-mirror.com/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/model.int8.onnx",
            "https://huggingface.co/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/model.int8.onnx",
        ],
    },
    ModelFile {
        name: "tokens.txt",
        bytes: 315_894,
        urls: &[
            "https://hf-mirror.com/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/tokens.txt",
            "https://huggingface.co/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/tokens.txt",
        ],
    },
    ModelFile {
        name: VAD_FILE_NAME,
        bytes: 643_854,
        urls: &["https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx"],
    },
];

/// Recognizer options derived from `AppConfig::voice_input`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Options {
    /// SenseVoice language hint — `auto` or `zh` / `en` / `ja` / `ko` / `yue`.
    pub language: String,
    /// Inverse text normalization inside SenseVoice (punctuation, numbers).
    pub use_itn: bool,
    /// Inference threads, 1..=8.
    pub num_threads: i32,
}

impl Options {
    pub(crate) fn from_config(config: &crate::config::VoiceInputConfig) -> Self {
        Self {
            language: config.language.clone(),
            use_itn: config.use_itn,
            num_threads: config.num_threads.clamp(1, 8) as i32,
        }
    }
}

/// `<app_data>/env/asr` — under the app's environment root (`crate::env::root`,
/// the same `<app_data>/env` that hosts the per-host venv and every other
/// downloaded asset), so the model belongs to the install, not to a workspace
/// and not to one conversation.
pub(crate) fn model_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("读取应用数据目录失败: {e}"))?;
    Ok(crate::env::root(&base).join("asr"))
}

/// Whether `path` holds exactly the bytes a file is expected to have.
fn file_ready(path: &Path, expected: u64) -> bool {
    std::fs::metadata(path)
        .map(|meta| meta.is_file() && meta.len() == expected)
        .unwrap_or(false)
}

/// Paths the engine reads from (`model.int8.onnx`, `tokens.txt`, `silero_vad.onnx`).
pub(crate) struct ModelPaths {
    pub model: PathBuf,
    pub tokens: PathBuf,
    pub vad: PathBuf,
}

/// Check that every file is present with the right size, naming the one that
/// is not: the message lands in the capsule's error line, so it has to say
/// what the user can do about it.
pub(crate) fn ensure_installed(app: &AppHandle) -> Result<ModelPaths, String> {
    let dir = model_dir(app)?;
    for file in MODEL_FILES {
        let path = dir.join(file.name);
        if !path.is_file() {
            return Err(format!(
                "语音模型未下载：请在 设置 → 系统 → 语音输入 下载模型（约 {} MB）",
                total_mb()
            ));
        }
        if !file_ready(&path, file.bytes) {
            return Err(format!(
                "语音模型文件不完整（{}）：请在 设置 → 系统 → 语音输入 重新下载",
                file.name
            ));
        }
    }
    Ok(ModelPaths {
        model: dir.join(MODEL_FILE_NAME),
        tokens: dir.join("tokens.txt"),
        vad: dir.join(VAD_FILE_NAME),
    })
}

/// Size of the whole set in MiB, rounded up — the number the download button
/// and the missing-model error show.
pub(crate) fn total_mb() -> u64 {
    let bytes: u64 = MODEL_FILES.iter().map(|file| file.bytes).sum();
    bytes.div_ceil(1024 * 1024)
}

/// One file's state inside [`ModelStatus`].
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ModelFileStatus {
    pub name: String,
    pub bytes: u64,
    pub ready: bool,
}

/// What Settings and the capsule need to render the model row: everything
/// present, how much it is, and whether a download or the engine is running.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ModelStatus {
    pub dir: String,
    pub installed: bool,
    pub total_bytes: u64,
    pub files: Vec<ModelFileStatus>,
    pub downloading: bool,
    pub running: bool,
    /// Whether the shared Python venv exists (deps are ensured on download/start).
    pub python_ready: bool,
}

pub(crate) fn model_status(app: &AppHandle) -> ModelStatus {
    let dir = model_dir(app);
    let dir_ready = dir.is_ok();
    let mut files = Vec::with_capacity(MODEL_FILES.len());
    let mut installed = dir_ready;
    let mut total_bytes = 0u64;
    for file in MODEL_FILES {
        total_bytes += file.bytes;
        let ready = match &dir {
            Ok(path) => file_ready(&path.join(file.name), file.bytes),
            Err(_) => false,
        };
        installed &= ready;
        files.push(ModelFileStatus {
            name: file.name.to_string(),
            bytes: file.bytes,
            ready,
        });
    }
    let python_ready = app
        .path()
        .app_data_dir()
        .ok()
        .and_then(|base| crate::env::mounted_venv(&base))
        .map(|venv| crate::env::venv_interpreter(&venv).is_file())
        .unwrap_or(false);
    ModelStatus {
        dir: dir
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default(),
        installed,
        total_bytes,
        files,
        downloading: is_downloading(),
        running: is_running(),
        python_ready,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_table_matches_the_measured_sizes_and_https_urls() {
        assert_eq!(MODEL_FILES.len(), 3);
        for file in MODEL_FILES {
            assert!(file.bytes > 0, "{}", file.name);
            assert!(!file.urls.is_empty(), "{}", file.name);
            for url in file.urls {
                assert!(url.starts_with("https://"), "{url}");
                assert!(url.ends_with(file.name), "{url}");
            }
        }
        // 239 233 841 + 315 894 + 643 854 bytes = 229.06 MiB, rounded up.
        assert_eq!(total_mb(), 230);
    }

    #[test]
    fn file_ready_requires_the_exact_size() {
        let dir = std::env::temp_dir().join(format!("asr-file-ready-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tokens.txt");
        std::fs::write(&path, b"abc").unwrap();
        assert!(file_ready(&path, 3));
        assert!(!file_ready(&path, 4));
        assert!(!file_ready(&dir.join("missing"), 3));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
