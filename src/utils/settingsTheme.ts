import type { GlassEffect, Palette, VoiceConfig, VoiceInputConfig } from "../types";
import type { MessageKey } from "../i18n";

export const PALETTES: { id: Palette; labelKey: MessageKey }[] = [
  { id: "default", labelKey: "settings.appearance.paletteDefault" },
  { id: "cream", labelKey: "settings.appearance.paletteCream" },
  { id: "macaron", labelKey: "settings.appearance.paletteMacaron" },
];

/** Image formats the backend accepts for a chat background (`background.rs`). */
export const CHAT_BACKGROUND_EXTENSIONS = ["png", "jpg", "jpeg", "webp", "gif", "bmp"];

/**
 * Frosted-glass strengths. `off` is the default — the opaque "faux glass" band
 * with no blur at all — and `standard` is the design's own blur (20px), which
 * `lib.rs` stamps into a config that predates that default. The block the
 * attribute selects lives in `src/App.css` (`[data-glass="..."]`).
 */
export const GLASS_LEVELS: { id: GlassEffect; labelKey: MessageKey }[] = [
  { id: "off", labelKey: "settings.appearance.glassOff" },
  { id: "subtle", labelKey: "settings.appearance.glassSubtle" },
  { id: "standard", labelKey: "settings.appearance.glassStandard" },
  { id: "strong", labelKey: "settings.appearance.glassStrong" },
];

/**
 * Voice warmth tiers (Settings → System). Three steps, not a 0–100 slider: the
 * top of a slider is exactly the gushing voice this layer exists to remove.
 */
export const VOICE_INTENSITIES: NonNullable<VoiceConfig["intensity"]>[] = [
  "restrained",
  "natural",
  "warm",
];

export const VOICE_INTENSITY_LABELS: Record<NonNullable<VoiceConfig["intensity"]>, MessageKey> = {
  restrained: "settings.system.voiceRestrained",
  natural: "settings.system.voiceNatural",
  warm: "settings.system.voiceWarm",
};

/** Mood presets, and `""` = render no mood line at all. */
export const VOICE_MOODS: NonNullable<VoiceConfig["mood"]>[] = [
  "",
  "calm",
  "warm",
  "cheerful",
  "low",
  "focused",
];

export const VOICE_MOOD_LABELS: Record<NonNullable<VoiceConfig["mood"]>, MessageKey> = {
  "": "settings.system.voiceMoodNone",
  calm: "settings.system.voiceMoodCalm",
  warm: "settings.system.voiceMoodWarm",
  cheerful: "settings.system.voiceMoodCheerful",
  low: "settings.system.voiceMoodLow",
  focused: "settings.system.voiceMoodFocused",
};

/**
 * SenseVoice language hints (Settings → System → 语音输入). `auto` lets the
 * model decide from the audio; the rest pin one language, which helps short or
 * noisy dictation.
 */
export const VOICE_INPUT_LANGUAGES: NonNullable<VoiceInputConfig["language"]>[] = [
  "auto",
  "zh",
  "en",
  "ja",
  "ko",
  "yue",
];

export const VOICE_INPUT_LANGUAGE_LABELS: Record<
  NonNullable<VoiceInputConfig["language"]>,
  MessageKey
> = {
  auto: "settings.voice.languageAuto",
  zh: "settings.voice.languageZh",
  en: "settings.voice.languageEn",
  ja: "settings.voice.languageJa",
  ko: "settings.voice.languageKo",
  yue: "settings.voice.languageYue",
};
