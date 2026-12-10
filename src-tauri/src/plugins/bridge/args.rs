use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use tauri::{AppHandle, Manager};


// ─── Arguments ───────────────────────────────────────────────────────────────

/// The `args` object of one call, read by wire name.
///
/// `invoke` takes camelCase keys and Tauri maps them onto snake_case parameters;
/// a plugin copying a call out of `src/api.ts` must not have to know that, so
/// both spellings resolve to the same value.
pub struct Args {
    map: Map<String, Value>,
}

impl Args {
    pub fn new(value: Value) -> Self {
        match value {
            Value::Object(map) => Self { map },
            _ => Self { map: Map::new() },
        }
    }

    pub(super) fn lookup(&self, key: &str) -> Option<&Value> {
        if let Some(value) = self.map.get(key) {
            return Some(value);
        }
        // `invoke` takes camelCase (`sessionId`), the command body takes
        // snake_case (`session_id`): both spellings must find the value, in
        // either direction, so a plugin can copy a call out of `src/api.ts`
        // unchanged and hand-written args still work.
        let snake = snake_case(key);
        if snake != key {
            if let Some(value) = self.map.get(&snake) {
                return Some(value);
            }
        }
        let camel = camel_case(&snake);
        if camel != key {
            if let Some(value) = self.map.get(&camel) {
                return Some(value);
            }
        }
        None
    }

    /// A required argument. The error names the key, not the Rust type.
    pub fn req<T: DeserializeOwned>(&self, key: &str) -> Result<T, String> {
        let value = self
            .lookup(key)
            .ok_or_else(|| format!("missing argument '{key}'"))?;
        serde_json::from_value(value.clone()).map_err(|err| format!("argument '{key}': {err}"))
    }

    /// An optional argument; `null` and absence are the same thing.
    pub fn opt<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, String> {
        match self.lookup(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => serde_json::from_value(value.clone())
                .map(Some)
                .map_err(|err| format!("argument '{key}': {err}")),
        }
    }
}

pub(super) fn snake_case(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);
    for (index, ch) in key.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if index > 0 && !out.ends_with('_') {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

pub(super) fn camel_case(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    let mut upper = false;
    for ch in key.chars() {
        if ch == '_' {
            upper = true;
            continue;
        }
        if upper {
            out.push(ch.to_ascii_uppercase());
            upper = false;
        } else {
            out.push(ch);
        }
    }
    out
}

// ─── Caller ──────────────────────────────────────────────────────────────────

/// Who asked: the instance the bus attributes the frame to.
///
/// The identity comes from the host's own bookkeeping (the reader task knows
/// which instance a line belongs to), never from the payload, so a plugin
/// cannot claim to be another one.
#[derive(Clone)]
pub struct Caller {
    pub plugin: String,
    pub instance: String,
    app: Option<AppHandle>,
}

impl Caller {
    pub fn new(app: Option<AppHandle>, plugin: &str, instance: &str) -> Self {
        Self {
            plugin: plugin.to_string(),
            instance: instance.to_string(),
            app,
        }
    }

    pub(super) fn app(&self) -> Result<&AppHandle, String> {
        self.app
            .as_ref()
            .ok_or_else(|| "the IPC bridge runs without an app handle".to_string())
    }

    /// The same state every `#[tauri::command]` receives, so the bridge can call
    /// the command bodies unchanged instead of keeping a second copy of them.
    pub(super) fn state(&self) -> Result<tauri::State<'_, crate::AppState>, String> {
        Ok(self.app()?.state::<crate::AppState>())
    }
}

