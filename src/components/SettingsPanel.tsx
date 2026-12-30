import { useState, useEffect, useRef } from "react";
import { asrModelStatus, backupAutoStatus, backupList, backupRestoreRemote, backupRunNow, backupTestConnection, clearChatBackground, clearLogs, compactDatabase, downloadAsrModel, fetchModels, fetchModelMetadata, getAppVersion, getConfig, getInstanceInfo, isDebugBuild, onAsrModelProgress, onSpeechEnvProgress, providerAdapterIds, readSoul, saveConfig, saveSoul, setChatBackground, useDefaultChatBackground, type AutoBackupStatus, type BackupFileInfo } from "../api";
import type { AppConfig, AsrModelProgress, AsrModelStatus, BackupConfig, GlassEffect, ModelMetadata, Palette, ProviderProfile, RequestHeader, SpeechEnvProgress, VoiceConfig, VoiceInputConfig, WebDavTarget } from "../types";
import { CAPABILITY_FLAGS, EXTERNAL_LINKS, SETTINGS_SECTIONS, defaultConfig, formatTokenCount, mergeModels, normalizeConversationHeader, normalizeCustomHeaders, openExternalUrl, parseLimitInput, updateModelSettings, withSelfEvolutionTools } from "../utils/settingsModels";
import { CHAT_BACKGROUND_EXTENSIONS, GLASS_LEVELS, PALETTES, VOICE_INPUT_LANGUAGES, VOICE_INPUT_LANGUAGE_LABELS, VOICE_INTENSITIES, VOICE_INTENSITY_LABELS, VOICE_MOODS, VOICE_MOOD_LABELS } from "../utils/settingsTheme";
import { LOCALE_LABELS, LOCALES, useI18n, type Locale } from "../i18n";
import { matchModelCatalog } from "../utils/modelMetadata";
import { formatBytes } from "../utils/format";
import { mergeConfigSave } from "../configSave";
import { FontAwesomeIcon, faCaretDown, faCheck, faImages, faSpinner, faXmark } from "../icons";
import { confirm as confirmDialog, open as openDialog } from "@tauri-apps/plugin-dialog";
import { listen } from "@tauri-apps/api/event";
import { PromptEditorModal } from "./PromptEditorModal";
import { MonitorPanel } from "./MonitorPanel";
import { SecurityCheckCard } from "./SecurityCheckCard";
import { MemoryPanel } from "./MemoryPanel";
import { Portal } from "./Portal";
import { Dropdown } from "./Dropdown";
import { UpdatePanel } from "./UpdatePanel";
import { ShortcutRecorder } from "./ShortcutRecorder";
import { DEFAULT_MIC_SHORTCUT } from "../utils/shortcut";
import "./SettingsPanel.css";

interface Props {
  onClose: () => void;
  onConfigSaved?: (config: AppConfig) => void;
  onThemePreview?: (theme: "auto" | "light" | "dark" | undefined) => void;
  onPalettePreview?: (palette: Palette) => void;
  onGlassPreview?: (glass: GlassEffect) => void;
  /** Blob URL of the current chat background, for the row's thumbnail. */
  chatBackgroundUrl?: string | null;
  /** The config names a photo whose file could not be read. */
  chatBackgroundMissing?: boolean;
  /** Apply a newly picked photo (`data:` URL) or clear it (`null`) live. */
  onChatBackgroundPreview?: (dataUrl: string | null) => void;
  sessionId?: string;
  /** A turn is streaming — the interaction monitor waits for it to finish. */
  turnActive?: boolean;
}

/**
 * Colour schemes offered next to the light / dark mode. Each one ships a
 * light and a dark token set — the swatch shows its light variant.
 */

export function SettingsPanel({ onClose, onConfigSaved, onThemePreview, onPalettePreview, onGlassPreview, chatBackgroundUrl, chatBackgroundMissing, onChatBackgroundPreview, sessionId, turnActive = false }: Props) {
  const { t, locale, setLocale } = useI18n();
  const [config, setConfig] = useState<AppConfig>(defaultConfig);
  // The voice block is a group of fields saved together; `config.voice` may be
  // absent (an old `config.json`, the local default) and every read below
  // falls back to the backend's own default, which is enabled / natural.
  const voice = config.voice ?? {};
  const patchVoice = (patch: Partial<VoiceConfig>) =>
    setConfig((prev) => ({ ...prev, voice: { ...(prev.voice ?? {}), ...patch } }));
  // Voice input engine for the titlebar capsule (`config.voice_input`):
  // `local` = SenseVoice in process, `system` = the OS dictation adapters.
  // Missing on an old `config.json`; every read falls back to `local` / `auto`.
  const voiceInput = config.voice_input ?? {};
  const patchVoiceInput = (patch: Partial<VoiceInputConfig>) =>
    setConfig((prev) => ({ ...prev, voice_input: { ...(prev.voice_input ?? {}), ...patch } }));
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  /**
   * Log maintenance. `clearLogs` drops every request/interaction row (all
   * sessions — history is untouched), `compactDatabase` applies the retention
   * window, rewrites oversized payloads and VACUUMs. Both are immediate, like
   * the Monitor's own buttons, so this is only a double-click guard.
   */
  const [dbMaintenance, setDbMaintenance] = useState<"idle" | "clearing" | "compacting">("idle");
  const [dbMaintenanceStatus, setDbMaintenanceStatus] = useState("");
  const [dbMaintenanceError, setDbMaintenanceError] = useState<string | null>(null);
  const [loadingModels, setLoadingModels] = useState(false);
  const [modelsError, setModelsError] = useState<string | null>(null);
  const [metadataError, setMetadataError] = useState<string | null>(null);
  const [metadataSummary, setMetadataSummary] = useState<{ matched: number; total: number } | null>(null);
  const [manualModel, setManualModel] = useState("");
  const [advancedOpen, setAdvancedOpen] = useState(true);
  /**
   * One prompt editor, two targets: the system message (a config field) and
   * the personality file (`<workspace>/.data/soul.md`). They share the layout —
   * a Markdown column plus a live preview — because a personality definition is
   * prose of exactly the same shape, and a second editor would drift from it.
   */
  const [promptEditor, setPromptEditor] = useState<"system" | "soul" | null>(null);
  const [promptDraft, setPromptDraft] = useState("");
  const [promptSaving, setPromptSaving] = useState(false);
  /** The personality definition, staged here and written by "Save Changes". */
  const [soul, setSoul] = useState("");
  /** What the file currently holds, so an untouched field is never rewritten. */
  const soulSaved = useRef("");
  const [chatBackgroundBusy, setChatBackgroundBusy] = useState(false);
  const [chatBackgroundError, setChatBackgroundError] = useState<string | null>(null);
  const [showMonitor, setShowMonitor] = useState(false);
  const [showMemoryMonitor, setShowMemoryMonitor] = useState(false);
  const [showUpdatePanel, setShowUpdatePanel] = useState(false);
  const [appVersion, setAppVersion] = useState("");
  const [debugBuild, setDebugBuild] = useState(false);
  // Adapter ids come from the backend registry over IPC, so a provider adapter
  // added on the Rust side appears in the override dropdown with no frontend
  // change.
  const [adapterIds, setAdapterIds] = useState<string[]>([]);
  /** A second instance: this window's settings live in a temporary copy that
   *  is deleted when it closes (`instance.rs`), so `Save Changes` here is
   *  durable only until the next launch. */
  const [shadow, setShadow] = useState(false);
  const contentRef = useRef<HTMLDivElement | null>(null);
  const [activeSection, setActiveSection] = useState<string>(SETTINGS_SECTIONS[0].id);

  function handleSectionScroll() {
    const container = contentRef.current;
    if (!container) return;
    const top = container.scrollTop + 140;
    let current: string = SETTINGS_SECTIONS[0].id;
    for (const section of SETTINGS_SECTIONS) {
      const el = document.getElementById(`settings-section-${section.id}`);
      if (el && el.offsetTop <= top) current = section.id;
    }
    setActiveSection(current);
  }

  function scrollToSection(id: string) {
    const container = contentRef.current;
    const el = document.getElementById(`settings-section-${id}`);
    if (container && el) container.scrollTo({ top: el.offsetTop - 28, behavior: "smooth" });
  }

  useEffect(() => {
    getAppVersion().then(setAppVersion).catch(console.error);
  }, []);

  // The log-output switch is only meaningful where the logger runs at all.
  useEffect(() => {
    isDebugBuild().then(setDebugBuild).catch(console.error);
  }, []);

  // Which window this is decides whether the page warns that a save will not
  // survive the next launch. The role never changes while the app runs, so one
  // read at mount is enough.
  useEffect(() => {
    getInstanceInfo()
      .then((info) => setShadow(info.role === "shadow"))
      .catch(console.error);
  }, []);

  useEffect(() => {
    getConfig()
      .then((cfg) => {
        const modelCatalog = mergeModels(cfg.model_catalog, [cfg.model]);
        setConfig({ ...cfg, model_catalog: modelCatalog, model_settings: cfg.model_settings ?? {} });
      })
      .catch(console.error);
  }, []);

  useEffect(() => {
    providerAdapterIds().then(setAdapterIds).catch(console.error);
  }, []);

  // The personality definition is a workspace file, not a config field, so it
  // is read on its own. `soulSaved` remembers what is on disk, which is what
  // keeps "Save Changes" from rewriting an untouched file (or recreating one
  // the user deliberately emptied).
  useEffect(() => {
    readSoul()
      .then((text) => {
        setSoul(text);
        soulSaved.current = text;
      })
      .catch(console.error);
  }, []);

  const modelCatalog = mergeModels(config.model_catalog, [config.model]);
  /** Capability metadata of the selected model, when it was matched. */
  const currentMetadata = config.model_metadata?.[config.model];
  const capabilityBadges = currentMetadata
    ? CAPABILITY_FLAGS.filter((capability) => currentMetadata[capability.flag]).map((capability) => ({
      key: capability.flag as string,
      label: t(capability.labelKey),
    }))
    : [];
  if (currentMetadata?.deprecated) {
    capabilityBadges.push({ key: "deprecated", label: t("settings.api.capabilityDeprecated") });
  }
  function addCustomHeader() {
    setConfig((prev) => ({
      ...prev,
      custom_headers: [...(prev.custom_headers ?? []), { name: "", value: "" }],
    }));
  }

  function updateCustomHeader(index: number, patch: Partial<RequestHeader>) {
    setConfig((prev) => {
      const headers = [...(prev.custom_headers ?? [])];
      if (!headers[index]) return prev;
      headers[index] = { ...headers[index], ...patch };
      return { ...prev, custom_headers: headers };
    });
  }

  function removeCustomHeader(index: number) {
    setConfig((prev) => ({
      ...prev,
      custom_headers: (prev.custom_headers ?? []).filter((_, i) => i !== index),
    }));
  }

  async function handleFetchModels() {
    setLoadingModels(true);
    setModelsError(null);
    setMetadataError(null);
    setMetadataSummary(null);
    try {
      // The capability catalogue is an independent public feed, so treat it as
      // best-effort: an unreachable mirror must never block the model list.
      const [remoteModels, metadataEntries] = await Promise.all([
        // Fetch with what the form holds, not what was last saved: an API key
        // can be tried (and its model list listed) before "Save Changes".
        fetchModels({
          apiBaseUrl: config.api_base_url,
          apiKey: config.api_key,
          customHeaders: normalizeCustomHeaders(config.custom_headers),
        }),
        fetchModelMetadata().catch((err) => {
          setMetadataError(String(err));
          return [] as ModelMetadata[];
        }),
      ]);

      const merged = mergeModels([], remoteModels.map((m) => m.id));

      // Names rarely line up exactly (gateway prefixes, date stamps, renames),
      // so match each remote id against the closest catalogue entry.
      const capabilities = matchModelCatalog(merged, metadataEntries);

      // Context windows the provider reported (OpenRouter, Groq, vLLM…) win;
      // the catalogue fills the gap for endpoints that report none.
      const providerLengths: Record<string, number> = {};
      for (const m of remoteModels) {
        if (m.context_length && m.context_length > 0) {
          providerLengths[m.id] = m.context_length;
        }
      }
      if (metadataEntries.length > 0) {
        setMetadataSummary({ matched: Object.keys(capabilities).length, total: merged.length });
      }

      setConfig((prev) => {
        const learned = { ...(prev.model_context_lengths ?? {}) };
        for (const [id, meta] of Object.entries(capabilities)) {
          if (meta.context_length && !learned[id]) learned[id] = meta.context_length;
        }
        return {
          ...prev,
          model_catalog: merged,
          model: merged.includes(prev.model) ? prev.model : (merged[0] ?? prev.model),
          model_context_lengths: { ...learned, ...providerLengths },
          // Keep previously learned capabilities when the catalogue was
          // unreachable, otherwise replace them with this refresh.
          model_metadata: Object.keys(capabilities).length ? capabilities : prev.model_metadata,
        };
      });
    } catch (err) {
      setModelsError(String(err));
    } finally {
      setLoadingModels(false);
    }
  }

  function handleAddManualModel() {
    const next = manualModel.trim();
    if (!next) return;
    const merged = mergeModels(config.model_catalog, [next]);
    setConfig((prev) => ({ ...prev, model_catalog: merged, model: next }));
    setManualModel("");
  }

  // ── Backup (Settings → Backup) ────────────────────────────────────────────
  // The form edits `config.backup`; "Test connection" sends those (possibly
  // unsaved) values, while "Back up now" / the list / Restore use the saved
  // config on the backend.
  const backup = config.backup ?? defaultConfig.backup!;
  const webdav = backup.webdav ?? defaultConfig.backup!.webdav;
  const [backupFiles, setBackupFiles] = useState<BackupFileInfo[]>([]);
  const [backupBusy, setBackupBusy] = useState<"" | "test" | "run" | "list" | "restore">("");
  const [backupNote, setBackupNote] = useState<string | null>(null);
  const [backupError, setBackupError] = useState<string | null>(null);

  function updateBackup(patch: Partial<BackupConfig>) {
    setConfig((prev) => ({
      ...prev,
      backup: { ...(prev.backup ?? defaultConfig.backup!), ...patch },
    }));
  }

  function updateWebDav(patch: Partial<WebDavTarget>) {
    setConfig((prev) => {
      const current = prev.backup ?? defaultConfig.backup!;
      return {
        ...prev,
        backup: { ...current, webdav: { ...current.webdav, ...patch } },
      };
    });
  }

  async function refreshBackupList() {
    setBackupBusy("list");
    setBackupError(null);
    try {
      setBackupFiles(await backupList());
    } catch (err) {
      setBackupError(String(err));
    } finally {
      setBackupBusy("");
    }
  }

  async function handleBackupTest() {
    setBackupBusy("test");
    setBackupError(null);
    setBackupNote(null);
    try {
      await backupTestConnection(config.backup);
      setBackupNote(t("settings.backup.testOk"));
    } catch (err) {
      setBackupError(String(err));
    } finally {
      setBackupBusy("");
    }
  }

  async function handleBackupNow() {
    setBackupBusy("run");
    setBackupError(null);
    setBackupNote(null);
    try {
      await backupRunNow();
      setBackupNote(t("settings.backup.runStarted"));
      // The export runs on a background task; give it a moment, then refresh.
      window.setTimeout(() => {
        void refreshBackupList();
      }, 2500);
    } catch (err) {
      setBackupError(String(err));
    } finally {
      setBackupBusy("");
    }
  }

  async function handleBackupRestore(key: string) {
    const confirmed = await confirmDialog(t("settings.backup.restoreConfirm", { key }), {
      title: t("settings.backup.restoreTitle"),
    });
    if (!confirmed) return;
    setBackupBusy("restore");
    setBackupError(null);
    setBackupNote(null);
    try {
      await backupRestoreRemote(key);
      setBackupNote(t("settings.backup.restoreDone"));
    } catch (err) {
      setBackupError(String(err));
    } finally {
      setBackupBusy("");
    }
  }

  const [autoStatus, setAutoStatus] = useState<AutoBackupStatus | null>(null);

  async function refreshAutoStatus() {
    try {
      setAutoStatus(await backupAutoStatus());
    } catch (err) {
      console.error(err);
    }
  }

  // The scheduler runs on the backend; its `backup-auto-done` event refreshes
  // the list and the last-run line without reopening the panel.
  useEffect(() => {
    void refreshAutoStatus();
    const unlisten = listen("backup-auto-done", () => {
      void refreshAutoStatus();
      void refreshBackupList();
    });
    return () => {
      unlisten.then((fn) => fn());
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // SenseVoice model set (Settings → System → 语音输入): status read once on
  // mount, byte progress streamed in while the on-demand download runs.
  const [asrStatus, setAsrStatus] = useState<AsrModelStatus | null>(null);
  const [asrProgress, setAsrProgress] = useState<AsrModelProgress | null>(null);
  const [asrDownloading, setAsrDownloading] = useState(false);
  const [asrDownloadError, setAsrDownloadError] = useState<string | null>(null);

  async function refreshAsrStatus() {
    try {
      setAsrStatus(await asrModelStatus());
    } catch (err) {
      console.error(err);
    }
  }

  useEffect(() => {
    void refreshAsrStatus();
    const unlisten = onAsrModelProgress((payload) => setAsrProgress(payload));
    return () => {
      unlisten.then((fn) => fn()).catch(console.error);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function startAsrDownload() {
    if (asrDownloading) return;
    setAsrDownloadError(null);
    setAsrDownloading(true);
    try {
      await downloadAsrModel();
      await refreshAsrStatus();
    } catch (err) {
      setAsrDownloadError(String(err));
    } finally {
      setAsrDownloading(false);
      setAsrProgress(null);
    }
  }

  /** Bytes of the whole set written so far — progress crosses the three files. */
  const asrOverall = (() => {
    if (!asrStatus || !asrProgress) return null;
    let done = 0;
    for (const file of asrStatus.files) {
      if (file.name === asrProgress.file) break;
      done += file.bytes;
    }
    done += asrProgress.downloaded;
    return { done, total: asrStatus.total_bytes };
  })();
  const asrPercent =
    asrOverall && asrOverall.total > 0
      ? Math.min(100, Math.round((asrOverall.done / asrOverall.total) * 100))
      : 0;

  // Shared Python env stage reported during ASR dependency installation.
  const [envStage, setEnvStage] = useState<SpeechEnvProgress | null>(null);

  useEffect(() => {
    const unlistenEnv = onSpeechEnvProgress((payload) => setEnvStage(payload));
    return () => {
      unlistenEnv.then((fn) => fn()).catch(console.error);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // ── Provider profiles + adapter override (Settings → API) ─────────────────
  const [providerBusy, setProviderBusy] = useState<string | null>(null);
  const [providerError, setProviderError] = useState<string | null>(null);
  const [providerModelsDraft, setProviderModelsDraft] = useState<Record<string, string>>({});

  function updateProvider(index: number, patch: Partial<ProviderProfile>) {
    setConfig((prev) => {
      const providers = [...(prev.providers ?? [])];
      if (!providers[index]) return prev;
      providers[index] = { ...providers[index], ...patch };
      return { ...prev, providers };
    });
  }

  /** The models field is edited as a comma-separated list of patterns. */
  function updateProviderModels(id: string, index: number, raw: string) {
    setProviderModelsDraft((prev) => ({ ...prev, [id]: raw }));
    const models = raw
      .split(/[,，]/)
      .map((part) => part.trim())
      .filter(Boolean);
    updateProvider(index, { models });
  }

  function clearProviderModelsDraft(id: string) {
    setProviderModelsDraft((prev) => {
      if (!(id in prev)) return prev;
      const next = { ...prev };
      delete next[id];
      return next;
    });
  }

  function addProvider() {
    const id =
      typeof crypto !== "undefined" && "randomUUID" in crypto
        ? crypto.randomUUID()
        : `provider-${Date.now()}`;
    setConfig((prev) => ({
      ...prev,
      providers: [
        ...(prev.providers ?? []),
        { id, name: "", base_url: "", api_key: "", models: [] },
      ],
    }));
  }

  function removeProvider(index: number) {
    setConfig((prev) => ({
      ...prev,
      providers: (prev.providers ?? []).filter((_, i) => i !== index),
    }));
  }

  async function handleFetchProviderModels(index: number) {
    const profile = (config.providers ?? [])[index];
    if (!profile) return;
    setProviderBusy(profile.id);
    setProviderError(null);
    try {
      // Fetch with the profile's own fields, not the saved config: a provider
      // can be tried before "Save Changes".
      // Its model patterns go along: the backend keeps only the ids they match
      // and ignores the endpoint's other models (no pattern = the full list).
      const patterns = profile.models.map((p) => p.trim()).filter(Boolean);
      const remote = await fetchModels({
        apiBaseUrl: profile.base_url,
        apiKey: profile.api_key,
        customHeaders: normalizeCustomHeaders(config.custom_headers),
        modelPatterns: patterns.length > 0 ? patterns : undefined,
      });
      const ids = remote.map((m) => m.id);
      if (patterns.length > 0 && ids.length === 0) {
        setProviderError(t("settings.api.providerNoMatch", { patterns: patterns.join(", ") }));
        return;
      }
      // The fetched ids become this profile's exact-match patterns and join the
      // model list, so they can be picked in the chat toolbar right away.
      updateProvider(index, { models: mergeModels(profile.models, ids) });
      setConfig((prev) => ({ ...prev, model_catalog: mergeModels(prev.model_catalog, ids) }));
    } catch (err) {
      setProviderError(String(err));
    } finally {
      setProviderBusy(null);
    }
  }

  function setModelProviderOverride(model: string, adapterId: string) {
    if (!model) return;
    setConfig((prev) => {
      const next = { ...(prev.model_providers ?? {}) };
      if (adapterId) next[model] = adapterId;
      else delete next[model];
      return { ...prev, model_providers: next };
    });
  }

  async function handleSave() {
    setSaving(true);
    try {
      // Re-read what this form does not own before writing the whole document
      // back — the ownership list and the reasoning live in `configSave.ts`.
      const persisted = await getConfig();
      const normalized: AppConfig = mergeConfigSave(
        {
          ...config,
          conversation_id_header: normalizeConversationHeader(config.conversation_id_header),
          custom_headers: normalizeCustomHeaders(config.custom_headers),
          model_catalog: modelCatalog,
        },
        persisted,
        {
          // This form owns `self_evolution_mode`, so the tools it forces apply
          // to the *persisted* selection rather than to our stale one.
          selected_tools: withSelfEvolutionTools(
            persisted.selected_tools ?? [],
            config.self_evolution_mode ?? false
          ),
        }
      );
      await saveConfig(normalized);
      setConfig(normalized);
      // The personality file has its own writer: only an edited field is
      // written, so opening Settings and saving cannot rewrite (or recreate) it.
      if (soul !== soulSaved.current) {
        await saveSoul(soul);
        soulSaved.current = soul;
      }
      setSaved(true);
      onConfigSaved?.(normalized);
      setTimeout(() => setSaved(false), 2000);
    } catch (e) {
      console.error(e);
    } finally {
      setSaving(false);
    }
  }

  function openPromptEditor(target: "system" | "soul") {
    setPromptDraft(target === "soul" ? soul : config.system_message ?? "");
    setPromptEditor(target);
  }

  /**
   * Switch the interface language and persist it right away: the picker is a
   * preference, not a form field, so it must not depend on “Save Changes”.
   * The switch itself never waits for IPC — a failed write only means the
   * choice is not remembered for the next launch.
   */
  async function handleLanguageChange(next: Locale) {
    setLocale(next);
    setConfig((prev) => ({ ...prev, language: next }));
    try {
      const persisted = await getConfig();
      const normalized: AppConfig = mergeConfigSave(
        {
          ...config,
          language: next,
          conversation_id_header: normalizeConversationHeader(config.conversation_id_header),
          custom_headers: normalizeCustomHeaders(config.custom_headers),
        },
        persisted
      );
      await saveConfig(normalized);
      setConfig(normalized);
      setSaved(true);
      setTimeout(() => setSaved(false), 2000);
      onConfigSaved?.(normalized);
    } catch (e) {
      console.error("Failed to persist the language preference", e);
    }
  }

  function closePromptEditor() {
    setPromptEditor(null);
  }

  /**
   * "Compact the database after deleting a chat" belongs to the maintenance
   * actions, so the Monitor owns the switch (it sits next to "Compact DB") and
   * persists it on toggle — like the language picker, it must not depend on
   * "Save Changes". The form copy is updated too, so a later save cannot roll
   * the choice back.
   */
  async function handleSessionVacuumChange(next: boolean) {
    setConfig((prev) => ({ ...prev, vacuum_after_session_delete: next }));
    try {
      const persisted = await getConfig();
      const normalized: AppConfig = mergeConfigSave(
        {
          ...config,
          vacuum_after_session_delete: next,
          conversation_id_header: normalizeConversationHeader(config.conversation_id_header),
          custom_headers: normalizeCustomHeaders(config.custom_headers),
        },
        persisted
      );
      await saveConfig(normalized);
      setConfig(normalized);
      onConfigSaved?.(normalized);
    } catch (e) {
      console.error("Failed to persist the compaction preference", e);
    }
  }

  /**
   * "Record interactions" decides whether API rounds, tool output and MCP
   * traffic reach `interaction_log` at all. Like the language picker it
   * persists on toggle: the gate is process-global on the Rust side, so it
   * has to be pushed the moment it changes instead of waiting for "Save
   * Changes". The form copy is updated too, so a later save cannot roll
   * the choice back.
   */
  async function handleLogInteractionsChange(next: boolean) {
    const optimistic: AppConfig = { ...config, log_interactions: next };
    setConfig(optimistic);
    // The monitor's row disappears with the switch, so an open dialog must not
    // outlive the setting that gave it anything to read.
    if (!next) setShowMonitor(false);
    try {
      const persisted = await getConfig();
      const normalized: AppConfig = mergeConfigSave(
        {
          ...optimistic,
          conversation_id_header: normalizeConversationHeader(config.conversation_id_header),
          custom_headers: normalizeCustomHeaders(config.custom_headers),
        },
        persisted
      );
      await saveConfig(normalized);
      setConfig(normalized);
      onConfigSaved?.(normalized);
    } catch (e) {
      console.error("Failed to persist the interaction-recording preference", e);
    }
  }

  /**
   * Delete every request and interaction row. This is the Monitor's "Clear
   * logs" without opening the Monitor: the button lives on the row of the
   * switch that produces those rows, because that is where a user looks when
   * the log grows.
   */
  async function handleClearLogs() {
    if (!window.confirm(t("monitor.clearConfirm"))) return;
    setDbMaintenance("clearing");
    setDbMaintenanceError(null);
    setDbMaintenanceStatus("");
    try {
      const removed = await clearLogs();
      setDbMaintenanceStatus(t("monitor.removed", { count: removed }));
    } catch (e) {
      console.error("Failed to clear the interaction logs", e);
      setDbMaintenanceError(t("monitor.clearFailed", { error: String(e) }));
    } finally {
      setDbMaintenance("idle");
    }
  }

  /**
   * Apply the retention window, then VACUUM. Kept next to "Clear logs" because
   * deleting rows frees pages inside the file, not the file itself.
   *
   * The backend refuses while a turn is streaming (the turn writes interaction
   * rows), so the button is disabled for the same reason rather than letting
   * the click end in an error message.
   */
  async function handleCompactDatabase() {
    if (!window.confirm(t("monitor.compactConfirm"))) return;
    setDbMaintenance("compacting");
    setDbMaintenanceError(null);
    setDbMaintenanceStatus(t("monitor.compacting2"));
    try {
      const result = await compactDatabase();
      const freed = result.bytes_before - result.bytes_after;
      const window = result.retention_days > 0
        ? t("monitor.window", { days: result.retention_days })
        : t("monitor.retentionDisabled");
      setDbMaintenanceStatus(
        t("monitor.compacted", {
          before: formatBytes(result.bytes_before),
          after: formatBytes(result.bytes_after),
        }) +
          (freed > 0 ? t("monitor.freed", { bytes: formatBytes(freed) }) : "") +
          (result.rows_pruned > 0
            ? t("monitor.pruned", { count: result.rows_pruned.toLocaleString() })
            : "") +
          (result.rows_shrunk > 0
            ? t("monitor.shrunk", { count: result.rows_shrunk.toLocaleString() })
            : "") +
          window
      );
    } catch (e) {
      console.error("Failed to compact the database", e);
      setDbMaintenanceError(t("monitor.compactFailed", { error: String(e) }));
    } finally {
      setDbMaintenance("idle");
    }
  }

  /**
   * Pick a photo and copy it into `<app_data>/backgrounds/` right away.
   *
   * The background is a preference, not a staged form field: the backend
   * persists the new path and deletes the previous photo, so the row works
   * without "Save Changes" and the file cannot be orphaned by a discarded
   * Settings form.
   */
  async function pickChatBackground() {
    setChatBackgroundBusy(true);
    setChatBackgroundError(null);
    try {
      const picked = await openDialog({
        multiple: false,
        directory: false,
        title: t("settings.appearance.chatBackgroundPickTitle"),
        filters: [
          {
            name: t("settings.appearance.chatBackgroundFilter"),
            extensions: CHAT_BACKGROUND_EXTENSIONS,
          },
        ],
      });
      if (!picked || Array.isArray(picked)) return;
      const stored = await setChatBackground(picked);
      setConfig((prev) => ({ ...prev, chat_background: stored.path }));
      onChatBackgroundPreview?.(stored.data_url);
    } catch (e) {
      console.error("Failed to set the chat background", e);
      setChatBackgroundError(String(e));
    } finally {
      setChatBackgroundBusy(false);
    }
  }

  /** Apply the wallpaper bundled with the app — no picker, no staged save. */
  async function chooseDefaultChatBackground() {
    setChatBackgroundBusy(true);
    setChatBackgroundError(null);
    try {
      const stored = await useDefaultChatBackground();
      setConfig((prev) => ({ ...prev, chat_background: stored.path }));
      onChatBackgroundPreview?.(stored.data_url);
    } catch (e) {
      console.error("Failed to apply the default chat background", e);
      setChatBackgroundError(String(e));
    } finally {
      setChatBackgroundBusy(false);
    }
  }

  /** Remove the stored photo (config field first, then the file). */
  async function removeChatBackground() {
    setChatBackgroundBusy(true);
    setChatBackgroundError(null);
    try {
      await clearChatBackground();
      setConfig((prev) => ({ ...prev, chat_background: null }));
      onChatBackgroundPreview?.(null);
    } catch (e) {
      console.error("Failed to clear the chat background", e);
      setChatBackgroundError(String(e));
    } finally {
      setChatBackgroundBusy(false);
    }
  }

  /**
   * The editor's "Done" persists immediately — like the row it mirrors. The
   * system message is the one config field its editor always saved directly,
   * and the personality definition is a workspace file rather than a form
   * field, so neither can be left staged behind a discarded form.
   */
  async function applyPromptEditor(markdown: string) {
    setPromptSaving(true);
    try {
      if (promptEditor === "soul") {
        await saveSoul(markdown);
        setSoul(markdown);
        soulSaved.current = markdown;
        setSaved(true);
        setTimeout(() => setSaved(false), 2000);
      } else {
        const persisted = await getConfig();
        const normalized: AppConfig = mergeConfigSave(
          {
            ...config,
            conversation_id_header: normalizeConversationHeader(config.conversation_id_header),
            custom_headers: normalizeCustomHeaders(config.custom_headers),
            system_message: markdown,
            model_catalog: modelCatalog,
          },
          persisted
        );
        await saveConfig(normalized);
        setConfig(normalized);
        setSaved(true);
        onConfigSaved?.(normalized);
        setTimeout(() => setSaved(false), 2000);
      }
      setPromptEditor(null);
    } catch (e) {
      console.error(e);
    } finally {
      setPromptSaving(false);
    }
  }

  return (
    <div className="settings-page" role="dialog" aria-modal="true" aria-label={t("settings.aria")}>
      <header className="settings-page-header">
        <div className="settings-page-heading">
          <h2>{t("settings.title")}</h2>
          <p>{t("settings.subtitle")}</p>
          {shadow && <span className="settings-page-note">{t("settings.shadowNote")}</span>}
        </div>
        <div className="settings-page-actions">
          <button type="button" className="settings-btn" onClick={onClose}>
            {t("common.close")}
          </button>
          <button type="button" className="settings-btn settings-btn-primary" onClick={handleSave} disabled={saving}>
            {saving ? t("common.saving") : saved ? t("common.saved") : t("common.saveChanges")}
          </button>
        </div>
      </header>

      <div className="settings-layout">
        <nav className="settings-nav" aria-label={t("settings.navAria")}>
          {SETTINGS_SECTIONS.map((section) => (
            <button
              key={section.id}
              type="button"
              className={`settings-nav-item${activeSection === section.id ? " active" : ""}`}
              onClick={() => scrollToSection(section.id)}
            >
              {t(section.labelKey)}
            </button>
          ))}
        </nav>

        <div className="settings-content" ref={contentRef} onScroll={handleSectionScroll}>
          <section id="settings-section-appearance" className="settings-section">
            <div className="settings-section-head">
              <h3>{t("settings.appearance.title")}</h3>
              <p>{t("settings.appearance.subtitle")}</p>
            </div>
            <div className="settings-section-body">
              <div className="settings-field-row">
                <span className="settings-field-label">{t("settings.appearance.colorMode")}</span>
                <div className="theme-segmented">
                  {(["auto", "light", "dark"] as const).map((theme) => (
                    <button
                      key={theme}
                      type="button"
                      className={`theme-seg-btn${(config.theme ?? "auto") === theme ? " active" : ""}`}
                      onClick={() => {
                        setConfig((prev) => ({ ...prev, theme }));
                        // Apply immediately so the switch is visible in real time.
                        onThemePreview?.(theme);
                      }}
                    >
                      {theme === "auto"
                        ? t("settings.appearance.themeAuto")
                        : theme === "light"
                          ? t("settings.appearance.themeLight")
                          : t("settings.appearance.themeDark")}
                    </button>
                  ))}
                </div>
              </div>

              <div className="settings-field-row settings-field-row-stacked">
                <span className="settings-field-label">{t("settings.appearance.palette")}</span>
                <div className="palette-grid" role="radiogroup" aria-label={t("settings.appearance.palette")}>
                  {PALETTES.map((palette) => {
                    const active = (config.palette ?? "default") === palette.id;
                    return (
                      <button
                        key={palette.id}
                        type="button"
                        role="radio"
                        aria-checked={active}
                        className={`palette-option${active ? " active" : ""}`}
                        onClick={() => {
                          setConfig((prev) => ({ ...prev, palette: palette.id }));
                          // Apply immediately so the switch is visible in real time.
                          onPalettePreview?.(palette.id);
                        }}
                      >
                        <span className={`palette-swatch palette-swatch-${palette.id}`} aria-hidden="true">
                          <span className="palette-chip" />
                          <span className="palette-chip" />
                          <span className="palette-chip" />
                          <span className="palette-chip" />
                        </span>
                        <span className="palette-option-label">{t(palette.labelKey)}</span>
                        {active && <FontAwesomeIcon icon={faCheck} className="palette-option-check" />}
                      </button>
                    );
                  })}
                </div>
                <small className="settings-field-hint">{t("settings.appearance.paletteHint")}</small>
              </div>

              <div className="settings-field-row settings-field-row-stacked">
                <span className="settings-field-label">{t("settings.appearance.glass")}</span>
                <div className="theme-segmented">
                  {GLASS_LEVELS.map((level) => (
                    <button
                      key={level.id}
                      type="button"
                      className={`theme-seg-btn${(config.glass_effect ?? "off") === level.id ? " active" : ""}`}
                      onClick={() => {
                        setConfig((prev) => ({ ...prev, glass_effect: level.id }));
                        // Apply immediately so the blur change is visible in real time.
                        onGlassPreview?.(level.id);
                      }}
                    >
                      {t(level.labelKey)}
                    </button>
                  ))}
                </div>
                <small className="settings-field-hint">{t("settings.appearance.glassHint")}</small>
              </div>

              <div className="settings-field-row settings-field-row-stacked">
                <span className="settings-field-label">{t("settings.appearance.language")}</span>
                <div className="theme-segmented">
                  {LOCALES.map((value) => (
                    <button
                      key={value}
                      type="button"
                      className={`theme-seg-btn${(config.language ?? locale) === value ? " active" : ""}`}
                      onClick={() => void handleLanguageChange(value)}
                    >
                      {LOCALE_LABELS[value]}
                    </button>
                  ))}
                </div>
                <small className="settings-field-hint">{t("settings.appearance.languageHint")}</small>
              </div>

              <div className="settings-field-row settings-field-row-stacked">
                <span className="settings-field-label">{t("settings.appearance.chatBackground")}</span>
                <div className="chat-bg-row">
                  <span className={`chat-bg-thumb${chatBackgroundUrl ? " has-photo" : ""}`} aria-hidden="true">
                    {chatBackgroundUrl ? (
                      <img src={chatBackgroundUrl} alt="" />
                    ) : (
                      <FontAwesomeIcon icon={faImages} />
                    )}
                  </span>
                  <div className="chat-bg-actions">
                    <button
                      type="button"
                      className="settings-btn"
                      onClick={() => void pickChatBackground()}
                      disabled={chatBackgroundBusy}
                      aria-busy={chatBackgroundBusy}
                    >
                      {chatBackgroundBusy && (
                        <FontAwesomeIcon icon={faSpinner} spin aria-hidden="true" />
                      )}
                      {config.chat_background
                        ? t("settings.appearance.chatBackgroundReplace")
                        : t("settings.appearance.chatBackgroundChoose")}
                    </button>
                    <button
                      type="button"
                      className="settings-btn"
                      onClick={() => void chooseDefaultChatBackground()}
                      disabled={chatBackgroundBusy}
                    >
                      {t("settings.appearance.chatBackgroundDefault")}
                    </button>
                    {config.chat_background && (
                      <button
                        type="button"
                        className="settings-btn"
                        onClick={() => void removeChatBackground()}
                        disabled={chatBackgroundBusy}
                      >
                        {t("settings.appearance.chatBackgroundRemove")}
                      </button>
                    )}
                  </div>
                </div>
                {chatBackgroundError ? (
                  <div className="settings-error">{chatBackgroundError}</div>
                ) : (
                  <small className="settings-field-hint">
                    {chatBackgroundMissing
                      ? t("settings.appearance.chatBackgroundMissing")
                      : t("settings.appearance.chatBackgroundHint")}
                  </small>
                )}
              </div>
            </div>
          </section>

          <section id="settings-section-api" className="settings-section">
            <div className="settings-section-head">
              <h3>{t("settings.api.title")}</h3>
              <p>{t("settings.api.subtitle")}</p>
            </div>
            <div className="settings-section-body">
              <label className="settings-field-row settings-field-row-stacked">
                <span className="settings-field-label">{t("settings.api.baseUrl")}</span>
                <input
                  type="text"
                  value={config.api_base_url}
                  onChange={(e) => setConfig({ ...config, api_base_url: e.target.value })}
                  placeholder="https://api.openai.com/v1"
                />
              </label>

              <div className="settings-field-grid">
                <label className="settings-field-row settings-field-row-stacked">
                  <span className="settings-field-label">{t("settings.api.apiKey")}</span>
                  <input
                    type="password"
                    value={config.api_key}
                    onChange={(e) => setConfig({ ...config, api_key: e.target.value })}
                    placeholder="sk-..."
                  />
                </label>

                <label className="settings-field-row settings-field-row-stacked">
                  <span className="settings-field-label">{t("settings.api.model")}</span>
                  <Dropdown
                    label={t("settings.api.model")}
                    compact
                    value={config.model}
                    onChange={(model) => setConfig({ ...config, model })}
                    options={modelCatalog.map((name) => ({ value: name, label: name }))}
                  />
                </label>
              </div>

              <div className="settings-field-row settings-field-row-stacked">
                <span className="settings-field-label">{t("settings.api.adapterOverride")}</span>
                <Dropdown
                  label={t("settings.api.adapterOverride")}
                  compact
                  value={config.model_providers?.[config.model] ?? ""}
                  onChange={(value) => setModelProviderOverride(config.model, value)}
                  options={[
                    { value: "", label: t("settings.api.adapterAuto") },
                    ...adapterIds.map((id) => ({ value: id, label: id })),
                  ]}
                />
                <small className="settings-field-hint">{t("settings.api.adapterOverrideHint")}</small>
              </div>

              <div className="settings-field-row settings-field-row-stacked">
                <span className="settings-field-label">{t("settings.api.providers")}</span>
                <small className="settings-field-hint">{t("settings.api.providersHint")}</small>
                {(config.providers ?? []).map((profile, index) => (
                  <div key={profile.id || index} className="settings-provider-card">
                    <div className="settings-provider-head">
                      <input
                        type="text"
                        value={profile.name}
                        placeholder={t("settings.api.providerName")}
                        aria-label={t("settings.api.providerName")}
                        onChange={(e) => updateProvider(index, { name: e.target.value })}
                      />
                      <button
                        type="button"
                        className="settings-btn"
                        title={t("settings.api.providerRemove")}
                        onClick={() => removeProvider(index)}
                      >
                        <FontAwesomeIcon icon={faXmark} aria-hidden="true" />
                      </button>
                    </div>
                    <input
                      type="text"
                      value={profile.base_url}
                      placeholder={t("settings.api.providerBaseUrl")}
                      aria-label={t("settings.api.providerBaseUrl")}
                      onChange={(e) => updateProvider(index, { base_url: e.target.value })}
                    />
                    <input
                      type="password"
                      value={profile.api_key}
                      placeholder={t("settings.api.providerApiKey")}
                      aria-label={t("settings.api.providerApiKey")}
                      onChange={(e) => updateProvider(index, { api_key: e.target.value })}
                    />
                    <div className="settings-inline-row">
                      <input
                        type="text"
                        value={providerModelsDraft[profile.id] ?? profile.models.join(", ")}
                        placeholder={t("settings.api.providerModels")}
                        aria-label={t("settings.api.providerModels")}
                        onChange={(e) => updateProviderModels(profile.id, index, e.target.value)}
                        onBlur={() => clearProviderModelsDraft(profile.id)}
                      />
                      <button
                        type="button"
                        className="settings-btn"
                        disabled={providerBusy === profile.id}
                        onClick={() => void handleFetchProviderModels(index)}
                      >
                        {providerBusy === profile.id
                          ? t("settings.backup.busy")
                          : t("settings.api.providerFetchModels")}
                      </button>
                    </div>
                  </div>
                ))}
                <div>
                  <button
                    type="button"
                    className="settings-btn settings-btn-tinted"
                    onClick={addProvider}
                  >
                    {t("settings.api.providerAdd")}
                  </button>
                </div>
                {providerError && <div className="settings-error">{providerError}</div>}
              </div>

              <div className="settings-field-grid">
                <div className="settings-field-row settings-field-row-stacked">
                  <span className="settings-field-label">{t("settings.api.modelCatalog")}</span>
                  <button
                    type="button"
                    className="settings-btn settings-btn-tinted"
                    onClick={handleFetchModels}
                    disabled={loadingModels}
                    aria-busy={loadingModels}
                  >
                    {loadingModels && <FontAwesomeIcon icon={faSpinner} spin aria-hidden="true" />}
                    {loadingModels ? t("settings.api.loadingModels") : t("settings.api.fetchModels")}
                  </button>
                  {modelsError && <div className="settings-error">{modelsError}</div>}
                  {metadataSummary && (
                    <small className="settings-field-hint">
                      {t("settings.api.capabilitiesSummary", {
                        matched: metadataSummary.matched,
                        total: metadataSummary.total,
                      })}
                    </small>
                  )}
                  {metadataError && (
                    <small className="settings-field-hint settings-warning">
                      {t("settings.api.capabilitiesError", { error: metadataError })}
                    </small>
                  )}
                </div>

                <div className="settings-field-row settings-field-row-stacked">
                  <span className="settings-field-label">{t("settings.api.addModelManually")}</span>
                  <div className="settings-inline-row">
                    <input
                      type="text"
                      value={manualModel}
                      onChange={(e) => setManualModel(e.target.value)}
                      placeholder={t("settings.api.addModelPlaceholder")}
                    />
                    <button
                      className="settings-btn"
                      onClick={handleAddManualModel}
                      type="button"
                      title={t("settings.api.addModelTitle")}
                    >
                      {t("common.add")}
                    </button>
                  </div>
                </div>
              </div>

              <div className="settings-field-row settings-field-row-stacked">
                <span className="settings-field-label">
                  {t("settings.api.contextWindow", { model: config.model })}
                </span>
                <input
                  type="number"
                  min={1}
                  step={1024}
                  value={config.model_context_lengths?.[config.model] ?? ""}
                  onChange={(e) => {
                    const v = e.target.value;
                    setConfig((prev) => {
                      const lengths = { ...(prev.model_context_lengths ?? {}) };
                      if (v === "") {
                        delete lengths[prev.model];
                      } else {
                        const n = Math.max(1, Math.floor(Number(v)));
                        if (Number.isFinite(n)) lengths[prev.model] = n;
                      }
                      return { ...prev, model_context_lengths: lengths };
                    });
                  }}
                  placeholder={t("settings.api.contextPlaceholder")}
                />
                <small className="settings-field-hint">
                  {t("settings.api.contextHint")}
                </small>
              </div>

              <div className="settings-field-row settings-field-row-stacked">
                <span className="settings-field-label">{t("settings.api.capabilities")}</span>
                {currentMetadata ? (
                  <div className="model-capabilities">
                    <div className="model-capability-badges">
                      {capabilityBadges.map((badge) => (
                        <span
                          key={badge.key}
                          className={`model-capability-badge${badge.key === "deprecated" ? " danger" : ""}`}
                        >
                          {badge.label}
                        </span>
                      ))}
                      {currentMetadata.context_length ? (
                        <span className="model-capability-badge muted">
                          {t("settings.api.capabilityContext", {
                            tokens: formatTokenCount(currentMetadata.context_length),
                          })}
                        </span>
                      ) : null}
                      {currentMetadata.max_output_tokens ? (
                        <span className="model-capability-badge muted">
                          {t("settings.api.capabilityMaxOutput", {
                            tokens: formatTokenCount(currentMetadata.max_output_tokens),
                          })}
                        </span>
                      ) : null}
                      {capabilityBadges.length === 0 &&
                        !currentMetadata.context_length &&
                        !currentMetadata.max_output_tokens && (
                          <span className="model-capability-badge muted">{t("common.none")}</span>
                        )}
                    </div>
                    <small className="settings-field-hint">
                      {t("settings.api.capabilitiesMatched", {
                        name: currentMetadata.model_name,
                        percent: Math.round((currentMetadata.match_score ?? 1) * 100),
                      })}
                      {currentMetadata.vendor ? ` · ${currentMetadata.vendor}` : ""}
                      {currentMetadata.sources?.length
                        ? ` · ${currentMetadata.sources.join(", ")}`
                        : ""}
                    </small>
                    {currentMetadata.description && (
                      <small className="settings-field-hint">{currentMetadata.description}</small>
                    )}
                  </div>
                ) : (
                  <small className="settings-field-hint">
                    {t("settings.api.capabilitiesEmpty", { model: config.model })}
                  </small>
                )}
              </div>

              <div className="settings-divider" />

              <div className="settings-field-row settings-field-row-stacked">
                <span className="settings-field-label">{t("settings.api.conversationHeader")}</span>
                <input
                  type="text"
                  value={config.conversation_id_header ?? ""}
                  onChange={(e) =>
                    setConfig((prev) => ({ ...prev, conversation_id_header: e.target.value }))
                  }
                  placeholder="x-conversation-id"
                />
                <small className="settings-field-hint">
                  {t("settings.api.conversationHeaderHint")}
                </small>
              </div>

              <div className="settings-field-row settings-field-row-stacked">
                <span className="settings-field-label">{t("settings.api.customHeaders")}</span>
                <small className="settings-field-hint">{t("settings.api.customHeadersHint")}</small>
                {(config.custom_headers ?? []).length > 0 && (
                  <div className="settings-header-list">
                    {(config.custom_headers ?? []).map((header, index) => (
                      <div key={index} className="settings-header-row">
                        <input
                          type="text"
                          value={header.name}
                          placeholder={t("settings.api.customHeaderName")}
                          aria-label={t("settings.api.customHeaderName")}
                          onChange={(e) => updateCustomHeader(index, { name: e.target.value })}
                        />
                        <input
                          type="text"
                          value={header.value}
                          placeholder={t("settings.api.customHeaderValue")}
                          aria-label={t("settings.api.customHeaderValue")}
                          onChange={(e) => updateCustomHeader(index, { value: e.target.value })}
                        />
                        <button
                          type="button"
                          className="settings-btn settings-btn-danger"
                          onClick={() => removeCustomHeader(index)}
                          title={t("settings.api.removeHeader")}
                          aria-label={t("settings.api.removeHeader")}
                        >
                          <FontAwesomeIcon icon={faXmark} />
                        </button>
                      </div>
                    ))}
                  </div>
                )}
                <div>
                  <button type="button" className="settings-btn" onClick={addCustomHeader}>
                    {t("settings.api.addHeader")}
                  </button>
                </div>
              </div>

              <div className="settings-divider" />

              <div className="settings-subsection">
                <div className="settings-subsection-head">
                  <h4>{t("settings.security.title")}</h4>
                  <p>{t("settings.security.subtitle")}</p>
                </div>
                <div className="settings-subsection-body">
                  <SecurityCheckCard
                    config={config}
                    onChange={setConfig}
                    sessionId={sessionId}
                  />
                </div>
              </div>
            </div>
          </section>

          <section id="settings-section-system" className="settings-section">
            <div className="settings-section-head">
              <h3>{t("settings.system.title")}</h3>
              <p>{t("settings.system.subtitle")}</p>
            </div>
            <div className="settings-section-body">
              <div className="settings-field-row settings-field-row-stacked">
                <div className="field-title-row">
                  <span className="settings-field-label">{t("settings.system.content")}</span>
                  <button type="button" className="inline-edit-btn" onClick={() => openPromptEditor("system")}>
                    {t("common.edit")}
                  </button>
                </div>
                <textarea
                  rows={4}
                  value={config.system_message ?? ""}
                  onChange={(e) => setConfig({ ...config, system_message: e.target.value })}
                  placeholder={t("settings.system.placeholder")}
                />
              </div>
              {/* Opt-in fixed prompt block (prompt.rs): appended right after
                  the system message on every request, wording follows the
                  interface language. Part of the form, so "Save Changes" owns
                  it. */}
              <label className="settings-checkbox">
                <input
                  type="checkbox"
                  checked={config.accuracy_guidelines ?? false}
                  onChange={(e) =>
                    setConfig((prev) => ({
                      ...prev,
                      accuracy_guidelines: e.target.checked,
                    }))
                  }
                />
                <div className="settings-checkbox-copy">
                  <span>{t("settings.system.accuracyGuidelines")}</span>
                  <small>{t("settings.system.accuracyGuidelinesHint")}</small>
                </div>
              </label>
            </div>
          </section>

          <section id="settings-section-voice" className="settings-section">
            <div className="settings-section-head">
              <h3>{t("settings.voice.title")}</h3>
              <p>{t("settings.voice.subtitle")}</p>
            </div>
            <div className="settings-section-body">
              {/* Humanization — the tone layer and the personality file.
                  Moved here from System Message: everything that shapes how
                  the assistant sounds sits in one section. */}
              <label className="settings-checkbox">
                <input
                  type="checkbox"
                  checked={voice.enabled ?? true}
                  onChange={(e) => patchVoice({ enabled: e.target.checked })}
                />
                <div className="settings-checkbox-copy">
                  <span>{t("settings.voice.humanize")}</span>
                  <small>{t("settings.voice.humanizeHint")}</small>
                </div>
              </label>

              {(voice.enabled ?? true) && (
                <>
                  {/* The proactive half of the layer: it may open a quiet chat
                      on its own. Nested under the master switch on purpose —
                      "speak like a person" and "speak first" are separate
                      decisions, and the second one is the one that can annoy. */}
                  <label className="settings-checkbox">
                    <input
                      type="checkbox"
                      checked={voice.proactive ?? true}
                      onChange={(e) => patchVoice({ proactive: e.target.checked })}
                    />
                    <div className="settings-checkbox-copy">
                      <span>{t("settings.voice.proactive")}</span>
                      <small>{t("settings.voice.proactiveHint")}</small>
                    </div>
                  </label>
                  <div className="settings-field-grid">
                    <label className="settings-field-row settings-field-row-stacked">
                      <span className="settings-field-label">
                        {t("settings.voice.intensity")}
                      </span>
                      <Dropdown
                        label={t("settings.voice.intensity")}
                        compact
                        value={voice.intensity ?? "natural"}
                        onChange={(intensity) =>
                          patchVoice({ intensity: intensity as VoiceConfig["intensity"] })
                        }
                        options={VOICE_INTENSITIES.map((id) => ({
                          value: id,
                          label: t(VOICE_INTENSITY_LABELS[id]),
                        }))}
                      />
                    </label>

                    <label className="settings-field-row settings-field-row-stacked">
                      <span className="settings-field-label">{t("settings.voice.mood")}</span>
                      <Dropdown
                        label={t("settings.voice.mood")}
                        compact
                        value={voice.mood ?? ""}
                        onChange={(mood) => patchVoice({ mood: mood as VoiceConfig["mood"] })}
                        options={VOICE_MOODS.map((id) => ({
                          value: id,
                          label: t(VOICE_MOOD_LABELS[id]),
                        }))}
                      />
                    </label>
                  </div>

                  {/* The character itself. Long-form prose, so it gets the
                      same two-column Markdown editor as the system message
                      instead of a cramped inline field; the textarea is the
                      staged copy, the editor writes the file. */}
                  <div className="settings-field-row settings-field-row-stacked">
                    <div className="field-title-row">
                      <span className="settings-field-label">{t("settings.voice.soul")}</span>
                      <button
                        type="button"
                        className="inline-edit-btn"
                        onClick={() => openPromptEditor("soul")}
                      >
                        {t("common.edit")}
                      </button>
                    </div>
                    <textarea
                      rows={4}
                      value={soul}
                      onChange={(e) => setSoul(e.target.value)}
                      placeholder={t("settings.voice.soulPlaceholder")}
                    />
                    <small className="settings-field-hint">{t("settings.voice.soulHint")}</small>
                  </div>
                </>
              )}

              <div className="settings-divider" />

              {/* Master switch: off hides the titlebar microphone entry (App
                  passes no `onStartVoice`) and `enter_voice_bar` refuses. */}
              <label className="settings-checkbox">
                <input
                  type="checkbox"
                  checked={voiceInput.enabled ?? true}
                  onChange={(e) => patchVoiceInput({ enabled: e.target.checked })}
                />
                <div className="settings-checkbox-copy">
                  <span>{t("settings.voice.enabled")}</span>
                  <small>{t("settings.voice.enabledHint")}</small>
                </div>
              </label>

              {(voiceInput.enabled ?? true) && (
                <>
                  {/* The local engine runs SenseVoice from the files under
                      `<app_data>/env/asr/` (downloaded on demand from the
                      official URLs); `system` drives the OS dictation adapters
                      (Windows Win+H / macOS startDictation:). */}
                  <div className="settings-field-grid">
                    <label className="settings-field-row settings-field-row-stacked">
                      <span className="settings-field-label">{t("settings.voice.engine")}</span>
                      <Dropdown
                        label={t("settings.voice.engine")}
                        compact
                        value={voiceInput.engine ?? "local"}
                        onChange={(engine) =>
                          patchVoiceInput({ engine: engine as VoiceInputConfig["engine"] })
                        }
                        options={[
                          { value: "local", label: t("settings.voice.engineLocal") },
                          { value: "system", label: t("settings.voice.engineSystem") },
                        ]}
                      />
                    </label>
                    <label className="settings-field-row settings-field-row-stacked">
                      <span className="settings-field-label">{t("settings.voice.language")}</span>
                      <Dropdown
                        label={t("settings.voice.language")}
                        compact
                        disabled={(voiceInput.engine ?? "local") !== "local"}
                        value={voiceInput.language ?? "auto"}
                        onChange={(language) =>
                          patchVoiceInput({ language: language as VoiceInputConfig["language"] })
                        }
                        options={VOICE_INPUT_LANGUAGES.map((id) => ({
                          value: id,
                          label: t(VOICE_INPUT_LANGUAGE_LABELS[id]),
                        }))}
                      />
                    </label>
                  </div>
                  {/* Continuous conversation: the capsule re-listens after
                      each answer; off pauses it after every round. The capsule
                      footer toggle writes back to the same config field. */}
                  <label className="settings-checkbox">
                    <input
                      type="checkbox"
                      checked={voiceInput.continuous ?? true}
                      onChange={(e) => patchVoiceInput({ continuous: e.target.checked })}
                    />
                    <div className="settings-checkbox-copy">
                      <span>{t("settings.voice.continuous")}</span>
                      <small>{t("settings.voice.continuousHint")}</small>
                    </div>
                  </label>
                  {/* Capsule microphone toggle (default Ctrl+M): recorded here,
                      matched by VoiceInputBar while the capsule is focused. */}
                  <div className="settings-field-row settings-field-row-stacked">
                    <span className="settings-field-label">{t("settings.voice.micShortcut")}</span>
                    <div className="settings-shortcut-row">
                      <ShortcutRecorder
                        value={voiceInput.toggle_shortcut ?? DEFAULT_MIC_SHORTCUT}
                        onChange={(toggle_shortcut) => patchVoiceInput({ toggle_shortcut })}
                        ariaLabel={t("settings.voice.micShortcut")}
                        idleText={t("settings.voice.micShortcutIdle")}
                        recordingText={t("settings.voice.micShortcutRecording")}
                        invalidText={t("settings.voice.micShortcutInvalid")}
                      />
                      {(voiceInput.toggle_shortcut ?? DEFAULT_MIC_SHORTCUT) !==
                        DEFAULT_MIC_SHORTCUT && (
                        <button
                          type="button"
                          className="inline-edit-btn"
                          onClick={() =>
                            patchVoiceInput({ toggle_shortcut: DEFAULT_MIC_SHORTCUT })
                          }
                        >
                          {t("settings.voice.micShortcutReset")}
                        </button>
                      )}
                    </div>
                    <small className="settings-field-hint">
                      {t("settings.voice.micShortcutHint")}
                    </small>
                  </div>
                  {(voiceInput.engine ?? "local") === "local" && (
                    <>
                      <label className="settings-checkbox">
                        <input
                          type="checkbox"
                          checked={voiceInput.use_itn ?? true}
                          onChange={(e) => patchVoiceInput({ use_itn: e.target.checked })}
                        />
                        <div className="settings-checkbox-copy">
                          <span>{t("settings.voice.itn")}</span>
                          <small>{t("settings.voice.itnHint")}</small>
                        </div>
                      </label>
                      <div className="settings-field-row settings-field-row-stacked">
                        <span className="settings-field-label">{t("settings.voice.model")}</span>
                        <small className="settings-field-hint" title={asrStatus?.dir}>
                          {asrStatus?.installed
                            ? t("settings.voice.modelInstalled", {
                                size: formatBytes(asrStatus.total_bytes),
                              })
                            : t("settings.voice.modelMissing", {
                                size: formatBytes(asrStatus?.total_bytes ?? 0),
                              })}
                          {asrStatus?.dir ? ` · ${asrStatus.dir}` : ""}
                        </small>
                        {asrDownloading || asrStatus?.downloading ? (
                          <small className="settings-field-hint">
                            {t("settings.voice.downloading", { percent: asrPercent })}
                          </small>
                        ) : !asrStatus?.installed ? (
                          <div>
                            <button
                              type="button"
                              className="inline-edit-btn"
                              onClick={() => void startAsrDownload()}
                            >
                              {t("settings.voice.download")}
                            </button>
                          </div>
                        ) : null}
                        {asrDownloading && envStage && envStage.stage !== "ready" && (
                          <small className="settings-field-hint">{envStage.message}</small>
                        )}
                        {asrDownloadError && (
                          <div className="settings-error">
                            {t("settings.voice.downloadError", { error: asrDownloadError })}
                          </div>
                        )}
                      </div>
                    </>
                  )}
                </>
              )}
            </div>
          </section>

          <section id="settings-section-advanced" className="settings-section">
            <div
              className="settings-section-head settings-section-head-toggle"
              onClick={() => setAdvancedOpen((prev) => !prev)}
              role="button"
              tabIndex={0}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  setAdvancedOpen((prev) => !prev);
                }
              }}
            >
              <div>
                <h3>{t("settings.advanced.groupTitle")}</h3>
                <p>{t("settings.advanced.groupSubtitle")}</p>
              </div>
              <span className={`settings-toggle-icon ${advancedOpen ? "open" : ""}`}>
                <FontAwesomeIcon icon={faCaretDown} />
              </span>
            </div>

            {advancedOpen && (
              <div className="settings-section-body">
                <div className="settings-subsection">
                  <div className="settings-subsection-head">
                    <h4>{t("settings.advanced.title")}</h4>
                    <p>{t("settings.advanced.subtitle")}</p>
                  </div>
                  <div className="settings-subsection-body">
                    <div className="settings-field-grid settings-field-grid-3">
                      <label className="settings-field-row settings-field-row-stacked">
                        <span className="settings-field-label">{t("settings.advanced.temperature")}</span>
                        <input
                          type="number"
                          min={0}
                          max={2}
                          step={0.05}
                          value={config.model_settings?.temperature ?? ""}
                          onChange={(e) => {
                            const v = e.target.value;
                            setConfig((prev) => ({
                              ...prev,
                              model_settings: updateModelSettings(prev.model_settings, {
                                temperature: v === "" ? undefined : parseFloat(v),
                              }),
                            }));
                          }}
                          placeholder={t("settings.advanced.placeholderDefault")}
                        />
                      </label>

                      <label className="settings-field-row settings-field-row-stacked">
                        <span className="settings-field-label">{t("settings.advanced.topP")}</span>
                        <input
                          type="number"
                          min={0}
                          max={1}
                          step={0.05}
                          value={config.model_settings?.top_p ?? ""}
                          onChange={(e) => {
                            const v = e.target.value;
                            setConfig((prev) => ({
                              ...prev,
                              model_settings: updateModelSettings(prev.model_settings, {
                                top_p: v === "" ? undefined : parseFloat(v),
                              }),
                            }));
                          }}
                          placeholder={t("settings.advanced.placeholderDefault")}
                        />
                      </label>

                      <label className="settings-field-row settings-field-row-stacked">
                        <span className="settings-field-label">{t("settings.advanced.maxCompletionTokens")}</span>
                        <input
                          type="number"
                          min={1}
                          step={1}
                          value={config.model_settings?.max_complete_tokens ?? ""}
                          onChange={(e) => {
                            const v = e.target.value;
                            setConfig((prev) => ({
                              ...prev,
                              model_settings: updateModelSettings(prev.model_settings, {
                                max_complete_tokens: v === "" ? undefined : Math.max(1, Math.floor(Number(v))),
                              }),
                            }));
                          }}
                          placeholder={t("settings.advanced.placeholderDefaultLimit")}
                        />
                      </label>
                    </div>

                    <div className="settings-divider" />

                    <div className="settings-field-grid settings-field-grid-3">
                      <label className="settings-field-row settings-field-row-stacked">
                        <span className="settings-field-label">{t("settings.advanced.maxRounds")}</span>
                        <input
                          type="number"
                          min={0}
                          step={1}
                          value={config.main_agent_max_rounds ?? ""}
                          onChange={(e) =>
                            setConfig((prev) => ({
                              ...prev,
                              main_agent_max_rounds: parseLimitInput(e.target.value),
                            }))
                          }
                          placeholder="0"
                        />
                        <small className="settings-field-hint">
                          {t("settings.advanced.maxRoundsHint")}
                        </small>
                      </label>

                      <label className="settings-field-row settings-field-row-stacked">
                        <span className="settings-field-label">{t("settings.advanced.maxToolCalls")}</span>
                        <input
                          type="number"
                          min={0}
                          step={1}
                          value={config.main_agent_max_tool_calls ?? ""}
                          onChange={(e) =>
                            setConfig((prev) => ({
                              ...prev,
                              main_agent_max_tool_calls: parseLimitInput(e.target.value),
                            }))
                          }
                          placeholder="0"
                        />
                        <small className="settings-field-hint">
                          {t("settings.advanced.maxToolCallsHint")}
                        </small>
                      </label>

                      <label className="settings-field-row settings-field-row-stacked">
                        <span className="settings-field-label">{t("settings.advanced.maxConcurrentTurns")}</span>
                        <input
                          type="number"
                          min={0}
                          step={1}
                          value={config.max_concurrent_turns ?? ""}
                          onChange={(e) =>
                            setConfig((prev) => ({
                              ...prev,
                              max_concurrent_turns: parseLimitInput(e.target.value),
                            }))
                          }
                          placeholder="0"
                        />
                        <small className="settings-field-hint">
                          {t("settings.advanced.maxConcurrentTurnsHint")}
                        </small>
                      </label>
                    </div>

                    <div className="settings-field-grid settings-field-grid-3">
                      <label className="settings-field-row settings-field-row-stacked">
                        <span className="settings-field-label">{t("settings.advanced.toolFailureLimit")}</span>
                        <input
                          type="number"
                          min={0}
                          step={1}
                          value={config.tool_failure_limit ?? ""}
                          onChange={(e) =>
                            setConfig((prev) => ({
                              ...prev,
                              tool_failure_limit: parseLimitInput(e.target.value),
                            }))
                          }
                          placeholder="0"
                        />
                        <small className="settings-field-hint">
                          {t("settings.advanced.toolFailureLimitHint")}
                        </small>
                      </label>

                      <label className="settings-field-row settings-field-row-stacked">
                        <span className="settings-field-label">{t("settings.advanced.mcpRequestTimeout")}</span>
                        <input
                          type="number"
                          min={0}
                          max={3600}
                          step={1}
                          value={config.mcp_request_timeout_secs ?? ""}
                          onChange={(e) =>
                            setConfig((prev) => ({
                              ...prev,
                              mcp_request_timeout_secs: parseLimitInput(e.target.value) ?? 0,
                            }))
                          }
                          placeholder="120"
                        />
                        <small className="settings-field-hint">
                          {t("settings.advanced.mcpRequestTimeoutHint")}
                        </small>
                      </label>

                      <label className="settings-field-row settings-field-row-stacked">
                        <span className="settings-field-label">{t("settings.advanced.mcpDescriptionMaxChars")}</span>
                        <input
                          type="number"
                          min={0}
                          step={1}
                          value={config.mcp_description_max_chars ?? ""}
                          onChange={(e) =>
                            setConfig((prev) => ({
                              ...prev,
                              mcp_description_max_chars: parseLimitInput(e.target.value) ?? null,
                            }))
                          }
                          placeholder="400"
                        />
                        <small className="settings-field-hint">
                          {t("settings.advanced.mcpDescriptionMaxCharsHint")}
                        </small>
                      </label>

                      <label className="settings-field-row settings-field-row-stacked">
                        <span className="settings-field-label">
                          {t("settings.advanced.planDiffContextLines")}
                        </span>
                        <input
                          type="number"
                          min={1}
                          max={12}
                          step={1}
                          value={config.plan_diff_context_lines ?? ""}
                          onChange={(e) => {
                            const parsed = parseLimitInput(e.target.value);
                            setConfig((prev) => ({
                              ...prev,
                              plan_diff_context_lines:
                                parsed === undefined ? null : Math.min(Math.max(parsed, 1), 12),
                            }));
                          }}
                          placeholder="3"
                        />
                        <small className="settings-field-hint">
                          {t("settings.advanced.planDiffContextLinesHint")}
                        </small>
                      </label>

                      <label className="settings-field-row settings-field-row-stacked">
                        <span className="settings-field-label">
                          {t("settings.advanced.planFeedbackMaxChars")}
                        </span>
                        <input
                          type="number"
                          min={0}
                          step={1}
                          value={config.plan_feedback_max_chars ?? ""}
                          onChange={(e) =>
                            setConfig((prev) => ({
                              ...prev,
                              plan_feedback_max_chars: parseLimitInput(e.target.value) ?? null,
                            }))
                          }
                          placeholder="12000"
                        />
                        <small className="settings-field-hint">
                          {t("settings.advanced.planFeedbackMaxCharsHint")}
                        </small>
                      </label>

                      <label className="settings-field-row settings-field-row-stacked">
                        <span className="settings-field-label">{t("settings.advanced.reasoningReplay")}</span>
                        <input
                          type="number"
                          min={1}
                          max={20}
                          step={1}
                          value={config.reasoning_replay_keep_rounds ?? ""}
                          onChange={(e) => {
                            const parsed = parseLimitInput(e.target.value);
                            setConfig((prev) => ({
                              ...prev,
                              reasoning_replay_keep_rounds:
                                parsed && parsed > 0 ? Math.min(parsed, 20) : null,
                            }));
                          }}
                          placeholder={t("settings.advanced.reasoningReplayPlaceholder")}
                        />
                        <small className="settings-field-hint">
                          {t("settings.advanced.reasoningReplayHint")}
                        </small>
                      </label>
                    </div>

                    <label className="settings-checkbox">
                      <input
                        type="checkbox"
                        checked={config.enhanced_figures ?? true}
                        onChange={(e) =>
                          setConfig((prev) => ({
                            ...prev,
                            enhanced_figures: e.target.checked,
                          }))
                        }
                      />
                      <div className="settings-checkbox-copy">
                        <span>{t("settings.advanced.enhancedFigures")}</span>
                        <small>{t("settings.advanced.enhancedFiguresHint")}</small>
                      </div>
                    </label>

                    <label className="settings-checkbox">
                      <input
                        type="checkbox"
                        checked={config.image_compression_enabled ?? true}
                        onChange={(e) =>
                          setConfig((prev) => ({
                            ...prev,
                            image_compression_enabled: e.target.checked,
                          }))
                        }
                      />
                      <div className="settings-checkbox-copy">
                        <span>{t("settings.advanced.imageCompression")}</span>
                        <small>{t("settings.advanced.imageCompressionHint")}</small>
                      </div>
                    </label>

                    <div className="settings-field-grid">
                      <label className="settings-field-row settings-field-row-stacked">
                        <span className="settings-field-label">{t("settings.advanced.imageQuality")}</span>
                        <input
                          type="number"
                          min={40}
                          max={95}
                          step={1}
                          disabled={config.image_compression_enabled === false}
                          value={config.image_compression_quality ?? 88}
                          onChange={(e) => {
                            const raw = e.target.value;
                            setConfig((prev) => ({
                              ...prev,
                              image_compression_quality:
                                raw === "" ? undefined : Number(raw),
                            }));
                          }}
                        />
                        <small className="settings-field-hint">
                          {t("settings.advanced.imageQualityHint")}
                        </small>
                      </label>
                      <label className="settings-field-row settings-field-row-stacked">
                        <span className="settings-field-label">
                          {t("settings.advanced.imageMaxDimension")}
                        </span>
                        <input
                          type="number"
                          min={320}
                          max={4096}
                          step={1}
                          disabled={config.image_compression_enabled === false}
                          value={config.image_compression_max_dimension ?? 1600}
                          onChange={(e) => {
                            const raw = e.target.value;
                            setConfig((prev) => ({
                              ...prev,
                              image_compression_max_dimension:
                                raw === "" ? undefined : Number(raw),
                            }));
                          }}
                        />
                        <small className="settings-field-hint">
                          {t("settings.advanced.imageMaxDimensionHint")}
                        </small>
                      </label>
                    </div>

                    <label className="settings-checkbox">
                      <input
                        type="checkbox"
                        checked={config.pin_model ?? false}
                        onChange={(e) =>
                          setConfig((prev) => ({
                            ...prev,
                            pin_model: e.target.checked,
                          }))
                        }
                      />
                      <div className="settings-checkbox-copy">
                        <span>{t("settings.advanced.pinModel")}</span>
                        <small>{t("settings.advanced.pinModelHint")}</small>
                      </div>
                    </label>

                    <label className="settings-checkbox">
                      <input
                        type="checkbox"
                        checked={config.memory_hint ?? true}
                        onChange={(e) =>
                          setConfig((prev) => ({
                            ...prev,
                            memory_hint: e.target.checked,
                          }))
                        }
                      />
                      <div className="settings-checkbox-copy">
                        <span>{t("settings.advanced.memoryHint")}</span>
                        <small>{t("settings.advanced.memoryHintHint")}</small>
                      </div>
                    </label>
                    <div className="settings-divider" />
                    {/* Run settings (merged in from their old section):
                        background tools, notifications, window behavior,
                        self evolution. */}
                    <label className="settings-checkbox">
                      <input
                        type="checkbox"
                        checked={config.background_tools ?? true}
                        onChange={(e) =>
                          setConfig((prev) => ({
                            ...prev,
                            background_tools: e.target.checked,
                          }))
                        }
                      />
                      <div className="settings-checkbox-copy">
                        <span>{t("settings.run.backgroundTools")}</span>
                        <small>{t("settings.run.backgroundToolsHint")}</small>
                      </div>
                    </label>
                    <label className="settings-checkbox">
                      <input
                        type="checkbox"
                        checked={config.notify_when_hidden ?? true}
                        onChange={(e) =>
                          setConfig((prev) => ({
                            ...prev,
                            notify_when_hidden: e.target.checked,
                          }))
                        }
                      />
                      <div className="settings-checkbox-copy">
                        <span>{t("settings.run.allowNotifications")}</span>
                        <small>{t("settings.run.allowNotificationsHint")}</small>
                      </div>
                    </label>
                    <label className="settings-checkbox">
                      <input
                        type="checkbox"
                        checked={config.single_instance ?? true}
                        onChange={(e) =>
                          setConfig((prev) => ({
                            ...prev,
                            single_instance: e.target.checked,
                          }))
                        }
                      />
                      <div className="settings-checkbox-copy">
                        <span>{t("settings.run.singleInstance")}</span>
                        <small>{t("settings.run.singleInstanceHint")}</small>
                      </div>
                    </label>

                    <div className="settings-divider" />

                    <label className="settings-checkbox">
                      <input
                        type="checkbox"
                        checked={config.self_evolution_mode ?? false}
                        onChange={(e) =>
                          setConfig((prev) => {
                            const enabled = e.target.checked;
                            return {
                              ...prev,
                              self_evolution_mode: enabled,
                              selected_tools: withSelfEvolutionTools(
                                prev.selected_tools,
                                enabled
                              ),
                            };
                          })
                        }
                      />
                      <div className="settings-checkbox-copy">
                        <span>{t("settings.run.selfEvolution")}</span>
                        <small>{t("settings.run.selfEvolutionHint")}</small>
                      </div>
                    </label>

                    <div className="settings-divider" />

                    {/* The plugin system is a tool layer, so its switch and its
                        manager live in the Tools side panel. This line only keeps the
                        setting findable where it used to sit. */}
                    <small className="settings-field-hint">{t("settings.run.pluginsMoved")}</small>
                  </div>
                </div>

                <div className="settings-divider" />

                <div className="settings-subsection">
                  <div className="settings-subsection-head">
                    <h4>{t("settings.backup.title")}</h4>
                    <p>{t("settings.backup.subtitle")}</p>
                  </div>
                  <div className="settings-subsection-body">
                    <div className="settings-field-grid">
                      <div className="settings-field-row settings-field-row-stacked">
                        <span className="settings-field-label">{t("settings.backup.target")}</span>
                        <Dropdown
                          label={t("settings.backup.target")}
                          compact
                          value={backup.target}
                          onChange={(target) => updateBackup({ target })}
                          options={[
                            { value: "local", label: t("settings.backup.targetLocal") },
                            { value: "webdav", label: t("settings.backup.targetWebDav") },
                          ]}
                        />
                      </div>
                      <label className="settings-field-row settings-field-row-stacked">
                        <span className="settings-field-label">{t("settings.backup.keep")}</span>
                        <input
                          type="number"
                          min={1}
                          value={backup.keep ?? ""}
                          onChange={(e) => {
                            const raw = e.target.value.trim();
                            const parsed = raw === "" ? null : Math.floor(Number(raw));
                            updateBackup({
                              keep: parsed !== null && Number.isFinite(parsed) && parsed > 0 ? parsed : null,
                            });
                          }}
                          placeholder={t("settings.backup.keepHint")}
                        />
                      </label>
                    </div>

                    <label className="settings-field-row settings-field-row-stacked">
                      <span className="settings-field-label">{t("settings.backup.autoHours")}</span>
                      <input
                        type="number"
                        min={1}
                        value={backup.auto_hours ?? ""}
                        onChange={(e) => {
                          const raw = e.target.value.trim();
                          const parsed = raw === "" ? null : Math.floor(Number(raw));
                          updateBackup({
                            auto_hours:
                              parsed !== null && Number.isFinite(parsed) && parsed > 0 ? parsed : null,
                          });
                        }}
                        placeholder={t("settings.backup.autoHoursHint")}
                      />
                      <small className="settings-field-hint">{t("settings.backup.autoHoursHint")}</small>
                      <small className="settings-field-hint">
                        {autoStatus?.last_attempt_unix
                          ? autoStatus.last_ok
                            ? t("settings.backup.autoLast", {
                                time: new Date(autoStatus.last_attempt_unix * 1000).toLocaleString(),
                              })
                            : t("settings.backup.autoLastFailed", {
                                time: new Date(autoStatus.last_attempt_unix * 1000).toLocaleString(),
                                error: autoStatus.last_error ?? "",
                              })
                          : t("settings.backup.autoNever")}
                      </small>
                    </label>

                    {backup.target === "webdav" ? (
                      <>
                        <label className="settings-field-row settings-field-row-stacked">
                          <span className="settings-field-label">{t("settings.backup.webdavUrl")}</span>
                          <input
                            type="text"
                            value={webdav.url}
                            onChange={(e) => updateWebDav({ url: e.target.value })}
                            placeholder={t("settings.backup.webdavUrlHint")}
                          />
                        </label>
                        <div className="settings-field-grid">
                          <label className="settings-field-row settings-field-row-stacked">
                            <span className="settings-field-label">{t("settings.backup.webdavUser")}</span>
                            <input
                              type="text"
                              value={webdav.username}
                              onChange={(e) => updateWebDav({ username: e.target.value })}
                            />
                          </label>
                          <label className="settings-field-row settings-field-row-stacked">
                            <span className="settings-field-label">{t("settings.backup.webdavPassword")}</span>
                            <input
                              type="password"
                              value={webdav.password}
                              onChange={(e) => updateWebDav({ password: e.target.value })}
                            />
                          </label>
                        </div>
                        <label className="settings-field-row settings-field-row-stacked">
                          <span className="settings-field-label">{t("settings.backup.webdavDir")}</span>
                          <input
                            type="text"
                            value={webdav.remote_dir}
                            onChange={(e) => updateWebDav({ remote_dir: e.target.value })}
                          />
                        </label>
                        <label className="settings-checkbox">
                          <input
                            type="checkbox"
                            checked={webdav.allow_insecure_http}
                            onChange={(e) => updateWebDav({ allow_insecure_http: e.target.checked })}
                          />
                          <div className="settings-checkbox-copy">
                            <span>{t("settings.backup.webdavInsecure")}</span>
                            <small>{t("settings.backup.webdavInsecureHint")}</small>
                          </div>
                        </label>
                      </>
                    ) : (
                      <>
                        <label className="settings-field-row settings-field-row-stacked">
                          <span className="settings-field-label">{t("settings.backup.localDir")}</span>
                          <input
                            type="text"
                            value={backup.local_dir}
                            onChange={(e) => updateBackup({ local_dir: e.target.value })}
                            placeholder="<app-data>/backups"
                          />
                        </label>
                        <small className="settings-field-hint">{t("settings.backup.localDirHint")}</small>
                      </>
                    )}

                    <div className="settings-backup-actions">
                      <button
                        type="button"
                        className="settings-btn"
                        onClick={() => void handleBackupTest()}
                        disabled={backupBusy !== ""}
                      >
                        {backupBusy === "test" ? t("settings.backup.busy") : t("settings.backup.test")}
                      </button>
                      <button
                        type="button"
                        className="settings-btn settings-btn-tinted"
                        onClick={() => void handleBackupNow()}
                        disabled={backupBusy !== ""}
                      >
                        {backupBusy === "run" ? t("settings.backup.busy") : t("settings.backup.runNow")}
                      </button>
                      <button
                        type="button"
                        className="settings-btn"
                        onClick={() => void refreshBackupList()}
                        disabled={backupBusy !== ""}
                      >
                        {backupBusy === "list" ? t("settings.backup.busy") : t("settings.backup.refresh")}
                      </button>
                    </div>
                    <small className="settings-field-hint">{t("settings.backup.savedHint")}</small>
                    {backupNote && <div className="settings-field-hint">{backupNote}</div>}
                    {backupError && <div className="settings-error">{backupError}</div>}

                    <div className="settings-field-row settings-field-row-stacked">
                      <span className="settings-field-label">{t("settings.backup.files")}</span>
                      {backupFiles.length === 0 ? (
                        <small className="settings-field-hint">{t("settings.backup.noFiles")}</small>
                      ) : (
                        <ul className="settings-backup-list">
                          {backupFiles.map((file) => (
                            <li key={file.key} className="settings-backup-item">
                              <span className="settings-backup-name">{file.key}</span>
                              <span className="settings-backup-meta">{formatBytes(file.size)}</span>
                              <button
                                type="button"
                                className="settings-btn"
                                onClick={() => void handleBackupRestore(file.key)}
                                disabled={backupBusy !== ""}
                              >
                                {t("settings.backup.restore")}
                              </button>
                            </li>
                          ))}
                        </ul>
                      )}
                    </div>
                  </div>
                </div>

                <div className="settings-divider" />

                <div className="settings-subsection">
                  <div className="settings-subsection-head">
                    <h4>{t("settings.debug.title")}</h4>
                    <p>{t("settings.debug.subtitle")}</p>
                  </div>
                  <div className="settings-subsection-body">
                    {/* A release build writes no log lines at all (logger.rs), so
                        the switch only exists where it can do something. */}
                    {debugBuild && (
                      <label className="settings-field-row settings-field-row-stacked">
                        <span className="settings-field-label">{t("settings.debug.loggerOutput")}</span>
                        <Dropdown
                          label={t("settings.debug.loggerOutput")}
                          compact
                          value={config.logger_output ?? "file"}
                          onChange={(logger_output) =>
                            setConfig((prev) => ({
                              ...prev,
                              logger_output: logger_output as "file" | "println",
                            }))
                          }
                          options={[
                            { value: "file", label: t("settings.debug.loggerFile") },
                            { value: "println", label: t("settings.debug.loggerPrintln") },
                          ]}
                        />
                        <small className="settings-field-hint">
                          {t("settings.debug.loggerOutputHint")}
                        </small>
                      </label>
                    )}
                    <label className="settings-field-row settings-field-row-stacked">
                      <span className="settings-field-label">{t("settings.debug.retention")}</span>
                      <input
                        type="number"
                        min={0}
                        max={3650}
                        step={1}
                        value={config.log_retention_days ?? 90}
                        onChange={(e) => {
                          const v = e.target.value;
                          setConfig((prev) => ({
                            ...prev,
                            log_retention_days: v === "" ? 90 : Math.max(0, Math.floor(Number(v)) || 0),
                          }));
                        }}
                      />
                      <small className="settings-field-hint">
                        {t("settings.debug.retentionHint")}
                      </small>
                    </label>

                    <label className="settings-field-row settings-field-row-stacked">
                      <span className="settings-field-label">
                        {t("settings.debug.payloadRetention")}
                      </span>
                      <input
                        type="number"
                        min={0}
                        max={3650}
                        step={1}
                        value={config.log_payload_retention_days ?? 14}
                        onChange={(e) => {
                          const v = e.target.value;
                          setConfig((prev) => ({
                            ...prev,
                            log_payload_retention_days:
                              v === "" ? 14 : Math.max(0, Math.floor(Number(v)) || 0),
                          }));
                        }}
                      />
                      <small className="settings-field-hint">
                        {t("settings.debug.payloadRetentionHint")}
                      </small>
                    </label>

                    <div className="settings-divider" />

                    {/* Sits with the other "what gets written" knobs: the switch
                        decides whether the Monitor has anything to show at all, and
                        the maintenance buttons share its row. They must stay outside
                        the <label>: a click inside it would toggle the checkbox. */}
                    <div className="settings-field-row settings-maintenance-row">
                      <label className="settings-checkbox settings-maintenance-toggle">
                        <input
                          type="checkbox"
                          checked={!!config.log_interactions}
                          onChange={(event) => void handleLogInteractionsChange(event.target.checked)}
                        />
                        <div className="settings-checkbox-copy">
                          <span>{t("settings.debug.logInteractions")}</span>
                          <small>{t("settings.debug.logInteractionsHint")}</small>
                        </div>
                      </label>
                      <div className="settings-action-group">
                        <button
                          type="button"
                          className="settings-btn"
                          onClick={() => void handleClearLogs()}
                          disabled={dbMaintenance !== "idle" || turnActive}
                          aria-busy={dbMaintenance === "clearing"}
                          title={
                            turnActive
                              ? t("settings.debug.clearTurnActive")
                              : t("monitor.clearTitle")
                          }
                        >
                          {t("monitor.clearLogs")}
                          {dbMaintenance === "clearing" && (
                            <span className="settings-btn-veil" aria-hidden="true">
                              <FontAwesomeIcon icon={faSpinner} spin />
                            </span>
                          )}
                        </button>
                        <button
                          type="button"
                          className="settings-btn"
                          onClick={() => void handleCompactDatabase()}
                          disabled={dbMaintenance !== "idle" || turnActive}
                          aria-busy={dbMaintenance === "compacting"}
                          title={
                            turnActive
                              ? t("settings.debug.compactTurnActive")
                              : t("monitor.compactTitle")
                          }
                        >
                          {t("monitor.compact")}
                          {dbMaintenance === "compacting" && (
                            <span className="settings-btn-veil" aria-hidden="true">
                              <FontAwesomeIcon icon={faSpinner} spin />
                            </span>
                          )}
                        </button>
                      </div>
                    </div>
                    {dbMaintenanceError ? (
                      <div className="settings-error" role="alert">
                        {dbMaintenanceError}
                      </div>
                    ) : (
                      dbMaintenanceStatus && (
                        <small className="settings-field-hint" role="status">
                          {dbMaintenanceStatus}
                        </small>
                      )
                    )}
                    <small className="settings-field-hint">
                      {t("settings.debug.maintenanceHint")}
                    </small>

                    <div className="settings-divider" />

                    <div className="settings-field-row settings-field-row-stacked">
                      <span className="settings-field-label">{t("settings.debug.monitors")}</span>
                      <small className="settings-field-hint">{t("settings.debug.monitorsHint")}</small>
                    </div>

                    {/* With recording off the monitor has nothing to read, so its row
                        is not offered; the hint below says why instead of leaving a
                        button that opens an empty table. */}
                    {sessionId && config.log_interactions && (
                      <div className="settings-field-row">
                        <span className="settings-field-label">{t("settings.debug.interactionMonitor")}</span>
                        <button type="button" className="settings-btn" onClick={() => setShowMonitor(true)}>
                          {t("settings.debug.launchMonitor")}
                        </button>
                      </div>
                    )}
                    {sessionId && !config.log_interactions && (
                      <small className="settings-field-hint">
                        {t("settings.debug.interactionMonitorOff")}
                      </small>
                    )}
                    {config.self_evolution_mode && (
                      <div className="settings-field-row">
                        <span className="settings-field-label">{t("settings.debug.evolutionMemory")}</span>
                        <button type="button" className="settings-btn" onClick={() => setShowMemoryMonitor(true)}>
                          {t("settings.debug.launchMonitor")}
                        </button>
                      </div>
                    )}
                    {!sessionId && !config.self_evolution_mode && (
                      <small className="settings-field-hint">{t("settings.debug.monitorsEmpty")}</small>
                    )}
                  </div>
                </div>
              </div>
            )}
          </section>

          <section id="settings-section-about" className="settings-section">
            <div className="settings-section-head">
              <h3>{t("settings.about.title")}</h3>
              <p>{t("settings.about.subtitle")}</p>
            </div>
            <div className="settings-section-body">
              <div className="settings-field-row">
                <span className="settings-field-label">{t("settings.about.currentVersion")}</span>
                <div className="settings-inline-row">
                  <code>{appVersion || "—"}</code>
                </div>
              </div>

              <div className="settings-field-row">
                <span className="settings-field-label">{t("settings.about.links")}</span>
                <div className="settings-inline-row">
                  <button type="button" className="settings-btn" onClick={() => void openExternalUrl(EXTERNAL_LINKS.website)}>
                    {t("settings.about.website")}
                  </button>
                  <button type="button" className="settings-btn" onClick={() => void openExternalUrl(EXTERNAL_LINKS.github)}>
                    {t("settings.about.github")}
                  </button>
                </div>
              </div>

              {/* The bundled type pair, named. This row is also the credit the
                  MiSans licence asks for ("note in the software that MiSans is
                  used") — see src/assets/fonts/MiSans-NOTICE.txt before removing
                  it or swapping the face. */}
              <div className="settings-field-row">
                <span className="settings-field-label">{t("settings.about.fonts")}</span>
                <small className="settings-field-hint">{t("settings.about.fontsDetail")}</small>
              </div>

              <label className="settings-checkbox">
                <input
                  type="checkbox"
                  checked={config.check_updates_on_startup ?? true}
                  onChange={(e) =>
                    setConfig((prev) => ({
                      ...prev,
                      check_updates_on_startup: e.target.checked,
                    }))
                  }
                />
                <div className="settings-checkbox-copy">
                  <span>{t("settings.about.checkOnStartup")}</span>
                  <small>{t("settings.about.checkOnStartupHint")}</small>
                </div>
              </label>

              <label className="settings-checkbox">
                <input
                  type="checkbox"
                  checked={config.include_prerelease_updates ?? false}
                  onChange={(e) =>
                    setConfig((prev) => ({
                      ...prev,
                      include_prerelease_updates: e.target.checked,
                    }))
                  }
                />
                <div className="settings-checkbox-copy">
                  <span>{t("settings.about.prerelease")}</span>
                  <small>{t("settings.about.prereleaseHint")}</small>
                </div>
              </label>

              <div className="settings-field-row">
                <span className="settings-field-label">{t("settings.about.updates")}</span>
                <button type="button" className="settings-btn" onClick={() => setShowUpdatePanel(true)}>
                  {t("settings.about.checkNow")}
                </button>
              </div>
            </div>
          </section>
        </div>
      </div>

      {promptEditor && (
        <PromptEditorModal
          title={t(promptEditor === "soul" ? "settings.soulEditor.title" : "settings.messageEditor.title")}
          ariaLabel={t(promptEditor === "soul" ? "settings.soulEditor.aria" : "settings.messageEditor.aria")}
          content={promptDraft}
          placeholder={t(
            promptEditor === "soul"
              ? "settings.soulEditor.placeholder"
              : "settings.messageEditor.placeholder"
          )}
          saving={promptSaving}
          onCancel={closePromptEditor}
          onDone={(markdown) => void applyPromptEditor(markdown)}
        />
      )}

      {showMonitor && (
        <Portal>
          <MonitorPanel
            sessionId={sessionId!}
            busy={turnActive}
            sessionVacuum={config.vacuum_after_session_delete ?? false}
            onSessionVacuumChange={handleSessionVacuumChange}
            onClose={() => setShowMonitor(false)}
          />
        </Portal>
      )}

      {showMemoryMonitor && (
        <Portal>
          <div className="mission-monitor-overlay" role="dialog" aria-modal="true" aria-label={t("settings.evolutionMemoryMonitorAria")}>
            <div className="mission-monitor-modal memory-monitor-modal">
              <MemoryPanel onClose={() => setShowMemoryMonitor(false)} />
            </div>
          </div>
        </Portal>
      )}

      {showUpdatePanel && (
        <Portal>
          <UpdatePanel onClose={() => setShowUpdatePanel(false)} />
        </Portal>
      )}
    </div>
  );
}
