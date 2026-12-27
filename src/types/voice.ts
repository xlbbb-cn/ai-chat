/**
 * Local voice dictation (`crate::asr`): the SenseVoice model set on disk and
 * the events the engine emits while the voice capsule listens.
 */

/** One file of the SenseVoice set (`<app_data>/env/asr/<name>`). */
export interface AsrModelFileStatus {
  name: string;
  /** Expected size in bytes — checked on download and before every start. */
  bytes: number;
  ready: boolean;
}

/** `asr_model_status`: what the Settings row and the capsule show. */
export interface AsrModelStatus {
  /** Directory the files live in (and where the download writes them). */
  dir: string;
  /** Every file present with the expected size. */
  installed: boolean;
  /** Sum of the expected sizes — the download size in bytes. */
  total_bytes: number;
  files: AsrModelFileStatus[];
  /** A download is running right now. */
  downloading: boolean;
  /** The engine thread is alive: the model is loaded (listening or paused). */
  running: boolean;
  /** Shared `py313` venv exists (Python deps are ensured on download/start). */
  python_ready?: boolean;
}

/** `asr-text`: the transcript of the current listening round. */
export interface AsrTextPayload {
  /** Committed text of finished VAD segments plus the interim text. */
  text: string;
  /** A VAD segment boundary — `text` is complete for that utterance. */
  is_final: boolean;
}

/** `asr-error`: the local engine cannot run (no microphone, model load failure). */
export interface AsrErrorPayload {
  message: string;
}

/** `asr-state`: model loading state of the local dictation engine. */
export interface AsrStatePayload {
  /** `initializing` while a fresh engine thread loads Python + SenseVoice, `ready` when listening. */
  state: "initializing" | "ready";
}

/** `tts_status`: MOSS-TTS-Nano model set and shared Python readiness. */
export interface TtsModelStatus {
  dir: string;
  installed: boolean;
  total_bytes: number;
  files: AsrModelFileStatus[];
  downloading: boolean;
  python_ready: boolean;
}

/** `tts_voices`: one built-in preset voice from the manifest. */
export interface TtsVoiceInfo {
  id: string;
  group: string;
}

/** `tts-model-progress`: byte progress of one model file. */
export interface TtsModelProgress {
  file: string;
  downloaded: number;
  total: number;
  index: number;
  count: number;
}

/** `tts-state`: model loading state of the local speech-synthesis worker. */
export interface TtsStatePayload {
  /** `loading` while the worker loads its ONNX sessions, `ready` when synthesis can run. */
  state: "loading" | "ready";
}

/** `speech-env-progress`: shared Python venv / pip dependency setup stage. */
export interface SpeechEnvProgress {
  stage: string;
  percent: number;
  message: string;
}

/** `asr-model-progress`: one chunk of one model file. */
export interface AsrModelProgress {
  file: string;
  /** Bytes written for this file so far. */
  downloaded: number;
  /** Expected size of this file in bytes. */
  total: number;
  /** 0-based position of the file in the set, and the set's size. */
  index: number;
  count: number;
}
