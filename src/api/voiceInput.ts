import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AsrErrorPayload,
  AsrModelProgress,
  AsrModelStatus,
  AsrStatePayload,
  AsrTextPayload,
  SpeechEnvProgress,
} from "../types";

/** Shrink the main window into the top-centred voice capsule and focus it. */
export function enterVoiceBar(glassLevel: string, dark: boolean): Promise<void> {
  return invoke("enter_voice_bar", { glassLevel, dark });
}

/** Resize the capsule height as its live content grows; stays top-centred. */
export function resizeVoiceBar(height: number): Promise<void> {
  return invoke("resize_voice_bar", { height });
}

/** Restore full window geometry, shadow and native backdrop; returns vibrancy kind. */
export function exitVoiceBar(): Promise<string | null> {
  return invoke("exit_voice_bar");
}

/**
 * Open a listening round on the configured engine (`voice_input.engine`):
 * the local SenseVoice engine, or the OS dictation adapters (Windows Win+H /
 * macOS `startDictation:`).
 */
export function startVoiceDictation(): Promise<void> {
  return invoke("start_voice_dictation");
}

/** Close the listening round that `startVoiceDictation` opened. */
export function stopVoiceDictation(): Promise<void> {
  return invoke("stop_voice_dictation");
}

// ─── Local SenseVoice engine (`crate::asr`) ─────────────────────────────────

/** Where the SenseVoice model set stands: installed, downloading, engine alive. */
export function asrModelStatus(): Promise<AsrModelStatus> {
  return invoke("asr_model_status");
}

/**
 * Download the missing model files (≈230 MB) from the official URLs. Progress
 * arrives as `asr-model-progress`; resolves once the whole set is in place.
 */
export function downloadAsrModel(): Promise<void> {
  return invoke("asr_download_model");
}

/** Interim / final transcript of the local dictation round. */
export function onAsrText(cb: (payload: AsrTextPayload) => void): Promise<UnlistenFn> {
  return listen<AsrTextPayload>("asr-text", (event) => cb(event.payload));
}

/** The local engine failed (no microphone, model load failure, device lost). */
export function onAsrError(cb: (payload: AsrErrorPayload) => void): Promise<UnlistenFn> {
  return listen<AsrErrorPayload>("asr-error", (event) => cb(event.payload));
}

/** Model state of the local dictation engine: `initializing` while it loads, then `ready`. */
export function onAsrState(cb: (payload: AsrStatePayload) => void): Promise<UnlistenFn> {
  return listen<AsrStatePayload>("asr-state", (event) => cb(event.payload));
}

/** Byte progress of the on-demand model download. */
export function onAsrModelProgress(
  cb: (payload: AsrModelProgress) => void,
): Promise<UnlistenFn> {
  return listen<AsrModelProgress>("asr-model-progress", (event) => cb(event.payload));
}

/** Shared Python venv / pip dependency setup stage of the ASR runtime. */
export function onSpeechEnvProgress(
  cb: (payload: SpeechEnvProgress) => void,
): Promise<UnlistenFn> {
  return listen<SpeechEnvProgress>("speech-env-progress", (event) => cb(event.payload));
}
