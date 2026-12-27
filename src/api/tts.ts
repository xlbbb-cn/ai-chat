import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  SpeechEnvProgress,
  TtsModelProgress,
  TtsModelStatus,
  TtsStatePayload,
  TtsVoiceInfo,
} from "../types";

/** MOSS-TTS-Nano model files and shared Python runtime readiness. */
export function ttsStatus(): Promise<TtsModelStatus> {
  return invoke("tts_status");
}

/** Download missing ONNX weights (~725 MB) and prepare `py313` dependencies. */
export function downloadTtsModel(): Promise<void> {
  return invoke("tts_download_model");
}

/**
 * Synthesize one sentence to a 16 kHz-aligned 48 kHz stereo WAV buffer.
 * Invoking several sentences concurrently is fine: the backend runs them
 * FIFO on one warm Python worker and each call resolves with its own WAV.
 */
export function ttsSpeak(text: string, voice: string, cpuThreads?: number): Promise<ArrayBuffer> {
  return invoke<ArrayBuffer>("tts_speak", { text, voice, cpuThreads });
}

/** Abort the in-flight sentence and drop queued sentences (keeps model warm). */
export function ttsCancel(): Promise<void> {
  return invoke("tts_cancel");
}

/** The 18 built-in preset voices from the manifest. */
export function ttsVoices(): Promise<TtsVoiceInfo[]> {
  return invoke("tts_voices");
}

export function onTtsModelProgress(cb: (payload: TtsModelProgress) => void): Promise<UnlistenFn> {
  return listen<TtsModelProgress>("tts-model-progress", (event) => cb(event.payload));
}

/** Model state of the TTS worker: `loading` while it loads ONNX sessions, then `ready`. */
export function onTtsState(cb: (payload: TtsStatePayload) => void): Promise<UnlistenFn> {
  return listen<TtsStatePayload>("tts-state", (event) => cb(event.payload));
}

export function onSpeechEnvProgress(cb: (payload: SpeechEnvProgress) => void): Promise<UnlistenFn> {
  return listen<SpeechEnvProgress>("speech-env-progress", (event) => cb(event.payload));
}
