//! The local dictation engine: microphone → Silero VAD → SenseVoice → events.
//!
//! One background thread owns everything that cannot leave it: the loaded
//! `OfflineRecognizer`, the `VoiceActivityDetector` and the cpal stream (a
//! stream must be dropped on the thread that created it). The capsule's
//! `start`/`stop` calls are small commands on a channel:
//!
//! - `Start` — open a listening round: a fresh VAD, a fresh transcript, the
//!   microphone stream back on;
//! - `Stop` — close the round, dropping the stream so the microphone is
//!   released, while the loaded model stays for the next round;
//! - `Shutdown` — leave the thread (and free the model with it).
//!
//! Recognition is "simulated streaming", the way sherpa-onnx's own
//! `sense_voice_simulate_streaming_microphone` example does it: SenseVoice is
//! an offline CTC model, so while speech is detected the growing buffer is
//! re-decoded every 200 ms for the interim text, and each VAD segment — a
//! pause, or the 8 s cap — is decoded once for the final text.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::SampleFormat;
use sherpa_onnx::{
    LinearResampler, OfflineRecognizer, OfflineRecognizerConfig, OfflineSenseVoiceModelConfig,
    VadModelConfig, VoiceActivityDetector,
};
use tauri::{AppHandle, Manager};

use super::{ensure_installed, ModelPaths, Options};
use crate::events::{self, AsrError, AsrText};

/// SenseVoice and the Silero VAD both run at 16 kHz.
const SAMPLE_RATE: i32 = 16_000;
/// Silero VAD's fixed window at 16 kHz (32 ms) — the upstream example says
/// not to change it.
const WINDOW_SIZE: usize = 512;
/// How often the growing utterance is re-decoded for interim text.
const INTERIM_INTERVAL: Duration = Duration::from_millis(200);
/// While listening, how long one audio wait lasts before the command channel
/// is checked again — this bounds how late a `Stop` / `Shutdown` is seen.
const AUDIO_POLL: Duration = Duration::from_millis(20);
/// Silero's yes/no boundary, a little above its 0.5 default: the pause timer
/// and the barge-in gate downstream are forgiving, but a false `speech_started`
/// still costs a decode, so the VAD is kept on the strict side.
const VAD_THRESHOLD: f32 = 0.6;
const VAD_MIN_SILENCE_SECS: f32 = 0.1;
const VAD_MIN_SPEECH_SECS: f32 = 0.25;
const VAD_MAX_SPEECH_SECS: f32 = 8.0;
/// Windows quieter than this RMS (16 kHz f32 samples, ≈ −48 dBFS) are fed to
/// the VAD as silence: mic hiss and a desk fan must not open a speech segment
/// (and with it a noise "sentence" that could cut the answer off).
const NOISE_FLOOR_RMS: f32 = 0.004;
/// What a below-floor window looks like to the VAD.
const SILENCE: [f32; WINDOW_SIZE] = [0.0; WINDOW_SIZE];

enum Cmd {
    /// Open a listening round: fresh VAD, fresh transcript, microphone on.
    Start,
    /// Close the round: microphone off (the stream is dropped), model kept.
    Stop,
    /// Leave the thread.
    Shutdown,
}

struct Session {
    cmd_tx: Sender<Cmd>,
    handle: JoinHandle<()>,
    options: Options,
}

static SESSION: OnceLock<Mutex<Option<Session>>> = OnceLock::new();

fn session_slot() -> &'static Mutex<Option<Session>> {
    SESSION.get_or_init(|| Mutex::new(None))
}

/// Open (or re-open) a listening round on the local engine.
///
/// The first call spawns the engine thread, which loads the model there; the
/// command returns at once and the thread reports failures through
/// [`crate::events::ASR_ERROR`]. A missing or truncated model is refused here,
/// before any thread starts, because the capsule turns that message into a
/// download hint.
pub(crate) fn start(app: &AppHandle, options: Options) -> Result<(), String> {
    ensure_installed(app)?;
    let mut slot = crate::util::lock_recover(session_slot());
    if slot.as_ref().is_some_and(|session| session.handle.is_finished()) {
        // The thread died on an error, or was shut down without a join.
        *slot = None;
    }
    if let Some(session) = slot.as_ref() {
        if session.options == options {
            let _ = session.cmd_tx.send(Cmd::Start);
            return Ok(());
        }
        // Settings changed language / ITN / threads: the recognizer bakes
        // them at creation, so the thread has to be rebuilt.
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

/// Close the listening round: the microphone is released, the loaded model is
/// kept for the next `start`.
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

/// The capsule closed: let the thread go, and with it the loaded model.
///
/// The thread is not joined: the initial model load is not interruptible and
/// could hold the caller for seconds. The command is queued and the thread
/// exits as soon as it reaches its loop.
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

fn engine_thread(
    app: AppHandle,
    options: Options,
    cmd_rx: Receiver<Cmd>,
    audio_tx: Sender<Vec<f32>>,
    audio_rx: Receiver<Vec<f32>>,
) {
    let paths = match ensure_installed(&app) {
        Ok(paths) => paths,
        Err(message) => {
            events::emit(&app, events::ASR_ERROR, AsrError { message });
            return;
        }
    };
    let recognizer = match build_recognizer(&paths, &options) {
        Ok(recognizer) => recognizer,
        Err(message) => {
            events::emit(&app, events::ASR_ERROR, AsrError { message });
            return;
        }
    };

    let mut capture: Option<Capture> = None;
    // A command picked up while idle is carried into the next iteration so the
    // handling stays in one place.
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
                    // A fresh round: dropping the capture frees the previous
                    // stream, VAD state and transcript, and stale audio still
                    // queued from it is discarded.
                    capture = None;
                    while audio_rx.try_recv().is_ok() {}
                    match Capture::open(&app, &audio_tx, &paths) {
                        Ok(next) => capture = Some(next),
                        Err(message) => {
                            events::emit(&app, events::ASR_ERROR, AsrError { message });
                        }
                    }
                }
                Cmd::Stop => capture = None,
                Cmd::Shutdown => leaving = true,
            }
        }
        if leaving {
            return;
        }
        match capture.as_mut() {
            Some(active) => match audio_rx.recv_timeout(AUDIO_POLL) {
                Ok(samples) => active.process(&app, &recognizer, samples),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match cmd_rx.recv() {
                Ok(cmd) => pending = Some(cmd),
                Err(_) => return,
            },
        }
    }
}

fn build_recognizer(paths: &ModelPaths, options: &Options) -> Result<OfflineRecognizer, String> {
    let mut config = OfflineRecognizerConfig::default();
    config.model_config.sense_voice = OfflineSenseVoiceModelConfig {
        model: Some(paths.model.to_string_lossy().into_owned()),
        language: Some(options.language.clone()),
        use_itn: options.use_itn,
    };
    config.model_config.tokens = Some(paths.tokens.to_string_lossy().into_owned());
    config.model_config.num_threads = options.num_threads;
    OfflineRecognizer::create(&config)
        .ok_or_else(|| "无法加载 SenseVoice 模型：文件损坏或内存不足".to_string())
}

fn build_vad(paths: &ModelPaths) -> Result<VoiceActivityDetector, String> {
    let mut config = VadModelConfig::default();
    config.silero_vad.model = Some(paths.vad.to_string_lossy().into_owned());
    config.silero_vad.threshold = VAD_THRESHOLD;
    config.silero_vad.min_silence_duration = VAD_MIN_SILENCE_SECS;
    config.silero_vad.min_speech_duration = VAD_MIN_SPEECH_SECS;
    config.silero_vad.max_speech_duration = VAD_MAX_SPEECH_SECS;
    config.silero_vad.window_size = WINDOW_SIZE as i32;
    config.sample_rate = SAMPLE_RATE;
    config.num_threads = 1;
    VoiceActivityDetector::create(&config, 20.0)
        .ok_or_else(|| "无法加载 Silero VAD 模型：文件损坏或内存不足".to_string())
}

/// One listening round's audio state: the stream, the VAD and the transcript.
struct Capture {
    /// Dropping the stream stops the microphone — the field is held for that.
    _stream: cpal::Stream,
    resampler: Option<LinearResampler>,
    vad: VoiceActivityDetector,
    /// Samples of the current round: what the interim decode reads.
    buffer: Vec<f32>,
    /// How far into `buffer` the VAD has been fed (a multiple of `WINDOW_SIZE`).
    offset: usize,
    speech_started: bool,
    last_decode: Instant,
    /// Committed text of the VAD segments that already finished this round.
    committed: String,
    /// The last interim text emitted, so an unchanged re-decode stays silent.
    last_partial: String,
}

impl Capture {
    fn open(
        app: &AppHandle,
        audio_tx: &Sender<Vec<f32>>,
        paths: &ModelPaths,
    ) -> Result<Self, String> {
        let vad = build_vad(paths)?;
        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .ok_or_else(|| "找不到可用的麦克风".to_string())?;
        let supported = device
            .default_input_config()
            .map_err(|e| format!("读取麦克风配置失败: {e}"))?;
        let sample_format = supported.sample_format();
        let channels = supported.channels() as usize;
        let mic_rate = supported.sample_rate() as i32;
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
        .map_err(|e| format!("打开麦克风失败: {e}"))?;
        stream
            .play()
            .map_err(|e| format!("启动麦克风失败: {e}"))?;

        let resampler = if mic_rate != SAMPLE_RATE {
            Some(
                LinearResampler::create(mic_rate, SAMPLE_RATE)
                    .ok_or_else(|| "无法创建重采样器".to_string())?,
            )
        } else {
            None
        };

        Ok(Self {
            _stream: stream,
            resampler,
            vad,
            buffer: Vec::new(),
            offset: 0,
            speech_started: false,
            last_decode: Instant::now(),
            committed: String::new(),
            last_partial: String::new(),
        })
    }

    /// Fold one microphone chunk in: feed the VAD, emit interim text while a
    /// sentence is being spoken, and commit the text of each finished segment.
    fn process(&mut self, app: &AppHandle, recognizer: &OfflineRecognizer, samples: Vec<f32>) {
        match &self.resampler {
            Some(resampler) => {
                let resampled = resampler.resample(&samples, false);
                self.buffer.extend_from_slice(&resampled);
            }
            None => self.buffer.extend_from_slice(&samples),
        }

        // Feed the VAD a window at a time (the upstream example's loop).
        while self.offset + WINDOW_SIZE <= self.buffer.len() {
            let window = &self.buffer[self.offset..self.offset + WINDOW_SIZE];
            if rms(window) >= NOISE_FLOOR_RMS {
                self.vad.accept_waveform(window);
            } else {
                // Below the noise floor: hand the VAD silence instead of the
                // hiss, so its timeline stays continuous but never opens a
                // segment on a fan or a mic's own noise.
                self.vad.accept_waveform(&SILENCE);
            }
            if !self.speech_started && self.vad.detected() {
                self.speech_started = true;
                self.last_decode = Instant::now();
            }
            self.offset += WINDOW_SIZE;
        }

        // No speech yet: keep only the newest 10 windows — enough context for
        // the VAD to notice a start, instead of a buffer that grows forever.
        if !self.speech_started && self.buffer.len() > 10 * WINDOW_SIZE {
            let trim = self.buffer.len() - 10 * WINDOW_SIZE;
            self.offset = self.offset.saturating_sub(trim);
            self.buffer.drain(..trim);
        }

        // Interim text while the sentence is still being spoken: SenseVoice is
        // offline, so the growing buffer is re-decoded (the example's
        // "simulated streaming").
        if self.speech_started && self.last_decode.elapsed() >= INTERIM_INTERVAL {
            self.last_decode = Instant::now();
            let text = transcribe(recognizer, &self.buffer);
            if !text.is_empty() && text != self.last_partial {
                self.last_partial = text.clone();
                let full = join_transcript(&self.committed, &text);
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

        // Completed VAD segments — a pause (min_silence) or the 8 s cap: decode
        // once for the final text and commit it.
        while !self.vad.is_empty() {
            let Some(segment) = self.vad.front() else { break };
            self.vad.pop();
            let text = transcribe(recognizer, segment.samples());
            if !text.is_empty() {
                self.committed = join_transcript(&self.committed, &text);
            }
            events::emit(
                app,
                events::ASR_TEXT,
                AsrText {
                    text: self.committed.clone(),
                    is_final: true,
                },
            );
            self.buffer.clear();
            self.offset = 0;
            self.speech_started = false;
            self.last_partial.clear();
        }
    }
}

/// What the capsule needs to hear about: only errors after which the stream is
/// no longer delivering audio. An xrun (a buffer over/underrun — one callback
/// was late, a few ms of audio dropped) or a route change leaves the stream
/// running and the next chunk arriving, so those go to the daily log instead
/// of the capsule's error line.
fn stream_error_handler(app: &AppHandle) -> impl FnMut(cpal::Error) + Send + 'static {
    let app = app.clone();
    // Xruns can arrive in bursts; one log line per ten seconds is enough to
    // see the device is glitching without flooding the daily log.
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

/// One line in the dated app log (`AppLogger` lives in `AppState`).
fn log_warn(app: &AppHandle, message: &str) {
    if let Some(state) = app.try_state::<crate::state::AppState>() {
        crate::util::lock_recover(&state.logger).log("WARN", message);
    }
}

/// Average interleaved frames down to one mono channel.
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

fn transcribe(recognizer: &OfflineRecognizer, samples: &[f32]) -> String {
    if samples.is_empty() {
        return String::new();
    }
    let stream = recognizer.create_stream();
    stream.accept_waveform(SAMPLE_RATE, samples);
    recognizer.decode(&stream);
    let text = stream
        .get_result()
        .map(|result| result.text.trim().to_string())
        .unwrap_or_default();
    // A noise burst can come back as a lone 「。」 or 「，」 — no letters, no
    // digits. That is not text: it must neither show a line nor arm a send or
    // a barge-in.
    if meaningful_chars(&text) == 0 {
        return String::new();
    }
    text
}

/// Letters and digits in any script — what makes decoded text speech.
/// Punctuation and whitespace do not count.
pub(crate) fn meaningful_chars(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphanumeric()).count()
}

/// Root-mean-square of a window of samples — the noise-floor gate.
fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f32 = samples.iter().map(|s| s * s).sum();
    (sum / samples.len() as f32).sqrt()
}

/// Joins the committed transcript with the next decoded piece: a space only
/// between two Latin words — never before punctuation, never between CJK
/// characters (punctuation, kana and Hangul count as CJK for that test).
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
        0x3000..=0x303F   // CJK symbols and punctuation
            | 0x3040..=0x30FF // kana
            | 0x3400..=0x9FFF // unified ideographs
            | 0xAC00..=0xD7AF // Hangul
            | 0xF900..=0xFAFF // compatibility ideographs
            | 0xFF00..=0xFFEF // half-width and full-width forms
    )
}

/// Punctuation that closes the previous sentence or word — it never takes a
/// space in front of it.
fn is_closing_punct(c: char) -> bool {
    c.is_ascii_punctuation()
        || matches!(
            c,
            '，' | '。' | '！' | '？' | '、' | '；' | '：' | '）' | '》' | '”' | '’'
        )
}

#[cfg(test)]
mod tests {
    use super::{join_transcript, meaningful_chars, rms, NOISE_FLOOR_RMS};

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
        // -60 dBFS hiss (amplitude 0.001) sits below the floor, a -30 dBFS
        // tone (amplitude 0.032) above it.
        let hiss: Vec<f32> = (0..512)
            .map(|i| 0.001 * ((i as f32) * 0.3).sin())
            .collect();
        assert!(rms(&hiss) < NOISE_FLOOR_RMS);
        let speech = [0.032f32; 512];
        assert!(rms(&speech) >= NOISE_FLOOR_RMS);
        assert_eq!(rms(&[]), 0.0);
    }
}
