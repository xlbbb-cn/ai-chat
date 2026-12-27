//! The local dictation engine: `cpal` microphone (Rust) → Python worker running
//! Silero VAD + SenseVoice (`sherpa-onnx` Python package, sharing `py313`).
//!
//! Why split this way: the model runs in the shared `APP_RUN_ENV` Python
//! environment (no Rust `sherpa-onnx` static-link / 900 MB build-time download),
//! while microphone capture and its lifecycle stay on one Rust thread (a cpal
//! stream must be dropped on the thread that created it).
//!
//! One background thread owns the microphone stream, the persistent Python
//! worker child and the committed transcript:
//!
//! - `Start` — open a listening round: reset the worker's VAD, fresh transcript,
//!   fresh microphone stream;
//! - `Stop` — close the round, dropping the stream so the microphone is
//!   released while the loaded Python recognizer stays warm;
//! - `Shutdown` — close the Python child (its Drop kills the tree) and leave.
//!
//! Recognition is "simulated streaming" inside `worker.py`: VAD segments feed
//! final text on pause/8 s cap, and while speech continues the utterance buffer
//! is re-decoded every 200 ms for interim text.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::SampleFormat;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use super::{ensure_installed, Options};
use crate::events::{self, AsrError, AsrState, AsrText};
use crate::speech_ipc::{materialize_file, PythonWorker};

/// SenseVoice and Silero VAD run at 16 kHz; VAD window is 512 samples (32 ms).
const SAMPLE_RATE: u32 = 16_000;
const WINDOW_SIZE: usize = 512;
/// Below this RMS (16 kHz f32 samples, ≈ −48 dBFS) a window is handed to the
/// VAD as silence so mic hiss never opens a noise "sentence".
const NOISE_FLOOR_RMS: f32 = 0.004;
const SILENCE_WINDOW: [f32; WINDOW_SIZE] = [0.0; WINDOW_SIZE];
/// While listening, how long one audio wait lasts before the command channel
/// and the worker output are checked again.
const AUDIO_POLL: Duration = Duration::from_millis(20);

enum Cmd {
    Start,
    Stop,
    Shutdown,
}

struct Session {
    cmd_tx: Sender<Cmd>,
    handle: thread::JoinHandle<()>,
    options: Options,
}

static SESSION: OnceLock<Mutex<Option<Session>>> = OnceLock::new();

fn session_slot() -> &'static Mutex<Option<Session>> {
    SESSION.get_or_init(|| Mutex::new(None))
}

/// Open (or re-open) a listening round on the local engine.
///
/// The first call spawns the engine thread, which prepares Python and loads
/// the model there; the command returns at once and the thread reports
/// failures through [`crate::events::ASR_ERROR`].
pub(crate) fn start(app: &AppHandle, options: Options) -> Result<(), String> {
    ensure_installed(app)?;
    let mut slot = crate::util::lock_recover(session_slot());
    if slot.as_ref().is_some_and(|session| session.handle.is_finished()) {
        *slot = None;
    }
    if let Some(session) = slot.as_ref() {
        if session.options == options {
            let _ = session.cmd_tx.send(Cmd::Start);
            return Ok(());
        }
        // Language / ITN / thread settings changed: ask the old thread to
        // exit (its Python worker dies with it) and start a fresh session.
        if let Some(stale) = slot.take() {
            let _ = stale.cmd_tx.send(Cmd::Shutdown);
            drop(stale.handle);
        }
    }
    let (cmd_tx, cmd_rx) = mpsc::channel::<Cmd>();
    let (audio_tx, audio_rx) = mpsc::channel::<Vec<f32>>();
    let thread_app = app.clone();
    let thread_options = options.clone();
    let handle = thread::Builder::new()
        .name("voice-asr".into())
        .spawn(move || engine_thread(thread_app, thread_options, cmd_rx, audio_tx, audio_rx))
        .map_err(|e| format!("启动语音识别线程失败: {e}"))?;
    let _ = cmd_tx.send(Cmd::Start);
    *slot = Some(Session {
        cmd_tx,
        handle,
        options,
    });
    Ok(())
}

/// Close the listening round: release the microphone, keep Python + model.
pub(crate) fn stop() {
    let mut slot = crate::util::lock_recover(session_slot());
    if slot.as_ref().is_some_and(|session| session.handle.is_finished()) {
        *slot = None;
        return;
    }
    if let Some(session) = slot.as_ref() {
        let _ = session.cmd_tx.send(Cmd::Stop);
    }
}

/// The capsule closed: stop the thread and drop the Python child process.
pub(crate) fn shutdown() {
    let session = crate::util::lock_recover(session_slot()).take();
    if let Some(session) = session {
        let _ = session.cmd_tx.send(Cmd::Shutdown);
        drop(session.handle);
    }
}

pub(crate) fn is_running() -> bool {
    crate::util::lock_recover(session_slot())
        .as_ref()
        .is_some_and(|session| !session.handle.is_finished())
}

struct AsrBridge {
    worker: PythonWorker,
}

impl AsrBridge {
    fn connect(app: &AppHandle, options: &Options) -> Result<Self, String> {
        let model_dir_path = ensure_installed(app)?;
        let model_dir = model_dir_path.to_string_lossy().into_owned();
        let python = tauri::async_runtime::block_on(crate::speech_env::ensure_voice_python(
            app.clone(),
        ))?;
        let script_dir = model_dir_path.join("runtime");
        let script = materialize_file(&script_dir, "worker.py", include_str!("worker.py").as_bytes())?;
        let worker = PythonWorker::spawn(&python, &script, "本地语音识别")?;
        worker.send(
            json!({
                "cmd": "start",
                "modelDir": model_dir,
                "language": options.language,
                "useItn": options.use_itn,
                "numThreads": options.num_threads,
            }),
            b"",
        )?;
        // First recognizer load builds ORT sessions (~1 s warm, longer cold).
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err("加载本地语音识别模型超时".to_string());
            }
            match worker.recv_timeout(remaining)? {
                Some((header, _)) => match header.get("type").and_then(Value::as_str) {
                    Some("ready") => return Ok(Self { worker }),
                    Some("error") => {
                        return Err(format!(
                            "语音识别模型加载失败：{}{}",
                            header
                                .get("message")
                                .and_then(Value::as_str)
                                .unwrap_or("未知错误"),
                            worker.stderr_suffix()
                        ));
                    }
                    _ => continue,
                },
                None => continue,
            }
        }
    }
}

fn engine_thread(
    app: AppHandle,
    options: Options,
    cmd_rx: Receiver<Cmd>,
    audio_tx: Sender<Vec<f32>>,
    audio_rx: Receiver<Vec<f32>>,
) {
    events::emit(
        &app,
        events::ASR_STATE,
        AsrState {
            state: "initializing".to_string(),
        },
    );
    let bridge = match AsrBridge::connect(&app, &options) {
        Ok(b) => b,
        Err(message) => {
            events::emit(&app, events::ASR_ERROR, AsrError { message });
            return;
        }
    };

    let mut capture: Option<Capture> = None;
    let mut pending: Option<Cmd> = None;
    loop {
        let mut commands: Vec<Cmd> = Vec::new();
        if let Some(cmd) = pending.take() {
            commands.push(cmd);
        }
        loop {
            match cmd_rx.try_recv() {
                Ok(cmd) => commands.push(cmd),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        let mut leaving = false;
        for cmd in commands {
            match cmd {
                Cmd::Start => {
                    capture = None;
                    while audio_rx.try_recv().is_ok() {}
                    if let Err(message) = reset_worker_round(&bridge.worker) {
                        events::emit(&app, events::ASR_ERROR, AsrError { message });
                    }
                    match Capture::open(&app, &audio_tx) {
                        Ok(next) => {
                            capture = Some(next);
                            events::emit(
                                &app,
                                events::ASR_STATE,
                                AsrState {
                                    state: "ready".to_string(),
                                },
                            );
                        }
                        Err(message) => {
                            events::emit(&app, events::ASR_ERROR, AsrError { message });
                        }
                    }
                }
                Cmd::Stop => {
                    capture = None;
                    if let Err(message) = reset_worker_round(&bridge.worker) {
                        events::emit(&app, events::ASR_ERROR, AsrError { message });
                    }
                }
                Cmd::Shutdown => {
                    let _ = bridge.worker.send(json!({"cmd": "shutdown"}), b"");
                    leaving = true;
                }
            }
        }
        if leaving {
            return;
        }
        match capture.as_mut() {
            Some(active) => match audio_rx.recv_timeout(AUDIO_POLL) {
                Ok(samples) => {
                    active.process(&bridge.worker, samples);
                    drain_worker_events(&app, &bridge.worker, Some(&mut active.committed));
                }
                Err(RecvTimeoutError::Timeout) => {
                    drain_worker_events(&app, &bridge.worker, Some(&mut active.committed));
                }
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match cmd_rx.recv() {
                Ok(cmd) => pending = Some(cmd),
                Err(_) => return,
            },
        }
    }
}

/// Flush the worker to a clean utterance boundary and discard every event
/// produced before the reset so a previous round's partial cannot leak into
/// the next round.
fn reset_worker_round(worker: &PythonWorker) -> Result<(), String> {
    worker.send(serde_json::json!({"cmd": "reset"}), b"")?;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return Err("重置本地语音识别状态超时".to_string());
        }
        match worker.recv_timeout(remaining)? {
            Some((header, _)) => {
                if header.get("type").and_then(Value::as_str) == Some("reset-ok") {
                    return Ok(());
                }
            }
            None => continue,
        }
    }
}

/// Apply Python `partial` / `segment` / `error` events to the Rust-side
/// committed transcript so `AsrText` keeps its exact whole-round semantics.
/// When no round is active (`committed = None`), stale messages are discarded.
fn drain_worker_events(
    app: &AppHandle,
    worker: &PythonWorker,
    mut committed: Option<&mut String>,
) {
    while let Some((header, _)) = worker.try_recv() {
        match header.get("type").and_then(Value::as_str) {
            Some("partial") => {
                if let Some(buf) = committed.as_deref_mut() {
                    let text = header.get("text").and_then(Value::as_str).unwrap_or("");
                    if meaningful_chars(text) > 0 {
                        let full = join_transcript(buf, text);
                        events::emit(
                            app,
                            events::ASR_TEXT,
                            AsrText {
                                text: full,
                                is_final: false,
                            },
                        );
                    }
                }
            }
            Some("segment") => {
                if let Some(buf) = committed.as_deref_mut() {
                    let text = header.get("text").and_then(Value::as_str).unwrap_or("");
                    if !text.is_empty() {
                        *buf = join_transcript(buf, text);
                    }
                    events::emit(
                        app,
                        events::ASR_TEXT,
                        AsrText {
                            text: buf.clone(),
                            is_final: true,
                        },
                    );
                }
            }
            Some("error") => {
                let msg = header
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("本地语音识别出错");
                log_warn(app, &format!("voice-asr worker: {msg}"));
            }
            _ => {}
        }
    }
}

/// One listening round's audio state: the cpal stream and 16 kHz windowizer.
struct Capture {
    /// Dropping the stream stops the microphone — the field is held for that.
    _stream: cpal::Stream,
    resampler: Option<LinearResampler>,
    pending: Vec<f32>,
    committed: String,
}

impl Capture {
    fn open(app: &AppHandle, audio_tx: &Sender<Vec<f32>>) -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .ok_or_else(|| "找不到可用的麦克风".to_string())?;
        let supported = device
            .default_input_config()
            .map_err(|e| format!("读取麦克风配置失败: {e}"))?;
        let sample_format = supported.sample_format();
        let channels = supported.channels() as usize;
        let mic_rate = supported.sample_rate();
        let stream_config = supported.config();

        let stream = match sample_format {
            SampleFormat::F32 => {
                let tx = Sender::clone(audio_tx);
                device.build_input_stream(
                    stream_config,
                    move |data: &[f32], _| {
                        let mono = mix_channels(data.iter().copied(), channels);
                        if !mono.is_empty() {
                            let _ = tx.send(mono);
                        }
                    },
                    stream_error_handler(app),
                    None,
                )
            }
            SampleFormat::I16 => {
                let tx = Sender::clone(audio_tx);
                device.build_input_stream(
                    stream_config,
                    move |data: &[i16], _| {
                        let mono = mix_channels(
                            data.iter().map(|&s| s as f32 / i16::MAX as f32),
                            channels,
                        );
                        if !mono.is_empty() {
                            let _ = tx.send(mono);
                        }
                    },
                    stream_error_handler(app),
                    None,
                )
            }
            SampleFormat::U16 => {
                let tx = Sender::clone(audio_tx);
                device.build_input_stream(
                    stream_config,
                    move |data: &[u16], _| {
                        let mono = mix_channels(
                            data.iter().map(|&s| (s as f32 - 32768.0) / 32768.0),
                            channels,
                        );
                        if !mono.is_empty() {
                            let _ = tx.send(mono);
                        }
                    },
                    stream_error_handler(app),
                    None,
                )
            }
            other => return Err(format!("不支持的麦克风采样格式: {other:?}")),
        }
        .map_err(|e| format!("无法打开麦克风: {e}"))?;

        stream
            .play()
            .map_err(|e| format!("启动麦克风失败: {e}"))?;

        let resampler = if mic_rate != SAMPLE_RATE {
            Some(LinearResampler::new(mic_rate, SAMPLE_RATE))
        } else {
            None
        };

        Ok(Self {
            _stream: stream,
            resampler,
            pending: Vec::new(),
            committed: String::new(),
        })
    }

    /// Resample to 16 kHz and ship 512-sample windows to the Python worker.
    fn process(&mut self, worker: &PythonWorker, samples: Vec<f32>) {
        match &mut self.resampler {
            Some(resampler) => {
                let resampled = resampler.resample(&samples);
                self.pending.extend_from_slice(&resampled);
            }
            None => self.pending.extend_from_slice(&samples),
        }

        let windows = self.pending.len() / WINDOW_SIZE;
        if windows == 0 {
            return;
        }
        for idx in 0..windows {
            let slice = &self.pending[idx * WINDOW_SIZE..(idx + 1) * WINDOW_SIZE];
            let silent = rms(slice) < NOISE_FLOOR_RMS;
            let src = if silent { &SILENCE_WINDOW[..] } else { slice };
            let mut bytes = Vec::with_capacity(WINDOW_SIZE * 4);
            for s in src {
                bytes.extend_from_slice(&s.to_le_bytes());
            }
            if worker
                .send(json!({"cmd": "window", "silence": silent}), &bytes)
                .is_err()
            {
                break;
            }
        }
        self.pending.drain(..windows * WINDOW_SIZE);
    }
}

/// Streaming linear-interpolation resampler (replaces sherpa's LinearResampler
/// without linking sherpa).
struct LinearResampler {
    step: f64,
    pos: f64,
    buf: Vec<f32>,
}

impl LinearResampler {
    fn new(in_rate: u32, out_rate: u32) -> Self {
        Self {
            step: in_rate as f64 / out_rate as f64,
            pos: 0.0,
            buf: Vec::new(),
        }
    }

    fn resample(&mut self, input: &[f32]) -> Vec<f32> {
        self.buf.extend_from_slice(input);
        let len = self.buf.len() as f64;
        let mut out = Vec::new();
        while self.pos + 1.0 < len {
            let i = self.pos.floor() as usize;
            let frac = self.pos - i as f64;
            out.push((self.buf[i] as f64 * (1.0 - frac) + self.buf[i + 1] as f64 * frac) as f32);
            self.pos += self.step;
        }
        let consumed = self.pos.floor() as usize;
        if consumed > 0 {
            self.buf.drain(..consumed);
            self.pos -= consumed as f64;
        }
        out
    }
}

fn stream_error_handler(app: &AppHandle) -> impl FnMut(cpal::Error) + Send + 'static {
    let app = app.clone();
    let mut last_log: Option<Instant> = None;
    move |err: cpal::Error| {
        let kind = err.kind();
        if matches!(
            kind,
            cpal::ErrorKind::Xrun
                | cpal::ErrorKind::DeviceChanged
                | cpal::ErrorKind::RealtimeDenied
        ) {
            let now = Instant::now();
            if last_log.map_or(true, |last| now.duration_since(last) >= Duration::from_secs(10)) {
                last_log = Some(now);
                log_warn(&app, &format!("voice-asr: microphone stream {kind:?}: {err}"));
            }
            return;
        }
        log_warn(&app, &format!("voice-asr: microphone stream failed: {err}"));
        events::emit(
            &app,
            events::ASR_ERROR,
            AsrError {
                message: format!("麦克风出错: {err}"),
            },
        );
    }
}

fn log_warn(app: &AppHandle, message: &str) {
    if let Some(state) = app.try_state::<crate::state::AppState>() {
        crate::util::lock_recover(&state.logger).log("WARN", message);
    }
}

fn mix_channels<I: Iterator<Item = f32>>(samples: I, channels: usize) -> Vec<f32> {
    let channels = channels.max(1);
    let mut mono = Vec::new();
    let mut sum = 0.0f32;
    let mut count = 0usize;
    for sample in samples {
        sum += sample;
        count += 1;
        if count == channels {
            mono.push(sum / channels as f32);
            sum = 0.0;
            count = 0;
        }
    }
    mono
}

/// Letters and digits in any script — what makes decoded text speech.
pub(crate) fn meaningful_chars(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphanumeric()).count()
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f32 = samples.iter().map(|s| s * s).sum();
    (sum / samples.len() as f32).sqrt()
}

/// Joins the committed transcript with the next decoded piece: a space only
/// between two Latin words — never before punctuation, never between CJK.
pub(crate) fn join_transcript(committed: &str, next: &str) -> String {
    let next = next.trim();
    if next.is_empty() {
        return committed.to_string();
    }
    let Some(last) = committed.chars().last() else {
        return next.to_string();
    };
    let first = next.chars().next().unwrap_or_default();
    if last.is_whitespace() || is_cjk(last) || is_cjk(first) || is_closing_punct(first) {
        format!("{committed}{next}")
    } else {
        format!("{committed} {next}")
    }
}

fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x3000..=0x303F
            | 0x3040..=0x30FF
            | 0x3400..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF
    )
}

fn is_closing_punct(c: char) -> bool {
    c.is_ascii_punctuation()
        || matches!(
            c,
            '，' | '。' | '！' | '？' | '、' | '；' | '：' | '）' | '》' | '”' | '’'
        )
}

#[cfg(test)]
mod tests {
    use super::{join_transcript, meaningful_chars, rms, LinearResampler, NOISE_FLOOR_RMS};

    #[test]
    fn join_transcript_keeps_cjk_together_and_spaces_latin_words() {
        assert_eq!(join_transcript("", "你好"), "你好");
        assert_eq!(join_transcript("你好，", "世界"), "你好，世界");
        assert_eq!(join_transcript("hello", "world."), "hello world.");
        assert_eq!(join_transcript("hello ", "world"), "hello world");
        assert_eq!(join_transcript("hello", ","), "hello,");
        assert_eq!(join_transcript("Hello!", "How are you"), "Hello! How are you");
        assert_eq!(join_transcript("你好", ""), "你好");
        assert_eq!(join_transcript("你好", "  "), "你好");
    }

    #[test]
    fn meaningful_chars_ignores_punctuation_and_whitespace() {
        assert_eq!(meaningful_chars(""), 0);
        assert_eq!(meaningful_chars(" 。，…~~ "), 0);
        assert_eq!(meaningful_chars("嗯"), 1);
        assert_eq!(meaningful_chars("你好，world 123"), 10);
    }

    #[test]
    fn rms_separates_hiss_from_speech_level_audio() {
        let hiss: Vec<f32> = (0..512)
            .map(|i| 0.001 * ((i as f32) * 0.3).sin())
            .collect();
        assert!(rms(&hiss) < NOISE_FLOOR_RMS);
        let speech = [0.032f32; 512];
        assert!(rms(&speech) >= NOISE_FLOOR_RMS);
        assert_eq!(rms(&[]), 0.0);
    }

    #[test]
    fn linear_resampler_preserves_dc_and_length_ratio_across_chunks() {
        let mut r = LinearResampler::new(48_000, 16_000);
        let mut total = Vec::new();
        for _ in 0..30 {
            total.extend(r.resample(&[0.5f32; 480]));
        }
        let expected = (30.0 * 480.0 / 3.0) as usize;
        assert!((total.len() as isize - expected as isize).unsigned_abs() <= 2);
        assert!(total.iter().all(|s| (*s - 0.5).abs() < 1e-4));
    }
}
