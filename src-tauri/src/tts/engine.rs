//! Persistent TTS Python worker manager: FIFO synthesis, epoch-based cancel,
//! warm-process reuse and idle memory reclamation.

use std::path::Path;
use std::process::ChildStdin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tauri::AppHandle;
use tokio::sync::oneshot;

use super::{ensure_installed, models_root};
use crate::events::{self, TtsState};
use crate::speech_ipc::{materialize_file, PythonWorker};

const IDLE_TIMEOUT: Duration = Duration::from_secs(600);
const CANCELLED_ERR: &str = "cancelled";

static NEXT_REQ_ID: AtomicU64 = AtomicU64::new(1);

struct EngineMsg {
    epoch: u64,
    text: String,
    voice: String,
    cpu_threads: u32,
    reply: oneshot::Sender<Result<Vec<u8>, String>>,
}

struct TtsRuntime {
    tx: Mutex<mpsc::Sender<EngineMsg>>,
    epoch: Arc<AtomicU64>,
    stdin_slot: Arc<Mutex<Option<Arc<Mutex<ChildStdin>>>>>,
}

static RUNTIME: OnceLock<TtsRuntime> = OnceLock::new();

fn runtime(app: &AppHandle) -> Result<&'static TtsRuntime, String> {
    if let Some(existing) = RUNTIME.get() {
        return Ok(existing);
    }
    let (tx, rx) = mpsc::channel::<EngineMsg>();
    let epoch = Arc::new(AtomicU64::new(1));
    let stdin_slot: Arc<Mutex<Option<Arc<Mutex<ChildStdin>>>>> = Arc::new(Mutex::new(None));

    let thread_epoch = Arc::clone(&epoch);
    let thread_stdin = Arc::clone(&stdin_slot);
    let app_handle = app.clone();
    thread::Builder::new()
        .name("tts-engine".into())
        .spawn(move || engine_loop(app_handle, rx, thread_epoch, thread_stdin))
        .map_err(|e| format!("启动语音合成线程失败: {e}"))?;

    Ok(RUNTIME.get_or_init(|| TtsRuntime {
        tx: Mutex::new(tx),
        epoch,
        stdin_slot,
    }))
}

#[derive(Debug, Clone, serde::Serialize)]
pub(crate) struct TtsVoiceInfo {
    pub id: String,
    pub group: String,
}

/// Synthesizes one sentence to 16-bit PCM WAV bytes (48 kHz stereo from
/// MOSS-TTS-Nano's audio tokenizer). Requests are processed FIFO on one warm
/// Python worker; `cancel` aborts the in-flight synthesis and drops queued ones.
pub(crate) async fn speak(
    app: AppHandle,
    text: String,
    voice: String,
    cpu_threads: u32,
) -> Result<Vec<u8>, String> {
    let rt = runtime(&app)?;
    let epoch_now = rt.epoch.load(Ordering::SeqCst);
    let (reply_tx, reply_rx) = oneshot::channel();
    let msg = EngineMsg {
        epoch: epoch_now,
        text,
        voice,
        cpu_threads,
        reply: reply_tx,
    };
    {
        let tx = crate::util::lock_recover(&rt.tx);
        tx.send(msg)
            .map_err(|_| "语音合成服务未运行".to_string())?;
    }
    match tokio::time::timeout(Duration::from_secs(180), reply_rx).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err("语音合成任务已结束".to_string()),
        Err(_) => Err("语音合成超时".to_string()),
    }
}

/// Cancels the currently synthesizing sentence and all queued sentences for
/// the voice bar. Keeps the Python process and its loaded ONNX sessions warm.
pub(crate) fn cancel() {
    if let Some(rt) = RUNTIME.get() {
        rt.epoch.fetch_add(1, Ordering::SeqCst);
        let slot = crate::util::lock_recover(&rt.stdin_slot);
        if let Some(handle) = slot.as_ref() {
            let _ = PythonWorker::send_shared(handle, json!({"cmd": "cancel"}), b"");
        }
    }
}

/// Lists the built-in preset voices from `browser_poc_manifest.json`
/// (reads the JSON directly so listing voices does not load the ONNX models).
pub(crate) fn voices(app: &AppHandle) -> Result<Vec<TtsVoiceInfo>, String> {
    let root = models_root(app)?;
    let manifest_path = root
        .join("MOSS-TTS-Nano-100M-ONNX")
        .join("browser_poc_manifest.json");
    let mut list = manifest_voices_from_file(&manifest_path).unwrap_or_default();
    if list.is_empty() {
        list = fallback_voices();
    }
    Ok(list)
}

fn manifest_voices_from_file(path: &Path) -> Option<Vec<TtsVoiceInfo>> {
    let text = std::fs::read_to_string(path).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let mut list = Vec::new();
    if let Some(items) = value.get("builtin_voices").and_then(Value::as_array) {
        for item in items {
            if let Some(id) = item.get("voice").and_then(Value::as_str) {
                list.push(TtsVoiceInfo {
                    id: id.to_string(),
                    group: item
                        .get("group")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                });
            }
        }
    }
    Some(list)
}

/// Preset list used before browser_poc_manifest.json is downloaded so the
/// Settings voice dropdown works prior to fetching the ~728 MB model.
fn fallback_voices() -> Vec<TtsVoiceInfo> {
    const ROWS: &[(&str, &str)] = &[
        ("Junhao", "Chinese Male"),
        ("Zhiming", "Chinese Male"),
        ("Weiguo", "Chinese Male"),
        ("Xiaoyu", "Chinese Female"),
        ("Yuewen", "Chinese Female"),
        ("Lingyu", "Chinese Female"),
        ("Trump", "English Male"),
        ("Ava", "English Female"),
        ("Bella", "English Female"),
        ("Adam", "English Male"),
        ("Nathan", "English Male"),
        ("Soyo", "Japanese Female"),
        ("Saki", "Japanese Female"),
        ("Mortis", "Japanese Female"),
        ("Umiri", "Japanese Female"),
        ("Mei", "Japanese Female"),
        ("Anon", "Japanese Female"),
        ("Arisa", "Japanese Female"),
    ];
    ROWS.iter()
        .map(|(id, group)| TtsVoiceInfo {
            id: (*id).to_string(),
            group: (*group).to_string(),
        })
        .collect()
}

enum SynthFailure {
    /// Request cancelled — worker is still healthy and reusable.
    Cancelled,
    /// Model/runtime reported an error — worker is still reusable.
    Report(String),
    /// Worker died or hung — drop and respawn on the next request.
    Fatal(String),
}

fn engine_loop(
    app: AppHandle,
    rx: mpsc::Receiver<EngineMsg>,
    epoch: Arc<AtomicU64>,
    stdin_slot: Arc<Mutex<Option<Arc<Mutex<ChildStdin>>>>>,
) {
    let mut worker: Option<PythonWorker> = None;
    let mut loaded_threads: u32 = 0;

    loop {
        let msg = match rx.recv_timeout(IDLE_TIMEOUT) {
            Ok(msg) => msg,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // Free ~1 GB of model memory while idle; next speak respawns lazily.
                drop_worker(&mut worker, &stdin_slot);
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                drop_worker(&mut worker, &stdin_slot);
                return;
            }
        };

        if msg.epoch < epoch.load(Ordering::SeqCst) {
            let _ = msg.reply.send(Err(CANCELLED_ERR.to_string()));
            continue;
        }
        let text = msg.text.trim().to_string();
        if text.is_empty() {
            let _ = msg.reply.send(Err("朗读文本为空".to_string()));
            continue;
        }

        let result = run_one_job(
            &app,
            &mut worker,
            &stdin_slot,
            &epoch,
            msg.epoch,
            &text,
            &msg.voice,
            &mut loaded_threads,
            msg.cpu_threads,
        );
        if matches!(&result, Err(SynthFailure::Fatal(_))) {
            drop_worker(&mut worker, &stdin_slot);
        }
        match result {
            Ok(wav) => {
                let _ = msg.reply.send(Ok(wav));
            }
            Err(SynthFailure::Cancelled) => {
                let _ = msg.reply.send(Err(CANCELLED_ERR.to_string()));
            }
            Err(SynthFailure::Report(message)) => {
                let _ = msg.reply.send(Err(message));
            }
            Err(SynthFailure::Fatal(message)) => {
                let _ = msg.reply.send(Err(message));
            }
        }
    }
}

fn sync_stdin_slot(
    worker: &Option<PythonWorker>,
    slot: &Arc<Mutex<Option<Arc<Mutex<ChildStdin>>>>>,
) {
    let next = worker.as_ref().map(|w| w.stdin_handle());
    *crate::util::lock_recover(slot) = next;
}

fn drop_worker(
    worker: &mut Option<PythonWorker>,
    slot: &Arc<Mutex<Option<Arc<Mutex<ChildStdin>>>>>,
) {
    *crate::util::lock_recover(slot) = None;
    if let Some(w) = worker.take() {
        let _ = w.send(json!({"cmd": "shutdown"}), b"");
        drop(w);
    }
}

#[allow(clippy::too_many_arguments)]
fn run_one_job(
    app: &AppHandle,
    worker_slot: &mut Option<PythonWorker>,
    stdin_slot: &Arc<Mutex<Option<Arc<Mutex<ChildStdin>>>>>,
    epoch: &Arc<AtomicU64>,
    job_epoch: u64,
    text: &str,
    voice: &str,
    loaded_threads: &mut u32,
    threads: u32,
) -> Result<Vec<u8>, SynthFailure> {
    let threads = threads.clamp(1, 16);
    if worker_slot.is_none() || *loaded_threads != threads {
        events::emit(
            app,
            events::TTS_STATE,
            TtsState {
                state: "loading".to_string(),
            },
        );
    }
    let model_root = ensure_installed(app).map_err(SynthFailure::Report)?;
    let python = tauri::async_runtime::block_on(crate::speech_env::ensure_voice_python(app.clone()))
        .map_err(SynthFailure::Report)?;

    if worker_slot.is_none() {
        let script_dir = models_root(app)
            .map(|root| root.join("runtime"))
            .map_err(SynthFailure::Report)?;
        let script_result =
            materialize_file(&script_dir, "worker.py", include_str!("worker.py").as_bytes())
                .and_then(|s| {
                    materialize_file(
                        &script_dir,
                        "ort_cpu_runtime.py",
                        include_str!("ort_cpu_runtime.py").as_bytes(),
                    )?;
                    materialize_file(
                        &script_dir,
                        "tts_robust_normalizer_single_script.py",
                        include_str!("tts_robust_normalizer_single_script.py").as_bytes(),
                    )?;
                    Ok(s)
                });
        let script = script_result.map_err(SynthFailure::Report)?;
        let w = PythonWorker::spawn(&python, &script, "语音合成").map_err(SynthFailure::Report)?;
        *worker_slot = Some(w);
        *loaded_threads = 0;
    }

    sync_stdin_slot(worker_slot, stdin_slot);

    if *loaded_threads != threads {
        let model_str = model_root.to_string_lossy().into_owned();
        let w = worker_slot.as_ref().expect("worker just spawned");
        w.send(
            json!({"cmd": "load", "modelDir": model_str, "cpuThreads": threads}),
            b"",
        )
        .map_err(|e| SynthFailure::Fatal(e))?;
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(SynthFailure::Fatal("加载语音合成模型超时".to_string()));
            }
            match w.recv_timeout(remaining.min(Duration::from_secs(5))) {
                Ok(Some((header, _))) => match header.get("type").and_then(Value::as_str) {
                    Some("loaded") => {
                        *loaded_threads = threads;
                        events::emit(
                            app,
                            events::TTS_STATE,
                            TtsState {
                                state: "ready".to_string(),
                            },
                        );
                        break;
                    }
                    Some("error") | Some("fatal") => {
                        let msg = header
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("加载语音合成模型失败");
                        return Err(SynthFailure::Report(msg.to_string()));
                    }
                    _ => {}
                },
                Ok(None) => continue,
                Err(message) => return Err(SynthFailure::Fatal(message)),
            }
        }
    }

    let w = worker_slot.as_ref().expect("worker alive");
    let req_id = format!("j-{}", NEXT_REQ_ID.fetch_add(1, Ordering::SeqCst));
    w.send(
        json!({"cmd": "speak", "id": req_id, "text": text, "voice": voice}),
        b"",
    )
    .map_err(SynthFailure::Fatal)?;

    let deadline = Instant::now() + Duration::from_secs(150);
    loop {
        if job_epoch < epoch.load(Ordering::SeqCst) {
            return Err(SynthFailure::Cancelled);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(SynthFailure::Fatal("语音合成超时".to_string()));
        }
        match w.recv_timeout(remaining.min(Duration::from_secs(5))) {
            Ok(Some((header, payload))) => match header.get("type").and_then(Value::as_str) {
                Some("audio") => {
                    if header.get("id").and_then(Value::as_str) == Some(req_id.as_str()) {
                        return Ok(payload);
                    }
                }
                Some("cancelled") => {
                    if header.get("id").and_then(Value::as_str) == Some(req_id.as_str()) {
                        return Err(SynthFailure::Cancelled);
                    }
                }
                Some("error") => {
                    if header.get("id").and_then(Value::as_str) == Some(req_id.as_str()) {
                        let msg = header
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("语音合成失败");
                        return Err(SynthFailure::Report(msg.to_string()));
                    }
                }
                _ => {}
            },
            Ok(None) => {
                if job_epoch < epoch.load(Ordering::SeqCst) {
                    return Err(SynthFailure::Cancelled);
                }
            }
            Err(message) => return Err(SynthFailure::Fatal(message)),
        }
    }
}
