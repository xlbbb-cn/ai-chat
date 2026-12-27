//! On-demand download of the MOSS-TTS-Nano ONNX model files (`super::MODEL_FILES`).

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use futures_util::StreamExt;
use tauri::AppHandle;
use tokio::io::AsyncWriteExt;

use super::{file_ready, models_root, ModelFile, MODEL_FILES};
use crate::events::{self, TtsModelProgress};

const PROGRESS_STEP: u64 = 4 * 1024 * 1024;

static DOWNLOADING: AtomicBool = AtomicBool::new(false);

pub(crate) fn is_downloading() -> bool {
    DOWNLOADING.load(Ordering::SeqCst)
}

struct DownloadGuard;

impl Drop for DownloadGuard {
    fn drop(&mut self) {
        DOWNLOADING.store(false, Ordering::SeqCst);
    }
}

/// Ensures the shared Python runtime + TTS pip packages are ready and every
/// model file is present in `<app_data>/env/tts-models/`.
pub(crate) async fn download_model(app: AppHandle) -> Result<(), String> {
    if DOWNLOADING.swap(true, Ordering::SeqCst) {
        return Err("语音播报模型正在下载中".to_string());
    }
    let _guard = DownloadGuard;

    // Python env first: `sherpa-onnx` is also part of the shared voice package
    // set and both ASR and TTS use the same `py313` interpreter.
    crate::speech_env::ensure_voice_python(app.clone()).await?;

    let root = models_root(&app)?;
    let client = crate::http::build_stream_client()?;
    let count = MODEL_FILES.len() as u32;
    for (index, file) in MODEL_FILES.iter().enumerate() {
        let target = root.join(file.rel_path);
        if file_ready(&target, file.bytes) {
            continue;
        }
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| format!("创建模型子目录失败: {e}"))?;
        }
        let part = root.join(format!("{}.part", file.rel_path));
        let urls = super::urls_for(file.rel_path);
        let mut last_error = String::new();
        let mut saved = false;
        // Two passes per mirror pair absorb transient CDN truncation before failing.
        for _attempt in 0..2 {
            for url in &urls {
                match fetch_into(&app, &client, url, &part, file, index as u32, count).await {
                    Ok(()) => match tokio::fs::rename(&part, &target).await {
                        Ok(()) => {
                            saved = true;
                            break;
                        }
                        Err(e) => last_error = format!("保存 {} 失败: {e}", file.rel_path),
                    },
                    Err(err) => {
                        last_error = err;
                        let _ = tokio::fs::remove_file(&part).await;
                    }
                }
            }
            if saved {
                break;
            }
        }
        if !saved {
            return Err(format!("下载 {} 失败：{last_error}", file.rel_path));
        }
    }
    Ok(())
}

async fn fetch_into(
    app: &AppHandle,
    client: &reqwest::Client,
    url: &str,
    part: &Path,
    file: &ModelFile,
    index: u32,
    count: u32,
) -> Result<(), String> {
    let response = client
        .get(url)
        .header(reqwest::header::USER_AGENT, crate::http::APP_USER_AGENT)
        .header("Accept", "application/octet-stream")
        .send()
        .await
        .map_err(|e| format!("网络错误: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("服务器返回 HTTP {}", response.status()));
    }
    let mut out = tokio::fs::File::create(part)
        .await
        .map_err(|e| format!("无法写入 {}: {e}", part.display()))?;
    let mut stream = response.bytes_stream();
    let mut downloaded = 0u64;
    let mut last_emit = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("下载中断: {e}"))?;
        out.write_all(&chunk)
            .await
            .map_err(|e| format!("写入模型文件失败: {e}"))?;
        downloaded += chunk.len() as u64;
        if downloaded.saturating_sub(last_emit) >= PROGRESS_STEP {
            last_emit = downloaded;
            events::emit(
                app,
                events::TTS_MODEL_PROGRESS,
                TtsModelProgress {
                    file: file.rel_path.to_string(),
                    downloaded: downloaded.min(file.bytes),
                    total: file.bytes,
                    index,
                    count,
                },
            );
        }
    }
    out.flush()
        .await
        .map_err(|e| format!("无法写入 {}: {e}", part.display()))?;
    if downloaded != file.bytes {
        return Err(format!(
            "文件大小不符：收到 {downloaded} 字节，期望 {} 字节",
            file.bytes
        ));
    }
    events::emit(
        app,
        events::TTS_MODEL_PROGRESS,
        TtsModelProgress {
            file: file.rel_path.to_string(),
            downloaded: file.bytes,
            total: file.bytes,
            index,
            count,
        },
    );
    Ok(())
}
