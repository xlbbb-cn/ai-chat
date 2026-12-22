//! Plugin system: manifests, instances and the plugin message bus.
//!
//! ```text
//! LLM  ->  tool ("plugin" / "plugin_<slug>_<tool>")
//!       ->  Plugin message bus        (ids, topics, audit, correlation)
//!       ->  plugin instance x N       (long-lived child processes, line JSON)
//! ```
//!
//! A plugin is a folder under `<workspace>/.data/plugins/<slug>/` with a
//! `plugin.json` manifest and an entry script (or its own `command`). Plugins
//! are **workspace-scoped**, like skills, scripts and the self-built MCP
//! roster: switching the workspace retires every instance, and the next call
//! re-spawns them rooted in the new tree.
//!
//! A plugin declares `instances: N`. The host keeps N child processes alive,
//! spreads requests over them (least in-flight, round-robin on ties) and
//! fails over to a sibling instance when one cannot take the message — that is
//! what "x N" buys: parallel capacity plus resilience without any thread pool
//! inside the plugin.
//!
//! The bus (`bus.rs`) is the only path between the tool layer and an instance.
//! Nothing writes to a child's stdin without a bus id, which is what makes
//! requests cancellable, observable (`plugin-bus` event) and testable.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::AppHandle;

pub mod bridge;
pub mod bus;
pub mod config;
pub mod instance;
pub mod link;
pub mod manager;
pub mod page;
pub mod package;
pub mod runtime;
#[cfg(test)]
mod tests;
pub mod tool;

pub use bus::{BusRecord, PluginBus, Reply};
pub use instance::{Instance, InstanceState};

// ─── Limits ──────────────────────────────────────────────────────────────────

/// Folder under `<workspace>/.data/` holding the plugins.
pub const PLUGINS_DIR_NAME: &str = "plugins";
/// Hard ceiling on installed plugins (a prompt/tool-list guard, not a disk one).
pub const MAX_PLUGINS: usize = 32;
/// Hard ceiling on `instances` per plugin.
pub const MAX_INSTANCES_PER_PLUGIN: u32 = 8;
/// Default `call_timeout_ms`.
pub const DEFAULT_CALL_TIMEOUT_MS: u64 = 30_000;
/// Ceiling for a single call, in ms.
pub const MAX_CALL_TIMEOUT_MS: u64 = 600_000;
/// How long a call may wait for a free bus slot before it is refused as
/// saturated (capped by the call's own timeout).
pub const MAX_SLOT_WAIT_MS: u64 = 5_000;
/// Cap on a plugin's own log ring.
pub const MAX_LOG_ENTRIES: usize = 200;
/// Cap on the per-plugin queue of instance events the model can poll.
pub const MAX_INSTANCE_EVENTS: usize = 64;
/// Cap on a single result handed back to the model.
pub const MAX_TOOL_RESULT_CHARS: usize = 24_000;
/// Cap on the toolbar menus one plugin may contribute.
pub const MAX_PLUGIN_MENUS: usize = 8;
/// Cap on the entries inside one toolbar menu.
pub const MAX_PLUGIN_MENU_ITEMS: usize = 16;
/// Longest toolbar menu label kept (characters).
pub const MAX_PLUGIN_MENU_LABEL_CHARS: usize = 40;
/// Longest toolbar menu tooltip kept (characters).
pub const MAX_PLUGIN_MENU_TITLE_CHARS: usize = 120;

pub const LOG_INFO: &str = "info";
pub const LOG_WARN: &str = "warn";
pub const LOG_ERROR: &str = "error";

// ─── Manifest ────────────────────────────────────────────────────────────────

/// How the entry script is executed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginRuntime {
    /// Derived from the entry's extension.
    #[default]
    Auto,
    Python,
    Node,
    /// `pwsh` on Windows, `bash` elsewhere.
    Shell,
    /// The entry is itself executable (compiled binary, file with a shebang).
    Exec,
}

impl PluginRuntime {
    pub fn name(&self) -> &'static str {
        match self {
            PluginRuntime::Auto => "auto",
            PluginRuntime::Python => "python",
            PluginRuntime::Node => "node",
            PluginRuntime::Shell => "shell",
            PluginRuntime::Exec => "exec",
        }
    }

    /// The interpreter plus the flags that come before the entry path.
    ///
    /// `extra_dirs` are searched before the inherited `PATH` — the host passes
    /// the mounted app-data environment directories (`env::tool_path_dirs`), so
    /// a `python` runtime resolves to the 3.13 venv rather than to a bare
    /// `python` that is a Windows Store stub or an unrelated install.
    pub fn interpreter(&self, extra_dirs: &[PathBuf]) -> Result<(String, Vec<String>), String> {
        let flags = |values: &[&str]| values.iter().map(|value| value.to_string()).collect();
        match self {
            PluginRuntime::Python => {
                resolve_first(&["python", "python3", "py"], extra_dirs)
                    .map(|program| (program, flags(&["-u"])))
                    .ok_or_else(|| {
                        "Python was not found on PATH (install it or set the plugin's `command`)"
                            .to_string()
                    })
            }
            PluginRuntime::Node => resolve_first(&["node", "nodejs"], extra_dirs)
                .map(|program| (program, flags(&[])))
                .ok_or_else(|| {
                    "Node.js was not found on PATH (install it or set the plugin's `command`)"
                        .to_string()
                }),
            PluginRuntime::Shell => crate::platform::plugin_shell_interpreter(extra_dirs),
            PluginRuntime::Exec | PluginRuntime::Auto => Err(
                "this runtime is started from the entry path itself, not an interpreter".to_string(),
            ),
        }
    }
}

fn resolve_first(candidates: &[&str], extra_dirs: &[PathBuf]) -> Option<String> {
    candidates.iter().find_map(|candidate| {
        crate::executable::resolve_executable_in(candidate, extra_dirs)
            .ok()
            .map(|path| path.to_string_lossy().to_string())
    })
}

impl Default for PluginManifest {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            version: String::new(),
            description: String::new(),
            runtime: PluginRuntime::Auto,
            command: String::new(),
            args: Vec::new(),
            entry: String::new(),
            env: HashMap::new(),
            instances: default_instances(),
            enabled: true,
            auto_start: true,
            call_timeout_ms: 0,
            tools: Vec::new(),
            subscriptions: Vec::new(),
            source: String::new(),
            transport: PluginTransport::Spawn,
            managed: false,
            config_schema: String::new(),
            config_page: String::new(),
            page_connect: Vec::new(),
            converters: Vec::new(),
            menus: Vec::new(),
            ipc: bridge::IpcPolicy::default(),
        }
    }
}

/// One document format a plugin converts for an `@file` mention.
///
/// The mention pipeline hands the plugin a workspace-relative path and takes
/// back text; the plugin opens the bytes itself, with its own interpreter and
/// its own format library. That split is deliberate: posting a 48 MiB container
/// through the JSON bus as base64 would cost more than it buys, and the format
/// knowledge is exactly what a parser plugin exists to own.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginConverter {
    /// Extension it answers to, no dot, compared case-insensitively.
    pub extension: String,
    /// What `#N` counts in the text it returns: `paragraph`, `slide`, `page`…
    /// Free text — the composer shows the word as written. Empty → `part`.
    #[serde(default)]
    pub unit: String,
    /// Tool that does the work. It receives `{path, extension, unit}` and
    /// returns the text of the document.
    pub tool: String,
    /// Separator between the units the returned text is made of (`"\n\n"` for
    /// paragraphs). Empty → the whole reply is one unit, so only `#1` works.
    #[serde(default = "default_converter_split")]
    pub split: String,
}

fn default_converter_split() -> String {
    "\n\n".to_string()
}

/// One tool a plugin exposes to the model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginTool {
    /// Tool name inside the plugin (`now`). Sanitised into the LLM-facing
    /// function name together with the plugin id.
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// JSON schema of the arguments. Empty → an object with no properties.
    #[serde(default)]
    pub parameters: Value,
    /// Bus topic the request goes to. Empty → the plugin id.
    #[serde(default)]
    pub topic: String,
}

/// What a toolbar menu entry opens when clicked.
///
/// The set is closed on purpose: a plugin can ask the window to do something
/// it already does for a user gesture, never anything new. Every target is
/// validated again on execution by the command that owns it (`open_web_target`
/// for `url`, `open_workspace_target` for `file`, the sidebar's panel set for
/// `panel`), so a malformed manifest fails closed instead of opening a hole.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PluginMenuAction {
    /// Open an external address in the user's browser (`http(s)` only).
    Url { url: String },
    /// Open one of the main window's sidebar panels.
    Panel { panel: String },
    /// Open (or reveal) a workspace file, sandboxed by the backend.
    File {
        path: String,
        /// `open` (default) or `reveal`.
        #[serde(default)]
        mode: String,
    },
    /// Open this plugin's settings in the plugin manager — the fallback when the
    /// plugin ships no `config_page`, and where the manifest and the instances
    /// are edited.
    Plugin,
    /// Open this plugin's own page (`config_page`) in a modal — the settings
    /// entry to give a plugin that declares one.
    Page,
}

/// One clickable entry inside a toolbar menu.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginMenuItem {
    /// Text the menu row shows. Required; an empty one drops the item.
    pub label: String,
    /// Tooltip / accessible name; falls back to the label when empty.
    #[serde(default)]
    pub title: String,
    pub action: PluginMenuAction,
}

/// One toolbar menu a plugin contributes to the main window.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginMenu {
    /// Text on the toolbar button. Required; an empty one drops the menu.
    pub label: String,
    /// Tooltip / accessible name for the button; falls back to the label.
    #[serde(default)]
    pub title: String,
    /// A small icon name from a fixed set (`link`, `book`, `globe`, `settings`,
    /// `file`, `history`, `tools`, `robot`, `plug`); anything else uses the
    /// plugin glyph.
    #[serde(default)]
    pub icon: String,
    /// The entries. One entry runs directly on click; several open a dropdown.
    #[serde(default)]
    pub items: Vec<PluginMenuItem>,
}

/// How a plugin provides its instances.
///
/// A plugin is a *service on the bus*, which a Rust, Node or Python process
/// can serve two ways: the app spawns it as a child and speaks stdio
/// (`spawn`), or it runs under its own supervisor and dials the bus endpoint
/// (`service`). `both` accepts either for the same plugin id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PluginTransport {
    #[default]
    Spawn,
    Service,
    Both,
}

/// `plugin.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginManifest {
    /// Always the folder name; a mismatch is rejected at load time.
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub runtime: PluginRuntime,
    /// Executable override; when set, `entry` is appended as the last argument.
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Entry script, relative to the plugin folder.
    #[serde(default)]
    pub entry: String,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default = "default_instances")]
    pub instances: u32,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Start the instances when the app opens the workspace (the first call
    /// starts them anyway; this is only about the warm pool).
    #[serde(default = "default_true")]
    pub auto_start: bool,
    /// Per-call reply deadline. `0` → [`DEFAULT_CALL_TIMEOUT_MS`].
    #[serde(default)]
    pub call_timeout_ms: u64,
    #[serde(default)]
    pub tools: Vec<PluginTool>,
    /// Bus topics this plugin listens to (`+/#` wildcards allowed). Empty →
    /// `<id>/#`.
    #[serde(default)]
    pub subscriptions: Vec<String>,
    /// `""` / `user`, or `self-evolution` for one the assistant wrote.
    #[serde(default)]
    pub source: String,
    /// Spawned child, attached service, or either.
    #[serde(default)]
    pub transport: PluginTransport,
    /// Start this `service` plugin's process from the app and hand it the bus
    /// endpoint as `PLUGIN_LINK_ADDRESS` / `PLUGIN_LINK_TOKEN`, instead of
    /// waiting for a supervisor of the user's own to dial in.
    #[serde(default, skip_serializing_if = "is_false")]
    pub managed: bool,
    /// Declarative settings page; defaults to `config.schema.yaml` when that
    /// file exists.
    #[serde(default)]
    pub config_schema: String,
    /// Bespoke settings page (plugin-relative HTML), for a plugin that needs
    /// more than a form. The schema still owns values and validation.
    #[serde(default)]
    pub config_page: String,
    /// Loopback services that page may reach: `http://127.0.0.1:8766`,
    /// `ws://127.0.0.1:8766`. The page's CSP names exactly this list, so a
    /// settings page can talk to the service it belongs to without the frame
    /// gaining a way off the machine (`page::page_connects` normalises it).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub page_connect: Vec<String>,
    /// Document formats this plugin converts for `@file` mentions
    /// (`doc_mentions.rs`): whatever it can read — `.epub`, `.rtf`, a scanner
    /// format of your own. Empty for a plugin that only exposes tools.
    #[serde(default)]
    pub converters: Vec<PluginConverter>,
    /// Menus this plugin contributes to the main window's toolbar. Each one
    /// opens a URL the plugin provides or another open action the window
    /// already has (a sidebar panel, a workspace file, the plugin's settings).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub menus: Vec<PluginMenu>,
    /// What the plugin may do through the IPC bridge (`plugins/bridge.rs`).
    /// Absent → closed: the app's command surface opens only when the manifest
    /// asks for it, and even then only for the names `allow` lists.
    #[serde(default, skip_serializing_if = "bridge::IpcPolicy::is_default")]
    pub ipc: bridge::IpcPolicy,
}

fn default_instances() -> u32 {
    1
}

fn default_true() -> bool {
    true
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl PluginManifest {
    /// `instances` clamped to a sane range (at least one process).
    pub fn instance_count(&self) -> u32 {
        self.instances.clamp(1, MAX_INSTANCES_PER_PLUGIN)
    }

    /// Whether the app may start this plugin itself.
    pub fn spawns_process(&self) -> bool {
        matches!(self.transport, PluginTransport::Spawn | PluginTransport::Both)
    }

    /// Whether this plugin may attach to the bus endpoint.
    pub fn accepts_service(&self) -> bool {
        matches!(self.transport, PluginTransport::Service | PluginTransport::Both)
    }

    /// Whether the app starts this plugin's process although it attaches to
    /// the bus instead of speaking stdio (`service` + `managed`).
    pub fn hosts_process(&self) -> bool {
        self.managed && self.transport == PluginTransport::Service
    }

    /// Schema file name inside the plugin folder.
    pub fn schema_file(&self) -> &str {
        if self.config_schema.is_empty() {
            config::SCHEMA_FILE
        } else {
            &self.config_schema
        }
    }

    pub fn call_timeout(&self) -> std::time::Duration {
        let millis = if self.call_timeout_ms == 0 {
            DEFAULT_CALL_TIMEOUT_MS
        } else {
            self.call_timeout_ms.min(MAX_CALL_TIMEOUT_MS)
        };
        std::time::Duration::from_millis(millis)
    }

    /// The runtime to launch with, resolving `auto` from the entry extension.
    pub fn resolved_runtime(&self) -> PluginRuntime {
        if self.runtime != PluginRuntime::Auto {
            return self.runtime;
        }
        runtime_from_entry(&self.entry)
    }

    /// Effective subscriptions (default: everything under the plugin id).
    pub fn effective_subscriptions(&self) -> Vec<String> {
        if self.subscriptions.is_empty() {
            return vec![format!("{}/#", self.id)];
        }
        self.subscriptions.clone()
    }

    /// Toolbar menus as the main window should render them.
    ///
    /// Sanitised here rather than rejected at load time: a menu is decoration
    /// beside the plugin's tools, so a bad label or an over-long list must not
    /// fail the whole manifest. Empty labels/items are dropped, labels and
    /// titles are trimmed to a length the toolbar can hold, and both counts are
    /// capped. Action validity is left to the command that runs it.
    pub fn toolbar_menus(&self) -> Vec<PluginMenu> {
        let mut menus = Vec::new();
        for menu in self.menus.iter().take(MAX_PLUGIN_MENUS) {
            let label = clamp_menu_text(&menu.label, MAX_PLUGIN_MENU_LABEL_CHARS);
            if label.is_empty() {
                continue;
            }
            let mut items = Vec::new();
            for item in menu.items.iter().take(MAX_PLUGIN_MENU_ITEMS) {
                let item_label = clamp_menu_text(&item.label, MAX_PLUGIN_MENU_LABEL_CHARS);
                if item_label.is_empty() {
                    continue;
                }
                // A `page` item without a page to show would be a button that
                // does nothing; the manifest already says whether one exists.
                if matches!(item.action, PluginMenuAction::Page)
                    && self.config_page.trim().is_empty()
                {
                    continue;
                }
                items.push(PluginMenuItem {
                    label: item_label,
                    title: clamp_menu_text(&item.title, MAX_PLUGIN_MENU_TITLE_CHARS),
                    action: item.action.clone(),
                });
            }
            if items.is_empty() {
                continue;
            }
            menus.push(PluginMenu {
                label,
                title: clamp_menu_text(&menu.title, MAX_PLUGIN_MENU_TITLE_CHARS),
                icon: menu.icon.trim().to_string(),
                items,
            });
        }
        menus
    }

    /// Sanity checks run at load time; the first failure is reported to the UI.
    fn validate(&self) -> Result<(), String> {
        if self.entry.trim().is_empty() && self.command.trim().is_empty() {
            return Err("the manifest has neither `entry` nor `command`".to_string());
        }
        if self.managed && self.transport != PluginTransport::Service {
            return Err(
                "`managed: true` needs `transport: \"service\"` — a `spawn` or `both` plugin is \
                 already started by the app"
                    .to_string(),
            );
        }
        if !self.command.trim().is_empty() {
            return Ok(());
        }
        match self.resolved_runtime() {
            PluginRuntime::Exec => Ok(()),
            PluginRuntime::Auto => Err(
                "`runtime` is `auto` but the entry extension is not recognised; set `runtime`"
                    .to_string(),
            ),
            _ => Ok(()),
        }
    }
}

fn runtime_from_entry(entry: &str) -> PluginRuntime {
    let extension = Path::new(entry)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match extension.as_str() {
        "py" => PluginRuntime::Python,
        "js" | "mjs" | "cjs" => PluginRuntime::Node,
        "ps1" | "sh" | "bash" => PluginRuntime::Shell,
        _ => PluginRuntime::Auto,
    }
}

/// Trim and clamp one toolbar menu string to `max` characters.
fn clamp_menu_text(text: &str, max: usize) -> String {
    text.trim().chars().take(max).collect()
}

/// A manifest plus where it lives.
#[derive(Debug, Clone)]
pub struct Plugin {
    /// Workspace root the plugin belongs to (children start in `dir`; the
    /// workspace reaches them through `PLUGIN_WORKSPACE` + the hello line).
    pub workspace: PathBuf,
    pub dir: PathBuf,
    pub manifest: PluginManifest,
}

impl Plugin {
    pub fn id(&self) -> &str {
        &self.manifest.id
    }

    /// LLM-facing tool names of this plugin (`plugin_<slug>_<tool>`).
    pub fn adapted_tool_names(&self) -> Vec<String> {
        self.manifest
            .tools
            .iter()
            .map(|tool| adapt_tool_name(&self.manifest.id, &tool.name))
            .collect()
    }
}

/// Sanitise one name segment for an OpenAI function name.
pub fn slugify_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_matches('_').to_string()
}

/// `plugin_<slug>_<tool>` — the function name the model sees.
pub fn adapt_tool_name(plugin_id: &str, tool: &str) -> String {
    format!(
        "plugin_{}_{}",
        slugify_segment(plugin_id),
        slugify_segment(tool)
    )
}

// ─── Views (IPC / tool output) ────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct PluginView {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub runtime: String,
    pub entry: String,
    pub command: String,
    pub enabled: bool,
    pub auto_start: bool,
    pub instances: u32,
    pub tools: Vec<String>,
    pub subscriptions: Vec<String>,
    pub menus: Vec<PluginMenu>,
    pub source: String,
    pub dir: String,
}

impl PluginView {
    fn of(plugin: &Plugin) -> Self {
        Self {
            id: plugin.manifest.id.clone(),
            name: if plugin.manifest.name.trim().is_empty() {
                plugin.manifest.id.clone()
            } else {
                plugin.manifest.name.clone()
            },
            version: plugin.manifest.version.clone(),
            description: plugin.manifest.description.clone(),
            runtime: plugin.manifest.resolved_runtime().name().to_string(),
            entry: plugin.manifest.entry.clone(),
            command: plugin.manifest.command.clone(),
            enabled: plugin.manifest.enabled,
            auto_start: plugin.manifest.auto_start,
            instances: plugin.manifest.instance_count(),
            tools: plugin.manifest.tools.iter().map(|tool| tool.name.clone()).collect(),
            subscriptions: plugin.manifest.effective_subscriptions(),
            menus: plugin.manifest.toolbar_menus(),
            source: plugin.manifest.source.clone(),
            dir: plugin.dir.to_string_lossy().to_string(),
        }
    }
}

/// Public view constructor for the IPC layer.
pub fn plugin_view(plugin: &Plugin) -> PluginView {
    PluginView::of(plugin)
}

#[derive(Debug, Clone, Serialize)]
pub struct InstanceView {
    pub plugin_id: String,
    pub label: String,
    pub index: u32,
    pub generation: u32,
    pub state: String,
    pub pid: Option<u32>,
    pub inflight: u32,
    pub restarts: u32,
    pub started_at_ms: u64,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PluginIssue {
    pub dir: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PluginDiagnostics {
    pub plugins: Vec<PluginView>,
    pub instances: Vec<InstanceView>,
    pub issues: Vec<PluginIssue>,
    pub dir: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PluginLogEntry {
    pub ts_ms: u64,
    pub level: String,
    pub message: String,
}

/// An event an instance pushed without a request (the asynchronous half of the
/// bus). Queued per plugin so the model can poll it with `plugin` action
/// `events`, and emitted live as `plugin-bus` for the UI.
#[derive(Debug, Clone, Serialize)]
pub struct PluginEvent {
    pub plugin_id: String,
    pub instance: String,
    pub topic: String,
    pub payload: Value,
    pub ts_ms: u64,
}

// ─── Discovery ───────────────────────────────────────────────────────────────

pub fn plugins_dir(workspace: &Path) -> PathBuf {
    crate::workspace::data_root(workspace).join(PLUGINS_DIR_NAME)
}

/// Everything under `<workspace>/.data/plugins` that looks like a plugin.
#[derive(Debug, Default)]
pub struct PluginRegistry {
    pub plugins: Vec<Plugin>,
    pub issues: Vec<PluginIssue>,
}

impl PluginRegistry {
    pub fn get(&self, id: &str) -> Option<&Plugin> {
        self.plugins.iter().find(|plugin| plugin.manifest.id == id)
    }

    pub fn enabled(&self) -> impl Iterator<Item = &Plugin> {
        self.plugins.iter().filter(|plugin| plugin.manifest.enabled)
    }

    /// Resolve an LLM-facing function name back to `(plugin, tool)`.
    pub fn resolve_adapted(&self, function_name: &str) -> Option<(&Plugin, &PluginTool)> {
        for plugin in self.enabled() {
            for tool in &plugin.manifest.tools {
                if adapt_tool_name(&plugin.manifest.id, &tool.name) == function_name {
                    return Some((plugin, tool));
                }
            }
        }
        None
    }

    /// The plugin converter for `extension` — enabled plugins only.
    ///
    /// Plugins are scanned in folder order, so two plugins claiming the same
    /// extension resolve the same way on every run. Same rule as the tool list:
    /// a result that depends on enumeration order is a bug nobody can
    /// reproduce.
    pub fn converter(&self, extension: &str) -> Option<(&Plugin, &PluginConverter)> {
        // A manifest that writes ".rtf" means "rtf": the dot is what the author
        // was looking at in the file name, not part of the extension.
        let extension = extension.trim().trim_start_matches('.');
        for plugin in self.enabled() {
            for converter in &plugin.manifest.converters {
                if converter
                    .extension
                    .trim()
                    .trim_start_matches('.')
                    .eq_ignore_ascii_case(extension)
                {
                    return Some((plugin, converter));
                }
            }
        }
        None
    }
}

pub fn load_plugins(workspace: &Path) -> PluginRegistry {
    let mut registry = PluginRegistry::default();
    let root = plugins_dir(workspace);
    let entries = match std::fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(_) => return registry,
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    for dir in dirs {
        let manifest_path = dir.join("plugin.json");
        if !manifest_path.is_file() {
            continue;
        }
        let folder = dir
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_string();
        let text = match std::fs::read_to_string(&manifest_path) {
            Ok(text) => text,
            Err(err) => {
                registry.issues.push(PluginIssue {
                    dir: dir.to_string_lossy().to_string(),
                    error: format!("plugin.json could not be read: {err}"),
                });
                continue;
            }
        };
        let mut manifest: PluginManifest = match serde_json::from_str(&text) {
            Ok(manifest) => manifest,
            Err(err) => {
                registry.issues.push(PluginIssue {
                    dir: dir.to_string_lossy().to_string(),
                    error: format!("plugin.json is not valid: {err}"),
                });
                continue;
            }
        };
        let slug = slugify_segment(&folder);
        if slug.is_empty() {
            registry.issues.push(PluginIssue {
                dir: dir.to_string_lossy().to_string(),
                error: "the folder name is not a usable plugin id".to_string(),
            });
            continue;
        }
        if !manifest.id.trim().is_empty() && slugify_segment(&manifest.id) != slug {
            registry.issues.push(PluginIssue {
                dir: dir.to_string_lossy().to_string(),
                error: format!(
                    "manifest id '{}' does not match the folder '{slug}'",
                    manifest.id
                ),
            });
            continue;
        }
        manifest.id = slug;
        if manifest.name.trim().is_empty() {
            manifest.name = manifest.id.clone();
        }
        manifest.instances = manifest.instance_count();
        manifest.subscriptions = manifest
            .effective_subscriptions()
            .into_iter()
            .filter_map(|topic| bus::normalize_topic(&topic, true).ok())
            .collect();
        if manifest.subscriptions.is_empty() {
            manifest.subscriptions = vec![format!("{}/#", manifest.id)];
        }
        if let Err(err) = manifest.validate() {
            registry.issues.push(PluginIssue {
                dir: dir.to_string_lossy().to_string(),
                error: err,
            });
            continue;
        }
        // `page_connect` is a security boundary, so it is normalised once
        // here: whatever the file says, the manifest keeps only loopback
        // entries with an explicit port, and each dropped entry becomes a
        // diagnostic instead of vanishing silently (`page::page_connects`).
        let (connects, rejected) = page::page_connects(&manifest.page_connect);
        for reason in rejected {
            registry.issues.push(PluginIssue {
                dir: dir.to_string_lossy().to_string(),
                error: reason,
            });
        }
        manifest.page_connect = connects;
        // `page_connect` is a security boundary, so it is normalised once
        // here: whatever the file says, the manifest keeps only loopback
        // entries with an explicit port, and each dropped entry becomes a
        // diagnostic instead of vanishing silently (`page::page_connects`).
        let (connects, rejected) = page::page_connects(&manifest.page_connect);
        for reason in rejected {
            registry.issues.push(PluginIssue {
                dir: dir.to_string_lossy().to_string(),
                error: reason,
            });
        }
        manifest.page_connect = connects;
        if registry.plugins.len() >= MAX_PLUGINS {
            registry.issues.push(PluginIssue {
                dir: dir.to_string_lossy().to_string(),
                error: format!("only the first {MAX_PLUGINS} plugins are loaded"),
            });
            break;
        }
        registry.plugins.push(Plugin {
            workspace: workspace.to_path_buf(),
            dir,
            manifest,
        });
    }
    registry
}

/// Persist one manifest (the panel writes what it edits).
pub fn save_plugin(workspace: &Path, manifest: &PluginManifest) -> Result<Plugin, String> {
    let slug = slugify_segment(&manifest.id);
    if slug.is_empty() {
        return Err("The plugin id is empty or has no letters/digits.".to_string());
    }
    let mut stored = manifest.clone();
    stored.id = slug;
    if let Err(err) = stored.validate() {
        return Err(err);
    }
    let dir = plugins_dir(workspace).join(&stored.id);
    std::fs::create_dir_all(&dir).map_err(|err| format!("could not create {}: {err}", dir.display()))?;
    let path = dir.join("plugin.json");
    let text = serde_json::to_string_pretty(&stored).map_err(|err| err.to_string())?;
    std::fs::write(&path, format!("{text}\n"))
        .map_err(|err| format!("could not write {}: {err}", path.display()))?;
    Ok(Plugin {
        workspace: workspace.to_path_buf(),
        dir,
        manifest: stored,
    })
}

/// Persist one plugin's `ipc` block, leaving the rest of the manifest alone.
///
/// The panel edits a section, not a file: this loads what is on disk, changes
/// the one field and writes it back, so a save cannot drop a tool, a setting or
/// a title. A closed default policy disappears from the file again
/// (`skip_serializing_if`), so a plugin that never uses the bridge keeps a
/// manifest with no `ipc` block in it.
pub fn save_plugin_ipc(
    workspace: &Path,
    id: &str,
    policy: &bridge::IpcPolicy,
) -> Result<Plugin, String> {
    let registry = load_plugins(workspace);
    let plugin = registry
        .get(id)
        .ok_or_else(|| format!("unknown plugin '{id}'"))?;
    let mut manifest = plugin.manifest.clone();
    manifest.ipc = policy.clone();
    save_plugin(workspace, &manifest)
}

/// Remove a plugin folder (manifest and its files) from the workspace.
pub fn delete_plugin(workspace: &Path, id: &str) -> Result<bool, String> {
    let slug = slugify_segment(id);
    if slug.is_empty() || slug != id {
        return Err(format!("'{id}' is not a valid plugin id"));
    }
    let dir = plugins_dir(workspace).join(&slug);
    if !dir.is_dir() {
        return Ok(false);
    }
    std::fs::remove_dir_all(&dir).map_err(|err| format!("could not delete {}: {err}", dir.display()))?;
    Ok(true)
}

// ─── Sink: the shared emitter the reader tasks use ───────────────────────────

/// How long one bus record may wait for company before the batch is emitted.
const BUS_BATCH_DELAY: std::time::Duration = std::time::Duration::from_millis(100);

/// Everything a background reader task needs (cheap to clone, no `AppState`
/// dependency — which is also what lets the tests drive it without Tauri).
#[derive(Clone)]
pub struct Sink {
    app: Option<AppHandle>,
    pub bus: Arc<PluginBus>,
    /// The plugin IPC bridge: the app's command surface, per-plugin gated.
    pub bridge: Arc<bridge::Bridge>,
    logs: Arc<Mutex<HashMap<String, VecDeque<PluginLogEntry>>>>,
    events: Arc<Mutex<HashMap<String, VecDeque<PluginEvent>>>>,
    bus_batch: Arc<BusBatch>,
}

impl Sink {
    fn new(app: Option<AppHandle>) -> Self {
        let bridge = Arc::new(bridge::Bridge::new(app.clone()));
        Self {
            app,
            bus: Arc::new(PluginBus::new()),
            bridge,
            logs: Arc::new(Mutex::new(HashMap::new())),
            events: Arc::new(Mutex::new(HashMap::new())),
            bus_batch: Arc::new(BusBatch::new()),
        }
    }

    /// The app-data directory the host mounts into plugin children — the same
    /// one `run_shell` takes its environment from. `None` when the sink has no
    /// app handle, which is how the tests drive this code path without Tauri:
    /// no mount, everything else unchanged.
    pub fn data_dir(&self) -> Option<PathBuf> {
        self.app.as_ref().and_then(crate::env::data_dir_from_app)
    }

    pub fn log(&self, plugin_id: &str, level: &str, message: impl Into<String>) {
        let entry = PluginLogEntry {
            ts_ms: crate::util::now_ms_u64(),
            level: level.to_string(),
            message: message.into(),
        };
        {
            let mut logs = crate::util::lock_recover(&self.logs);
            let ring = logs.entry(plugin_id.to_string()).or_default();
            if ring.len() >= MAX_LOG_ENTRIES {
                ring.pop_front();
            }
            ring.push_back(entry.clone());
        }
        if let Some(app) = &self.app {
            crate::events::emit(
                &app,
                crate::events::PLUGIN_LOG,
                json!({
                    "plugin_id": plugin_id,
                    "ts_ms": entry.ts_ms,
                    "level": entry.level,
                    "message": entry.message,
                }),
            );
        }
    }

    pub fn logs(&self, plugin_id: &str, limit: usize) -> Vec<PluginLogEntry> {
        let logs = crate::util::lock_recover(&self.logs);
        let Some(ring) = logs.get(plugin_id) else {
            return vec![];
        };
        let all: Vec<PluginLogEntry> = ring.iter().cloned().collect();
        if limit == 0 || limit >= all.len() {
            return all;
        }
        all[all.len() - limit..].to_vec()
    }

    pub fn clear_logs(&self, plugin_id: &str) {
        crate::util::lock_recover(&self.logs).remove(plugin_id);
    }

    /// Resolve a pending bus request; emits the `reply` record.
    pub fn resolve(&self, id: &str, reply: Reply) -> Option<BusRecord> {
        let record = self.bus.complete(id, reply)?;
        self.emit_bus(&record);
        Some(record)
    }

    pub fn emit_bus(&self, record: &BusRecord) {
        let Some(app) = &self.app else {
            return;
        };
        if !self.bus_batch.push(record.clone(), app) {
            // No runtime to flush on: emit the one record rather than hold it
            // in a buffer nothing will drain.
            crate::events::emit(app, crate::events::PLUGIN_BUS, record);
        }
    }

    pub fn emit_state(&self, instance: &Instance, state: &str) {
        if let Some(app) = &self.app {
            crate::events::emit(
                &app,
                crate::events::PLUGIN_STATE,
                json!({
                    "plugin_id": instance.plugin_id,
                    "instance": instance.label,
                    "state": state,
                    "pid": instance.pid(),
                }),
            );
        }
    }

    /// An unsolicited event from an instance: queued for the model, recorded on
    /// the bus, emitted for the UI.
    pub fn instance_event(&self, plugin_id: &str, instance: &str, topic: &str, payload: Value) {
        // The `ipc/` namespace belongs to the bridge: a call is answered by the
        // bridge, never queued for the model (bridge traffic in `plugin events`
        // would bury the events the model actually polls for).
        if bridge::is_bridge_topic(topic) {
            let caller = bridge::Caller::new(self.app.clone(), plugin_id, instance);
            bridge::submit(self.bridge.clone(), self.clone(), caller, topic, payload);
            return;
        }
        let event = PluginEvent {
            plugin_id: plugin_id.to_string(),
            instance: instance.to_string(),
            topic: topic.to_string(),
            payload,
            ts_ms: crate::util::now_ms_u64(),
        };
        {
            let mut events = crate::util::lock_recover(&self.events);
            let ring = events.entry(plugin_id.to_string()).or_default();
            if ring.len() >= MAX_INSTANCE_EVENTS {
                ring.pop_front();
            }
            ring.push_back(event.clone());
        }
        let record = self.bus.record_event(
            plugin_id,
            topic,
            &[instance.to_string()],
            format!("instance event from {instance}"),
        );
        self.emit_bus(&record);
    }

    pub fn events(&self, plugin_id: &str, drain: bool) -> Vec<PluginEvent> {
        let mut events = crate::util::lock_recover(&self.events);
        let Some(ring) = events.get_mut(plugin_id) else {
            return vec![];
        };
        let taken: Vec<PluginEvent> = ring.iter().cloned().collect();
        if drain {
            ring.clear();
        }
        taken
    }
}

/// Coalesces bus records into one `plugin-bus-batch` event.
///
/// One event per record cost a JSON serialization and a JS eval on every
/// webview for every request, reply and event — and it ran on the instance
/// reader task, so the webview's event pump throttled the bus itself. A reader
/// now only appends here; one task per sink drains the buffer into a single
/// array event, so ten messages in the window cost one eval.
struct BusBatch {
    buffer: Mutex<Vec<BusRecord>>,
    wake: tokio::sync::Notify,
    /// Set once the flush task is running, so the steady state is a load.
    started: AtomicBool,
}

impl BusBatch {
    fn new() -> Self {
        Self {
            buffer: Mutex::new(Vec::new()),
            wake: tokio::sync::Notify::new(),
            started: AtomicBool::new(false),
        }
    }

    /// Buffer one record and make sure a flush is on its way. `false` when no
    /// runtime could start the flush task, so the caller emits directly.
    fn push(self: &Arc<Self>, record: BusRecord, app: &AppHandle) -> bool {
        {
            let mut buffer = crate::util::lock_recover(&self.buffer);
            // A flood must not grow the buffer past the ring the UI can show:
            // the newest records are the ones worth a row.
            if buffer.len() >= bus::MAX_BUS_RECORDS {
                let overflow = buffer.len() + 1 - bus::MAX_BUS_RECORDS;
                buffer.drain(..overflow);
            }
            buffer.push(record);
        }
        self.wake.notify_one();
        if !self.started.load(Ordering::Acquire) {
            let Ok(handle) = tokio::runtime::Handle::try_current() else {
                return false;
            };
            if !self.started.swap(true, Ordering::AcqRel) {
                let batch = self.clone();
                let app = app.clone();
                handle.spawn(async move { batch.flush(app).await });
            }
        }
        true
    }

    /// Wait for traffic, let the burst gather for one window, then emit it.
    async fn flush(self: Arc<Self>, app: AppHandle) {
        loop {
            self.wake.notified().await;
            tokio::time::sleep(BUS_BATCH_DELAY).await;
            let records: Vec<BusRecord> = {
                let mut buffer = crate::util::lock_recover(&self.buffer);
                std::mem::take(&mut *buffer)
            };
            if records.is_empty() {
                continue;
            }
            crate::events::emit(&app, crate::events::PLUGIN_BUS_BATCH, &records);
        }
    }
}

// ─── Host: instance pool + policy ────────────────────────────────────────────

/// The app-wide plugin host: owns the bus, the per-plugin instance pools and
/// the restart / failover policy.
pub struct PluginHost {
    pub(crate) sink: Sink,
    pub(crate) instances: tokio::sync::Mutex<HashMap<String, Vec<Arc<Instance>>>>,
    /// The bus attach endpoint, bound on first use (`plugins/link.rs`).
    pub(crate) link: tokio::sync::Mutex<Option<link::LinkEndpoint>>,
    /// Connections that passed their hello and wait to be adopted.
    pub(crate) attach_rx:
        tokio::sync::Mutex<Option<tokio::sync::mpsc::UnboundedReceiver<link::Attachment>>>,
    /// Processes the app started for a `managed` service plugin. Such a plugin
    /// attaches to the bus on its own, so the instance pool holds its sockets,
    /// not its processes; the handles live here so `stop`, a disable, a
    /// workspace switch or app exit can end the processes too.
    managed_children: tokio::sync::Mutex<HashMap<String, Vec<instance::ManagedChild>>>,
    /// Capability tokens for `config_page` documents: token → the one plugin
    /// folder it unlocks (`plugins/page.rs`). Every page shares one scheme
    /// origin, so without a token one plugin's page could read another
    /// plugin's folder.
    pub(crate) page_scopes: Mutex<HashMap<String, page::PageScope>>,
    /// Serialises spawns, so two parallel tool calls cannot start the same
    /// plugin twice.
    start_lock: tokio::sync::Mutex<()>,
    revision: AtomicU64,
    cursor: AtomicU64,
}

impl PluginHost {
    pub fn new(app: Option<AppHandle>) -> Self {
        Self {
            sink: Sink::new(app),
            instances: tokio::sync::Mutex::new(HashMap::new()),
            link: tokio::sync::Mutex::new(None),
            attach_rx: tokio::sync::Mutex::new(None),
            managed_children: tokio::sync::Mutex::new(HashMap::new()),
            page_scopes: Mutex::new(HashMap::new()),
            start_lock: tokio::sync::Mutex::new(()),
            revision: AtomicU64::new(1),
            cursor: AtomicU64::new(0),
        }
    }

    pub fn sink(&self) -> &Sink {
        &self.sink
    }

    pub fn bus(&self) -> &PluginBus {
        &self.sink.bus
    }

    /// The IPC bridge: the policies of the started plugins, the audit ring and
    /// the backend → plugin event fan-out.
    pub fn bridge(&self) -> &Arc<bridge::Bridge> {
        &self.sink.bridge
    }

    /// Monotonic revision of the *effective* tool payload (plugins added,
    /// removed, enabled, disabled). A running turn rebuilds its tool list when
    /// it changes, exactly like the MCP revision.
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::SeqCst)
    }

    pub fn bump_revision(&self) -> u64 {
        self.revision.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn logs(&self, plugin_id: &str, limit: usize) -> Vec<PluginLogEntry> {
        self.sink.logs(plugin_id, limit)
    }

    pub fn bus_records(&self, limit: usize) -> Vec<BusRecord> {
        self.sink.bus.records(limit)
    }

    pub async fn status(&self) -> Vec<InstanceView> {
        let map = self.instances.lock().await;
        let mut views: Vec<InstanceView> = map
            .values()
            .flat_map(|list| list.iter().map(|instance| instance.view()))
            .collect();
        views.sort_by(|a, b| a.plugin_id.cmp(&b.plugin_id).then(a.index.cmp(&b.index)));
        views
    }

    /// Live instances of one plugin, dead ones dropped and shut down.
    async fn live_instances(&self, plugin_id: &str) -> Vec<Arc<Instance>> {
        let mut map = self.instances.lock().await;
        let Some(list) = map.get_mut(plugin_id) else {
            return vec![];
        };
        // A healthy pool costs one pass and one allocation (the returned
        // snapshot); the list is rebuilt only when something actually died.
        let mut dead: Vec<Arc<Instance>> = Vec::new();
        list.retain(|instance| {
            if instance.is_alive() {
                true
            } else {
                dead.push(instance.clone());
                false
            }
        });
        let live = list.clone();
        drop(map);
        for instance in dead {
            self.sink.log(
                plugin_id,
                LOG_WARN,
                format!("instance {} is gone; it will be respawned on demand", instance.label),
            );
            self.sink.emit_state(&instance, "failed");
            instance.shutdown(false).await;
        }
        live
    }

    /// The ready subset of [`PluginHost::live_instances`].
    async fn ready_instances(&self, plugin_id: &str) -> Vec<Arc<Instance>> {
        self.live_instances(plugin_id)
            .await
            .into_iter()
            .filter(|instance| instance.is_ready())
            .collect()
    }

    /// Make sure `instances` child processes are running for `plugin`.
    async fn ensure_started(&self, plugin: &Plugin) -> Result<usize, String> {
        if !plugin.manifest.enabled {
            return Err(format!("plugin '{}' is disabled", plugin.manifest.id));
        }
        // Starting a plugin is also starting its bridge: the policy lives in
        // the bridge for exactly as long as the plugin has instances.
        self.sink.bridge.attach(&plugin.manifest);
        if !plugin.manifest.spawns_process() {
            // Every service plugin needs the endpoint. A hosted one is then
            // started here; a supervised one is only adopted after it dials in.
            let endpoint = self.ensure_link(&plugin.workspace).await.ok();
            if plugin.manifest.hosts_process() {
                return self.ensure_managed_service(plugin, endpoint.as_ref()).await;
            }
            self.drain(&plugin.workspace).await;
            return self.live_count(&plugin.manifest.id).await;
        }
        let desired = plugin.manifest.instance_count();
        // The pool that is already up is the common case: one look at the
        // instance map answers it, without the endpoint lock, the start lock
        // or a prune of the pool.
        let ready = self.live_count(&plugin.manifest.id).await.unwrap_or(0);
        if ready as u32 >= desired {
            return Ok(ready);
        }
        // `spawn`/`both` children get the endpoint as well: a `both` plugin may
        // dial in for extra instances without copying anything out of a panel.
        let endpoint = self.endpoint().await;
        let _serialized = self.start_lock.lock().await;

        let mut live = self.live_instances(&plugin.manifest.id).await;
        let ready = live.iter().filter(|instance| instance.is_ready()).count();
        if ready as u32 >= desired {
            return Ok(ready);
        }

        let generation = live.first().map(|instance| instance.generation).unwrap_or(0) + 1;
        let mut first_error: Option<String> = None;
        while (live.len() as u32) < desired {
            let index = live.len() as u32;
            match instance::spawn(&self.sink, plugin, index, generation, endpoint.as_ref()).await {
                Ok(instance) => live.push(instance),
                Err(err) => {
                    self.sink.log(
                        &plugin.manifest.id,
                        LOG_ERROR,
                        format!("instance {index} could not start: {err}"),
                    );
                    if first_error.is_none() {
                        first_error = Some(err);
                    }
                    break;
                }
            }
        }
        if live.is_empty() {
            return Err(first_error.unwrap_or_else(|| "no instance could be started".to_string()));
        }
        let count = live.iter().filter(|instance| instance.is_ready()).count();
        // Registration happens in `instance::spawn` / `instance::attach`, the
        // moment the instance exists: a child may call back before it reports
        // ready, and a reply addressed to an unregistered instance is dropped
        // ("the instance is gone").
        self.instances
            .lock()
            .await
            .insert(plugin.manifest.id.clone(), live);
        if count == 0 {
            return Err(first_error.unwrap_or_else(|| {
                "the plugin process started but never reported ready".to_string()
            }));
        }
        Ok(count)
    }

    /// Start the processes of a `managed` service plugin and wait for them to
    /// dial the bus.
    ///
    /// The instance pool only ever holds the sockets (`instance::attach`), so
    /// the child handles are kept in `managed_children` for `stop`. Waiting is
    /// what makes the click honest: a plugin that never connects is an error
    /// naming the two environment variables it must read, not a silent "0".
    async fn ensure_managed_service(
        &self,
        plugin: &Plugin,
        endpoint: Option<&link::LinkEndpoint>,
    ) -> Result<usize, String> {
        let id = plugin.manifest.id.clone();
        let Some(endpoint) = endpoint else {
            return Err(format!(
                "plugin '{id}' is hosted by the app, but the plugin bus endpoint could not be bound"
            ));
        };
        let desired = plugin.manifest.instance_count();

        self.drain(&plugin.workspace).await;
        let attached = self.live_count(&id).await?;
        if attached as u32 >= desired {
            return Ok(attached);
        }

        let _serialized = self.start_lock.lock().await;
        self.drain(&plugin.workspace).await;
        let attached = self.live_count(&id).await?;
        if attached as u32 >= desired {
            return Ok(attached);
        }

        let mut first_error: Option<String> = None;
        {
            let mut pool = self.managed_children.lock().await;
            let children = pool.entry(id.clone()).or_default();
            // A process that exited on its own is reaped here, so the next
            // start replaces it instead of counting a dead child.
            children.retain_mut(instance::ManagedChild::is_running);
            while (children.len() as u32) < desired {
                let index = children.len() as u32;
                match instance::spawn_service(&self.sink, plugin, index, endpoint).await {
                    Ok(child) => children.push(child),
                    Err(err) => {
                        self.sink.log(
                            &id,
                            LOG_ERROR,
                            format!("service instance {index} could not start: {err}"),
                        );
                        if first_error.is_none() {
                            first_error = Some(err);
                        }
                        break;
                    }
                }
            }
        }

        let timeout = std::time::Duration::from_millis(instance::READY_TIMEOUT_MS);
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            self.drain(&plugin.workspace).await;
            let count = self.live_count(&id).await?;
            if count as u32 >= desired {
                return Ok(count);
            }
            if first_error.is_none() {
                // Every process we started is already gone: waiting out the
                // timeout would only delay the report.
                let mut pool = self.managed_children.lock().await;
                if let Some(children) = pool.get_mut(&id) {
                    if !children.is_empty()
                        && !children.iter_mut().any(instance::ManagedChild::is_running)
                    {
                        first_error = Some(format!(
                            "plugin '{id}' exited before it connected to the plugin bus (its \
                             stderr is in the plugin log)"
                        ));
                    }
                }
            }
            if let Some(err) = first_error.clone() {
                // The launcher itself failed: there is nothing left to wait for.
                self.kill_managed_children(&id).await;
                return Err(err);
            }
            if tokio::time::Instant::now() >= deadline {
                self.kill_managed_children(&id).await;
                return Err(format!(
                    "plugin '{id}' did not connect to the plugin bus within {} ms; the process \
                     the app started must dial PLUGIN_LINK_ADDRESS and send PLUGIN_LINK_TOKEN as \
                     the `token` of its hello line",
                    timeout.as_millis()
                ));
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    }

    /// End every process the app started for a `managed` service plugin.
    async fn kill_managed_children(&self, plugin_id: &str) -> usize {
        let removed = {
            let mut pool = self.managed_children.lock().await;
            pool.remove(plugin_id).unwrap_or_default()
        };
        let count = removed.len();
        // Dropping a `ManagedChild` kills its process tree.
        drop(removed);
        if count > 0 {
            self.sink
                .log(plugin_id, LOG_INFO, format!("{count} service process(es) stopped"));
        }
        count
    }

    /// Explicit start (panel / `plugin` action `start`): restart the pool.
    pub async fn start(&self, plugin: &Plugin) -> Result<usize, String> {
        self.stop(&plugin.manifest.id).await;
        self.ensure_started(plugin).await
    }

    pub async fn stop(&self, plugin_id: &str) -> usize {
        self.sink.bridge.detach(plugin_id);
        let removed = {
            let mut map = self.instances.lock().await;
            map.remove(plugin_id).unwrap_or_default()
        };
        let count = removed.len();
        for instance in removed {
            instance.shutdown(true).await;
        }
        // A hosted service keeps its own process, so closing the sockets above
        // is only half of stopping it.
        self.kill_managed_children(plugin_id).await;
        if count > 0 {
            self.sink
                .log(plugin_id, LOG_INFO, format!("{count} instance(s) stopped"));
        }
        count
    }

    /// Retire every instance (workspace switch, app exit, plugin system off).
    pub async fn stop_all(&self) {
        self.sink.bridge.detach_all();
        let all = {
            let mut map = self.instances.lock().await;
            std::mem::take(&mut *map)
        };
        for (_, list) in all {
            for instance in list {
                instance.shutdown(true).await;
            }
        }
        let children = {
            let mut pool = self.managed_children.lock().await;
            std::mem::take(&mut *pool)
        };
        drop(children);
    }

    /// Round-robin over the least busy ready instances.
    fn pick(&self, candidates: &[Arc<Instance>]) -> Option<Arc<Instance>> {
        if candidates.is_empty() {
            return None;
        }
        let cursor = self.cursor.fetch_add(1, Ordering::SeqCst) as usize;
        let start = cursor % candidates.len();
        let mut best = start;
        let mut best_load = candidates[start].inflight();
        for step in 1..candidates.len() {
            let index = (start + step) % candidates.len();
            let load = candidates[index].inflight();
            if load < best_load {
                best = index;
                best_load = load;
            }
        }
        Some(candidates[best].clone())
    }

    /// Send one tool request through the bus to a live instance and wait for
    /// the reply. Fails over once to a sibling instance when the first one
    /// cannot take the message.
    pub async fn call(
        &self,
        plugin: &Plugin,
        tool: &str,
        topic: &str,
        args: Value,
        timeout: std::time::Duration,
    ) -> Result<String, String> {
        // A service that attached since the last touch becomes an instance of
        // this plugin before we go looking for one.
        self.drain(&plugin.workspace).await;
        self.ensure_started(plugin).await?;
        let candidates = self.ready_instances(&plugin.id()).await;
        if candidates.is_empty() {
            return Err(format!(
                "plugin '{}' has no ready instance (see `plugin` action \"logs\")",
                plugin.id()
            ));
        }
        let topic = bus::normalize_topic(topic, false).unwrap_or_else(|_| plugin.id().to_string());
        let attempts = candidates.len().min(2);
        let mut errors: Vec<String> = Vec::new();
        // A full bus is backpressure, not a refusal: wait for a slot for as
        // long as the call itself may take, capped so a wedged queue still
        // fails with a reason instead of hanging the turn.
        let slot_wait = timeout.min(std::time::Duration::from_millis(MAX_SLOT_WAIT_MS));

        for _ in 0..attempts {
            let Some(instance) = self.pick(&candidates) else {
                break;
            };
            let pending = match self
                .sink
                .bus
                .begin_awaiting(plugin.id(), &instance.label, &topic, tool, slot_wait)
                .await
            {
                Ok(pending) => pending,
                Err(saturated) => return Err(saturated.message()),
            };
            // Covers the one path that reaches neither `complete` nor the
            // explicit expires below: this future being dropped. `pending.id`
            // moves into the frame on the next line, so the guard takes its own
            // copy here.
            let _pending_guard = self.sink.bus.guard(&pending);
            let _inflight = instance.mark_inflight();
            let request = json!({
                "type": "request",
                "id": pending.id,
                "topic": pending.topic,
                "tool": tool,
                "args": args,
                "timeout_ms": timeout.as_millis() as u64,
            });
            if let Err(err) = instance.send_line(&request).await {
                self.sink.bus.expire(&pending.id);
                instance.set_state(InstanceState::Failed(err.clone()));
                self.sink.emit_state(&instance, "failed");
                self.sink.log(&plugin.id(), LOG_WARN, err.clone());
                errors.push(err);
                continue;
            }
            match tokio::time::timeout(timeout, pending.rx).await {
                Ok(Ok(reply)) => return Ok(reply.text()),
                Ok(Err(_)) => {
                    errors.push(format!("{} closed the reply channel", instance.label));
                }
                Err(_) => {
                    if let Some(record) = self.sink.bus.expire(&pending.id) {
                        self.sink.emit_bus(&record);
                    }
                    errors.push(format!(
                        "{} did not reply within {} ms",
                        instance.label,
                        timeout.as_millis()
                    ));
                }
            }
        }

        Err(format!(
            "plugin '{}' tool '{}' failed: {}",
            plugin.id(),
            tool,
            errors.join("; ")
        ))
    }

    /// Fire-and-forget publish: fan one event out to every instance whose
    /// plugin subscribes to `topic`.
    pub async fn publish(
        &self,
        registry: &PluginRegistry,
        topic: &str,
        payload: Value,
    ) -> Result<Vec<String>, String> {
        let topic = bus::normalize_topic(topic, false)?;
        let all = {
            let map = self.instances.lock().await;
            map.iter()
                .flat_map(|(plugin_id, list)| {
                    list.iter()
                        .map(move |instance| (plugin_id.clone(), instance.clone()))
                })
                .collect::<Vec<_>>()
        };
        // One frame for every recipient and the subscription list resolved
        // once per plugin, not once per instance.
        let event = json!({
            "type": "event",
            "topic": topic,
            "payload": payload,
            "sender": "host",
            "ts_ms": crate::util::now_ms_u64(),
        });
        let mut subscriptions: HashMap<String, Vec<String>> = HashMap::new();
        let mut targets: Vec<(String, Arc<Instance>)> = Vec::new();
        for (plugin_id, instance) in all {
            let Some(plugin) = registry.get(&plugin_id) else {
                continue;
            };
            if !instance.is_ready() {
                continue;
            }
            let filters = subscriptions
                .entry(plugin_id.clone())
                .or_insert_with(|| plugin.manifest.effective_subscriptions());
            let subscribed = filters
                .iter()
                .any(|filter| crate::topic::matches(filter, &topic));
            if !subscribed {
                continue;
            }
            targets.push((plugin_id, instance));
        }
        // Fan out concurrently: one wedged instance costs its own write
        // timeout instead of every later recipient's.
        let results = futures_util::future::join_all(
            targets.iter().map(|(plugin_id, instance)| {
                let event = &event;
                async move {
                    match instance.send_line(event).await {
                        Ok(()) => Ok(instance.label.clone()),
                        Err(err) => Err((plugin_id.clone(), err)),
                    }
                }
            }),
        )
        .await;
        let mut recipients: Vec<String> = Vec::new();
        for result in results {
            match result {
                Ok(label) => recipients.push(label),
                Err((plugin_id, err)) => self.sink.log(&plugin_id, LOG_WARN, err),
            }
        }
        let detail = if recipients.is_empty() {
            format!("no instance subscribed to '{topic}'")
        } else {
            format!("delivered to {} instance(s)", recipients.len())
        };
        let record = self
            .sink
            .bus
            .record_event("bus", &topic, &recipients, detail.clone());
        self.sink.emit_bus(&record);
        if recipients.is_empty() {
            return Err(format!("no plugin instance subscribed to '{topic}' ({detail})"));
        }
        Ok(recipients)
    }
}

// ─── Convenience used by the tool + IPC layers ───────────────────────────────

/// `plugin` tool result cap (the dispatcher truncates generic tool output, but
/// a plugin answer is usually a document and deserves its own limit first).
pub fn cap_result(text: String) -> String {
    if text.chars().count() <= MAX_TOOL_RESULT_CHARS {
        return text;
    }
    let head: String = text.chars().take(MAX_TOOL_RESULT_CHARS).collect();
    format!("{head}\n\n… (plugin result truncated)")
}
