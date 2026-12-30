import type { AppConfig, ModelMetadata, ModelSettings, RequestHeader } from "../types";
import type { MessageKey } from "../i18n";
import { openUrl } from "@tauri-apps/plugin-opener";

export const defaultConfig: AppConfig = {
  api_base_url: "https://api.openai.com/v1",
  api_key: "",
  model: "gpt-4o-mini",
  model_catalog: ["gpt-4o-mini"],
  model_context_lengths: {},
  model_settings: {},
  system_message: "",
  security: { user_injection_check: true, user_injection_threshold: 256 },
  backup: {
    target: "local",
    local_dir: "",
    webdav: {
      url: "",
      username: "",
      password: "",
      remote_dir: "rabbit-chat-studio",
      allow_insecure_http: false,
    },
    keep: null,
    auto_hours: null,
  },
  providers: [],
  logger_output: "file",
  self_evolution_mode: false,
};

export function mergeModels(current: string[] | undefined, incoming: string[]): string[] {
  const merged = [...(current ?? []), ...incoming]
    .map((m) => m.trim())
    .filter(Boolean);
  return Array.from(new Set(merged));
}

/**
 * Tools that self-evolution mode owns. The assistant needs `file_actions` to
 * edit its own skills and `memory` to record what it learned, so enabling the
 * mode switches them on and they cannot be switched off again while it is on.
 * The backend enforces the same invariant (`AppConfig::effective_tools`).
 */
export const SELF_EVOLUTION_REQUIRED_TOOLS = ["file_actions", "memory"];

/**
 * Apply the self-evolution invariant to a tool selection: the two required
 * tools are added when the mode is on. Turning the mode off leaves the
 * selection alone — the tools simply become optional again.
 */
export function withSelfEvolutionTools(
  tools: string[] | undefined,
  selfEvolution: boolean
): string[] {
  const current = tools ?? [];
  if (!selfEvolution) return current;
  const next = [...current];
  for (const tool of SELF_EVOLUTION_REQUIRED_TOOLS) {
    if (!next.includes(tool)) next.push(tool);
  }
  return next;
}

export function updateModelSettings(
  settings: ModelSettings | undefined,
  patch: Partial<ModelSettings>
): ModelSettings {
  return { ...(settings ?? {}), ...patch };
}

/**
 * Header rows are edited as a list; blank rows are dropped and names trimmed
 * on save, so a half-typed entry never reaches the backend.
 */
export function normalizeCustomHeaders(headers: RequestHeader[] | undefined): RequestHeader[] {
  return (headers ?? [])
    .map((header) => ({ name: header.name.trim(), value: header.value }))
    .filter((header) => header.name.length > 0);
}

/** A blank conversation-id header name means "use the default". */
export function normalizeConversationHeader(name: string | undefined): string | undefined {
  const trimmed = name?.trim();
  return trimmed ? trimmed : undefined;
}

/**
 * Turn-guard fields (rounds / tool calls / failure limit) are whole numbers
 * where `0` means "no limit". An empty box clears the override so the backend
 * default applies; anything unparsable is treated the same way.
 */
export function parseLimitInput(value: string): number | undefined {
  if (value.trim() === "") return undefined;
  const parsed = Math.floor(Number(value));
  return Number.isFinite(parsed) && parsed >= 0 ? parsed : undefined;
}

export const SETTINGS_SECTIONS: { id: string; labelKey: MessageKey }[] = [
  { id: "appearance", labelKey: "settings.sections.appearance" },
  { id: "api", labelKey: "settings.sections.api" },
  // Security check lives at the end of the API & Model section as a sub-block.
  { id: "system", labelKey: "settings.sections.system" },
  { id: "voice", labelKey: "settings.sections.voice" },
  // Advanced, backup and debug are one merged group on the page (a single
  // `<section id="settings-section-advanced">`), so the nav offers one entry.
  { id: "advanced", labelKey: "settings.sections.advanced" },
  { id: "about", labelKey: "settings.sections.about" },
];

/**
 * Capability flags shown as badges for the selected model, in display order.
 * The labels come from `config.model_metadata` (see `fetch_model_metadata`).
 */
export const CAPABILITY_FLAGS: { flag: keyof ModelMetadata; labelKey: MessageKey }[] = [
  { flag: "supports_tools", labelKey: "settings.api.capabilityTools" },
  { flag: "supports_reasoning", labelKey: "settings.api.capabilityReasoning" },
  { flag: "supports_vision", labelKey: "settings.api.capabilityVision" },
  { flag: "supports_files", labelKey: "settings.api.capabilityFiles" },
  { flag: "supports_audio", labelKey: "settings.api.capabilityAudio" },
  { flag: "open_weights", labelKey: "settings.api.capabilityOpenWeights" },
];

export const EXTERNAL_LINKS = {
  website: "https://xlbbb-cn.github.io/ai-chat/",
  github: "https://github.com/xlbbb-cn/ai-chat",
};

export async function openExternalUrl(url: string): Promise<void> {
  try {
    await openUrl(url);
  } catch (error) {
    console.error("open external url failed", error);
  }
}

/** Compact token count for capability badges: `128K`, `1M`, `512`. */
export function formatTokenCount(tokens: number): string {
  if (tokens >= 1_000_000) return `${Math.round(tokens / 100_000) / 10}M`;
  if (tokens >= 1_000) return `${Math.round(tokens / 1_000)}K`;
  return String(tokens);
}
