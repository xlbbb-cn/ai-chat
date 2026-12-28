import {
  invoke,
} from "@tauri-apps/api/core";
import type {
  AppConfig,
  ChatBackground,
  InstanceInfo,
  ModelMetadata,
  GlassEffect,
  RequestHeader,
} from "../types";

export async function getConfig(): Promise<AppConfig> {
  return invoke("get_config");
}

/**
 * Copy the photo the user picked into `<app_data>/backgrounds/` and make it the
 * chat transcript background.
 *
 * The choice is persisted immediately (the background row is a preference, not
 * a staged Settings field), and the previous photo is deleted once the new path
 * is stored. Returns the app-data-relative path plus a `data:` URL for the
 * preview.
 */
export async function setChatBackground(
  sourcePath: string,
): Promise<ChatBackground> {
  return invoke("set_chat_background", { sourcePath });
}

/**
 * Use the wallpaper bundled with the app. The bytes are embedded in the
 * backend, so this needs no file picker and works on a fresh install.
 */
export async function useDefaultChatBackground(): Promise<ChatBackground> {
  return invoke("use_default_chat_background");
}

/** Remove the stored background photo: config field first, then the file. */
export async function clearChatBackground(): Promise<void> {
  return invoke("clear_chat_background");
}

/**
 * The stored background as a `data:` URL, or `null` when none is configured or
 * the file has gone missing (for example a backup restored without its folder).
 */
export async function readChatBackground(): Promise<string | null> {
  return invoke("read_chat_background");
}

/**
 * Which window the backend is: the primary that owns the shared config, or a
 * shadow running on a temporary copy for this window only.
 */
export async function getInstanceInfo(): Promise<InstanceInfo> {
  return invoke("get_instance_info");
}

/**
 * Whether the running binary is a debug build (`debug_assertions`). The backend
 * logger writes nothing in a release build, so Settings → Debug hides the
 * log-output switch there (`is_debug_build` in `src-tauri/src/logger.rs`).
 */
export async function isDebugBuild(): Promise<boolean> {
  return invoke("is_debug_build");
}

export async function confirmCommand(
  requestId: string,
  confirmed: boolean,
  opts?: { username?: string; password?: string },
): Promise<void> {
  return invoke("confirm_command", {
    requestId,
    confirmed,
    username: opts?.username,
    password: opts?.password,
  });
}

export async function saveConfig(config: AppConfig): Promise<void> {
  return invoke("save_config", { config });
}

/**
 * The active workspace's personality definition
 * (`<workspace>/.data/soul.md`). A workspace that never set one reads as the
 * empty string.
 */
export async function readSoul(): Promise<string> {
  return invoke("read_soul");
}

/** Write the personality definition; blank content deletes the file. */
export async function saveSoul(content: string): Promise<void> {
  return invoke("save_soul", { content });
}

/**
 * Store (or clear with `null`) the context window for one model id.
 *
 * Shared per model: every sub-agent that runs the model uses the same value.
 * Clearing it falls back to the built-in default (128K for sub-agents).
 */
export async function setModelContextLength(
  model: string,
  contextLength: number | null,
): Promise<void> {
  return invoke("set_model_context_length", { model, contextLength });
}

/**
 * Apply the window-level backdrop behind a frosted-glass level.
 *
 * The desktop seen through the window is blurred by the compositor, not by CSS:
 * Mica on Windows 11, Acrylic on Windows 10, an `NSVisualEffectView` sheet
 * behind the frame on macOS. Returns the kind now in effect, or `null` when the
 * platform has no backdrop — the caller writes it to `<html data-vibrancy>`,
 * which is the only switch that turns the translucent window tokens on
 * (`src/App.css`). A `null` answer therefore keeps the app on its opaque canvas
 * rather than over a raw, unblurred desktop.
 */
export async function setWindowVibrancy(
  level: GlassEffect,
  dark: boolean,
): Promise<WindowVibrancy | null> {
  return invoke("set_window_vibrancy", { level, dark });
}

/** Native backdrop actually applied to the window. */
export type WindowVibrancy = "mica" | "acrylic" | "vibrancy";

/**
 * One entry of the remote `/models` listing.
 * `context_length` is only present when the provider reports a context
 * window (OpenRouter, Groq, vLLM, LM Studio…); OpenAI's own endpoint
 * does not — set it manually in Settings in that case.
 */
export interface RemoteModel {
  id: string;
  context_length?: number;
}

/**
 * Ask an endpoint for its `/models` listing.
 *
 * The settings panel passes the values currently in its form, so an API key can
 * be tried before it is saved; omitting them falls back to the saved config.
 * Nothing is written back either way.
 *
 * `modelPatterns` carries a provider profile's routing patterns: with a usable
 * one the backend returns only the ids they match (`*` wildcards, the same
 * rules that route a request), so unrelated models never reach the provider
 * card or the model list. Omit it (or pass blanks) to get the whole listing.
 */
export async function fetchModels(endpoint?: {
  apiBaseUrl?: string;
  apiKey?: string;
  customHeaders?: RequestHeader[];
  modelPatterns?: string[];
}): Promise<RemoteModel[]> {
  return invoke("fetch_models", {
    apiBaseUrl: endpoint?.apiBaseUrl ?? null,
    apiKey: endpoint?.apiKey ?? null,
    customHeaders: endpoint?.customHeaders ?? null,
    modelPatterns: endpoint?.modelPatterns ?? null,
  });
}

/**
 * Model capability catalogue (tools / reasoning / vision / files, context
 * windows, max output, thinking depths …) from the file compiled into the app
 * (`src-tauri/llm_meta/model-meta.json`). No network request is made.
 * Entries are returned unfiltered — match them against the remote model ids
 * with `matchModelCatalog` from `utils/modelMetadata`.
 *
 * `force` is accepted for compatibility and ignored: there is nothing to
 * refresh, the answer is always the data this build was compiled with.
 */
export async function fetchModelMetadata(
  force = false,
): Promise<ModelMetadata[]> {
  return invoke("fetch_model_metadata", { force });
}

/**
 * Ids of the backend model-provider adapters (`src-tauri/src/providers/`),
 * in match order. The Settings panel builds its per-model override dropdown
 * from this list — the backend registry is the only source of adapter names.
 */
export async function providerAdapterIds(): Promise<string[]> {
  return invoke("provider_adapter_ids");
}

/**
 * The model a conversation is pinned to — the one its first turn froze, or
 * `null` when it never sent one.
 *
 * Used to restore a conversation reopened after a restart: the picker's value is
 * per-window state, so without the recorded model the conversation would answer
 * with the global default and read as a mid-session switch (which the pin rule
 * forbids and the un-pinned rule compacts for).
 */
export async function getSessionModel(
  sessionId: string,
): Promise<string | null> {
  return invoke("get_session_model", { sessionId });
}
