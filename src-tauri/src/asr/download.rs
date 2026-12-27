//! On-demand download of the SenseVoice model files (`super::MODEL_FILES`).
//!
//! The model is ~230 MiB and never ships with the app: Settings offers a
//! download button and this module fetches the three files from the official
//! URLs into `<app_data>/env/asr/`. Each file lands in `<name>.part`
//! first and is renamed into place only after its size matches the expected
//! byte count, so an interrupted transfer can never pass for an installed
//! model.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use futures_util::StreamExt;
use tauri::AppHandle;
use tokio::io::AsyncWriteExt;

use super::{file_ready, model_dir, ModelFile, MODEL_FILES};
use crate::events::{self, AsrModelProgress};

/// Bytes that have to arrive before another progress event is emitted — the
/// 239 MB model would otherwise fire thousands of events per download.
const PROGRESS_STEP: u64 = 2 * 1024 * 1024;

static DOWNLOADING: AtomicBool = AtomicBool::new(false);

pub(crate) fn is_downloading() -> bool {
    DOWNLOADING.load(Ordering::SeqCst)
}

/// Clears the flag on every exit path — including a dropped future (the
/// window closes mid-download), which would otherwise leave `downloading`
/// stuck true until the next restart.
struct DownloadGuard;

impl Drop for DownloadGuard {
    fn drop(&mut self) {
        DOWNLOADING.store(false, Ordering::SeqCst);
    }
}

/// Download every missing model file into `<app_data>/env/asr/`
/// (`super::model_dir`).
///
/// A file that is already complete is skipped; one URL failing moves on to
/// the next; the command resolves once the whole set is installed (or with
/// the last error when none of a file's sources worked).
pub(crate) async fn download_model(app: AppHandle) -> Result<(), String> {
    if DOWNLOADING.swap(true, Ordering::SeqCst) {
        return Err("语音模型正在下载中".to_string());
    }
    let _guard = DownloadGuard;

    // Local ASR runs in the shared Python runtime; install/verify its
    // dependencies first (progress arrives via `speech-env-progress`).
    crate::speech_env::ensure_voice_python(app.clone()).await?;

    let dir = model_dir(&app)?;
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| format!("创建模型目录失败: {e}"))?;
    let client = crate::http::build_stream_client()?;
    let count = MODEL_FILES.len() as u32;
    for (index, file) in MODEL_FILES.iter().enumerate() {
        let target = dir.join(file.name);
        if file_ready(&target, file.bytes) {
            continue;
        }
        let part = dir.join(format!("{}.part", file.name));
        let mut last_error = String::new();
        let mut saved = false;
        for url in file.urls {
            match fetch_into(&app, &client, url, &part, file, index as u32, count).await {
                Ok(()) => {
                    tokio::fs::rename(&part, &target)
                        .await
                        .map_err(|e| format!("保存 {} 失败: {e}", file.name))?;
                    saved = true;
                    break;
                }
                Err(err) => {
                    last_error = err;
                    let _ = tokio::fs::remove_file(&part).await;
                }
            }
        }
        if !saved {
            return Err(format!("下载 {} 失败：{last_error}", file.name));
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
    let report = |downloaded: u64, last_emit: &mut u64| {
        if downloaded.saturating_sub(*last_emit) >= PROGRESS_STEP {
            *last_emit = downloaded;
            events::emit(
                app,
                events::ASR_MODEL_PROGRESS,
                AsrModelProgress {
                    file: file.name.to_string(),
                    downloaded: downloaded.min(file.bytes),
                    total: file.bytes,
                    index,
                    count,
                },
            );
        }
    };
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("下载中断: {e}"))?;
        out.write_all(&chunk)
            .await
            .map_err(|e| format!("无法写入 {}: {e}", part.display()))?;
        downloaded += chunk.len() as u64;
        report(downloaded, &mut last_emit);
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
    // The step may not land on the last chunk — make sure the end is shown.
    events::emit(
        app,
        events::ASR_MODEL_PROGRESS,
        AsrModelProgress {
            file: file.name.to_string(),
            downloaded: file.bytes,
            total: file.bytes,
            index,
            count,
        },
    );
    Ok(())
}
