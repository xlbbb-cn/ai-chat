//! Local text-to-speech: MOSS-TTS-Nano ONNX CPU inference (`OpenMOSS-Team`).
//!
//! Inference runs in a persistent Python child process (`worker.py` around the
//! upstream standalone `OrtCpuRuntime`, Apache-2.0, embedded from
//! `src-tauri/src/tts/ort_cpu_runtime.py`) on the shared `py313` environment
//! (`crate::speech_env`). Only the 16 model/metadata files below are downloaded
//! on demand (≈728 MiB) into `<app_data>/env/tts-models/`; no PyTorch is needed.

mod download;
mod engine;

use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

pub(crate) use download::download_model;
pub(crate) use engine::{cancel, speak, voices, TtsVoiceInfo};

pub(crate) const TTS_REPO: &str = "MOSS-TTS-Nano-100M-ONNX";
pub(crate) const CODEC_REPO: &str = "MOSS-Audio-Tokenizer-Nano-ONNX";

/// One file in the two-repo ONNX set: path relative to `tts-models/`, exact
/// byte count (verified on download and before synthesis).
pub(crate) struct ModelFile {
    pub rel_path: &'static str,
    pub bytes: u64,
}

/// Exact sizes from the official HuggingFace repositories (16 files, ≈728 MiB).
/// `OrtCpuRuntime::_create_sessions` opens prefill, decode, local decoder /
/// fixed-sampled-step / cached-step graphs plus codec encode/decode sessions,
/// so the complete set is fetched once and reused offline afterwards.
pub(crate) const MODEL_FILES: &[ModelFile] = &[
    ModelFile {
        rel_path: "MOSS-TTS-Nano-100M-ONNX/browser_poc_manifest.json",
        bytes: 503_354,
    },
    ModelFile {
        rel_path: "MOSS-TTS-Nano-100M-ONNX/moss_tts_decode_step.onnx",
        bytes: 291_483,
    },
    ModelFile {
        rel_path: "MOSS-TTS-Nano-100M-ONNX/moss_tts_global_shared.data",
        bytes: 440_813_568,
    },
    ModelFile {
        rel_path: "MOSS-TTS-Nano-100M-ONNX/moss_tts_local_cached_step.onnx",
        bytes: 53_685,
    },
    ModelFile {
        rel_path: "MOSS-TTS-Nano-100M-ONNX/moss_tts_local_decoder.onnx",
        bytes: 49_231,
    },
    ModelFile {
        rel_path: "MOSS-TTS-Nano-100M-ONNX/moss_tts_local_fixed_sampled_frame.onnx",
        bytes: 471_262,
    },
    ModelFile {
        rel_path: "MOSS-TTS-Nano-100M-ONNX/moss_tts_local_shared.data",
        bytes: 229_678_080,
    },
    ModelFile {
        rel_path: "MOSS-TTS-Nano-100M-ONNX/moss_tts_prefill.onnx",
        bytes: 283_305,
    },
    ModelFile {
        rel_path: "MOSS-TTS-Nano-100M-ONNX/tokenizer.model",
        bytes: 470_897,
    },
    ModelFile {
        rel_path: "MOSS-TTS-Nano-100M-ONNX/tts_browser_onnx_meta.json",
        bytes: 4_487,
    },
    ModelFile {
        rel_path: "MOSS-Audio-Tokenizer-Nano-ONNX/codec_browser_onnx_meta.json",
        bytes: 17_036,
    },
    ModelFile {
        rel_path: "MOSS-Audio-Tokenizer-Nano-ONNX/moss_audio_tokenizer_decode_full.onnx",
        bytes: 681_902,
    },
    ModelFile {
        rel_path: "MOSS-Audio-Tokenizer-Nano-ONNX/moss_audio_tokenizer_decode_shared.data",
        bytes: 44_198_912,
    },
    ModelFile {
        rel_path: "MOSS-Audio-Tokenizer-Nano-ONNX/moss_audio_tokenizer_decode_step.onnx",
        bytes: 351_400,
    },
    ModelFile {
        rel_path: "MOSS-Audio-Tokenizer-Nano-ONNX/moss_audio_tokenizer_encode.data",
        bytes: 44_507_136,
    },
    ModelFile {
        rel_path: "MOSS-Audio-Tokenizer-Nano-ONNX/moss_audio_tokenizer_encode.onnx",
        bytes: 815_775,
    },
];

pub(crate) fn urls_for(rel_path: &str) -> [String; 2] {
    // `rel_path` is `<repo>/<name>` and both repos live under `OpenMOSS-Team`.
    [("hf-mirror.com"), ("huggingface.co")]
        .map(|host| format!("https://{host}/OpenMOSS-Team/{rel_path}"))
}

/// `<app_data>/env/tts-models` — sibling of `env/asr`, inside `APP_RUN_ENV`.
pub(crate) fn models_root(app: &AppHandle) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("读取应用数据目录失败: {e}"))?;
    Ok(crate::env::root(&base).join("tts-models"))
}

fn file_ready(path: &Path, expected: u64) -> bool {
    std::fs::metadata(path)
        .map(|meta| meta.is_file() && meta.len() == expected)
        .unwrap_or(false)
}

pub(crate) fn ensure_installed(app: &AppHandle) -> Result<PathBuf, String> {
    let root = models_root(app)?;
    for file in MODEL_FILES {
        let path = root.join(file.rel_path);
        if !path.is_file() {
            return Err(format!(
                "本地语音播报模型未下载：请在 设置 → 系统 → 语音播报 下载模型（约 {} MB）",
                total_mb()
            ));
        }
        if !file_ready(&path, file.bytes) {
            return Err(format!(
                "语音播报模型文件不完整（{}）：请重新下载",
                file.rel_path
            ));
        }
    }
    Ok(root)
}

pub(crate) fn total_mb() -> u64 {
    let bytes: u64 = MODEL_FILES.iter().map(|file| file.bytes).sum();
    bytes.div_ceil(1024 * 1024)
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct TtsFileStatus {
    pub name: String,
    pub bytes: u64,
    pub ready: bool,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct TtsModelStatus {
    pub dir: String,
    pub installed: bool,
    pub total_bytes: u64,
    pub files: Vec<TtsFileStatus>,
    pub downloading: bool,
    pub python_ready: bool,
}

pub(crate) fn model_status(app: &AppHandle) -> TtsModelStatus {
    let root = models_root(app);
    let mut files = Vec::with_capacity(MODEL_FILES.len());
    let mut installed = root.is_ok();
    let mut total_bytes = 0u64;
    for file in MODEL_FILES {
        total_bytes += file.bytes;
        let ready = root
            .as_ref()
            .map(|dir| file_ready(&dir.join(file.rel_path), file.bytes))
            .unwrap_or(false);
        installed &= ready;
        files.push(TtsFileStatus {
            name: file
                .rel_path
                .rsplit('/')
                .next()
                .unwrap_or(file.rel_path)
                .to_string(),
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
    TtsModelStatus {
        dir: root
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default(),
        installed,
        total_bytes,
        files,
        downloading: download::is_downloading(),
        python_ready,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_set_matches_ort_runtime_layout_and_sizes() {
        assert_eq!(MODEL_FILES.len(), 16);
        let total: u64 = MODEL_FILES.iter().map(|f| f.bytes).sum();
        assert_eq!(total, 763_191_513);
        assert_eq!(total_mb(), 728);
        for file in MODEL_FILES {
            let urls = urls_for(file.rel_path);
            assert!(urls[0].contains("hf-mirror.com/OpenMOSS-Team/"));
            assert!(urls[1].contains("huggingface.co/OpenMOSS-Team/"));
            assert!(urls[0].ends_with(file.rel_path));
        }
    }
}
