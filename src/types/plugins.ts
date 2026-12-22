/** How a plugin provides its instances (mirrors `PluginTransport`). */
export type PluginTransport = "spawn" | "service" | "both";

/**
 * What a toolbar menu entry opens (mirrors `PluginMenuAction`).
 *
 * The set is closed: a plugin can ask the window to do something it already
 * does for a user gesture. Every target is validated again by the command that
 * runs it (`open_web_target`, `open_workspace_target`, the sidebar's panel set).
 */
export type PluginMenuAction =
  | { type: "url"; url: string }
  | { type: "panel"; panel: string }
  | { type: "file"; path: string; mode?: string }
  | { type: "plugin" }
  | { type: "page" };

/**
 * One plugin's own settings page (`config_page`), as `get_plugin_page` returns
 * it. `url` is served by the `pluginpage` scheme under a per-plugin token, so
 * the page can read its own folder and nothing else.
 */
export interface PluginPageView {
  plugin_id: string;
  /** Manifest name, falling back to the id. */
  name: string;
  url: string;
  /** `config_page` as the manifest spells it (plugin-relative). */
  page: string;
  /** Effective settings; `secret` fields carry the mask. */
  values: Record<string, unknown>;
  /** Keys whose value is masked; echoing the mask keeps the stored one. */
  secrets: string[];
  /** Loopback services this page may reach (`page_connect`), normalised. */
  connect: string[];
}

/** One clickable entry inside a toolbar menu. */
export interface PluginMenuItem {
  label: string;
  title?: string;
  action: PluginMenuAction;
}

/** One toolbar menu a plugin contributes to the main window (mirrors `PluginMenu`). */
export interface PluginMenu {
  label: string;
  title?: string;
  /** A small icon name from a fixed set; unknown names use the plugin glyph. */
  icon?: string;
  /** One entry runs directly on click; several open a dropdown. */
  items: PluginMenuItem[];
}

/**
 * One installed plugin, as `plugin.json` and the loader describe it.
 * `id` is always the folder name under `.data/plugins/`.
 */
export interface PluginView {
  id: string;
  name: string;
  version: string;
  description: string;
  /** Resolved runtime: `python` / `node` / `shell` / `exec` / `auto`. */
  runtime: string;
  entry: string;
  /** Explicit interpreter override; empty when the runtime decides. */
  command: string;
  enabled: boolean;
  auto_start: boolean;
  instances: number;
  tools: string[];
  subscriptions: string[];
  /** Menus this plugin contributes to the main window's toolbar. */
  menus: PluginMenu[];
  /** The bridge policy as stored in the manifest; absent in older manifests. */
  ipc?: PluginIpcPolicy;
  /** `""` / `"user"`, or `"self-evolution"` for a plugin the model wrote. */
  source: string;
  dir: string;
}

/** A plugin plus the manager-only columns (transport, settings mode, liveness). */
export interface PluginEntry extends PluginView {
  transport: PluginTransport;
  /** The app starts this service plugin's process and hands it the endpoint. */
  managed: boolean;
  /** `schema` (generic form), `page` (plugin-supplied HTML) or `none`. */
  config_mode: "schema" | "page" | "none";
  config_page: string | null;
  /** Instances ready to take a request right now. */
  running: number;
  /** The manifest's `ipc` block, defaults filled in (mirrors `IpcPolicy`). */
  ipc: PluginIpcPolicy;
}

/** What a plugin may do through the IPC bridge. */
export interface PluginIpcPolicy {
  /** Master switch: `false` refuses every method, whatever `allow` says. */
  enabled: boolean;
  /** Method names, or prefixes ending in `*`. */
  allow: string[];
  /** Event names the bridge may push back (`chat-*`). */
  events: string[];
  /** Turn-level methods (`chat_completion`, `chat.send`). */
  turns: boolean;
  calls_per_minute: number;
  turns_per_minute: number;
}

/** One bridge method as the policy editor lists it (mirrors a row of `list_ipc_capabilities`). */
export interface IpcCapability {
    name: string;
    level: "read" | "write" | "turn" | "denied";
    summary: string;
}

/** One category of bridge methods, in the order the panel shows them. */
export interface IpcCapabilityGroup {
    category:
        | "bridge"
        | "chat"
        | "turn"
        | "workspace"
        | "ui"
        | "config"
        | "other";
    methods: IpcCapability[];
}

/** What one export wrote (mirrors `PluginExportReport` in Rust). */
export interface PluginExportReport {
  id: string;
  /** Absolute path of the archive the user picked. */
  path: string;
  /** Files written, the manifest included. */
  files: number;
  /** Size of the archive on disk, in bytes. */
  bytes: number;
  /** Files left out: hidden ones, editor backups, settings without a schema. */
  skipped: number;
  /** Paths (relative to the plugin folder) of the hidden files, editor backups
   * and symlinks left out; a trailing `/` marks a folder. Absent on older backends. */
  skipped_names?: string[];
  /** Secret values removed from the packed config.yaml. */
  secrets_removed: number;
  /** Whether the archive carries the plugin's settings at all. */
  settings_exported: boolean;
  /** Why the settings stayed behind, when the schema could not be read. */
  settings_note: string | null;
}

/** What one import installed (mirrors `PluginImportReport` in Rust). */
export interface PluginImportReport {
  plugin: PluginView;
  dir: string;
  files: number;
  bytes: number;
  /** Where the copy this import replaced was moved; `null` for a fresh install. */
  replaced: string | null;
  /**
   * What the runtime check found once the files were in place: the interpreter
   * and the declared dependencies, installed. `null` when nothing was checked
   * (no app-data environment). A non-empty `problems` means the plugin is
   * installed but cannot start until each line is addressed.
   */
  runtime: PluginRuntimeReport | null;
}

/** One runtime preparation pass (mirrors `RuntimeReport` in Rust). */
export interface PluginRuntimeReport {
  /** One line per finding or command, in the order they were attempted. */
  lines: string[];
  /** What still has to happen before the plugin can start; each names its fix. */
  problems: string[];
}

export type PluginInstanceState = "starting" | "ready" | "failed" | "stopped";

/** One long-lived plugin instance (a spawned child or an attached service). */
export interface PluginInstanceView {
  plugin_id: string;
  /** `"<plugin>#<index>"`, the id the bus routes on. */
  label: string;
  index: number;
  generation: number;
  state: PluginInstanceState;
  pid: number | null;
  inflight: number;
  restarts: number;
  started_at_ms: number;
  last_error: string | null;
}

/** A `plugin.json` that could not be loaded; the rest still work. */
export interface PluginIssue {
  dir: string;
  error: string;
}

/** What a service plugin dials to attach to the bus. */
export interface PluginLinkEndpoint {
  protocol: string;
  host: string;
  port: number;
  /** `host:port`, ready to paste into a client. */
  address: string;
  /** Workspace secret every attach must present. */
  token: string;
}

/** Everything the plugin manager panel renders in one shot. */
export interface PluginManagerState {
  plugins: PluginEntry[];
  instances: PluginInstanceView[];
  endpoint: PluginLinkEndpoint | null;
  issues: PluginIssue[];
  /** Bumped whenever the registry or the settings change. */
  revision: number;
}

export type PluginFieldKind =
  | "text"
  | "multiline"
  | "number"
  | "integer"
  | "boolean"
  | "enum"
  | "path"
  | "secret"
  | "json"
  | "multiselect"
  | "list"
  | "keyvalue"
  | "url"
  | "color"
  | "code";

/**
 * A control hint from the schema, normalized by the backend into this closed
 * set — an unknown word there becomes `""`, never a broken form.
 */
export type PluginFieldPresentation =
  | ""
  | "dropdown"
  | "segmented"
  | "slider"
  | "textarea"
  | "file"
  | "directory";

export interface PluginFieldOption {
  value: string;
  label: string;
}

/** One settings field: schema plus its current value. */
export interface PluginConfigField {
  key: string;
  /** Wire name is `type` (the Rust field is renamed for that reason). */
  type: PluginFieldKind;
  title: string;
  description: string;
  placeholder: string;
  unit: string;
  value: unknown;
  /** `secret` fields never carry the value: `true` means one is stored. */
  has_value: boolean;
  required: boolean;
  min: number | null;
  max: number | null;
  step: number | null;
  max_length: number | null;
  options: PluginFieldOption[];
  /** Folded into the "advanced" disclosure. */
  advanced: boolean;
  reveal_when: { key: string; equals: unknown } | null;
  /** Declared default; `null` when the schema has none (always for `secret`). */
  default: unknown;
  presentation: PluginFieldPresentation;
  /** Columns to span in a two-column section. */
  span: number;
  max_items: number | null;
}

export interface PluginConfigSection {
  key: string;
  title: string;
  description: string;
  /** Static line under the description. */
  note: string;
  /** 1 or 2, already clamped by the backend. */
  columns: number;
  collapsed: boolean;
  fields: PluginConfigField[];
}

export interface PluginConfigForm {
  title: string;
  description: string;
  sections: PluginConfigSection[];
}

/** One validation failure; an empty `key` means the page, not a field. */
export interface PluginFieldError {
  key: string;
  message: string;
}

/** One plugin's settings page, as the window draws it. */
export interface PluginConfigView {
  plugin_id: string;
  mode: "schema" | "page" | "none";
  page: string | null;
  form: PluginConfigForm | null;
  errors: PluginFieldError[];
  /** The schema file exists but could not be parsed. */
  schema_error: string | null;
}

export interface PluginLogEntry {
  ts_ms: number;
  level: string;
  message: string;
}

/** One line of the plugin message bus audit ring. */
export interface PluginBusRecord {
  seq: number;
  ts_ms: number;
  kind: "request" | "reply" | "event" | "timeout" | "rejected";
  plugin: string;
  instance?: string;
  topic: string;
  tool?: string;
  ok?: boolean;
  duration_ms?: number;
  recipients: string[];
  detail: string;
}
