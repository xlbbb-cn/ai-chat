//! Per-plugin configuration for the plugin manager window.
//!
//! A plugin ships a declarative schema (`config.schema.yaml`) next to its
//! manifest; the manager renders it as a generic form, so a Rust, Node or
//! Python service gets a config page without any frontend code of its own.
//! A plugin that needs a bespoke page instead declares `config_page` in
//! `plugin.json` and the window loads that document — the schema still owns
//! the values, defaults and validation either way.
//!
//! Values live in `config.yaml` in the plugin folder, which keeps a plugin
//! folder self-contained and copyable. Secrets are stored there in clear text
//! (the folder is workspace state, like a skill) but never leave the backend
//! through a form read: `form()` masks them and reports `has_value` instead.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// Schema file name inside a plugin folder.
pub const SCHEMA_FILE: &str = "config.schema.yaml";
/// Values file name inside a plugin folder (owned by the manager).
pub const VALUES_FILE: &str = "config.yaml";
/// What a secret field reads back as; a save echoes it to mean "unchanged".
pub const SECRET_MASK: &str = "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    #[default]
    Text,
    Multiline,
    Number,
    Integer,
    Boolean,
    /// One of `options[].value`.
    Enum,
    /// A workspace- or plugin-relative path; the form offers a picker.
    Path,
    /// Stored, never echoed back in clear text.
    Secret,
    /// Free-form JSON, edited as text.
    Json,
    /// One or more of `options[].value`: an array of strings.
    Multiselect,
    /// A plain list of strings (`["a", "b"]`): a tag editor.
    List,
    /// An object of names to values: a key/value row editor. Stored sorted by
    /// key, because `serde_json`'s map has no insertion order to keep.
    #[serde(rename = "keyvalue")]
    KeyValue,
    /// `http://` or `https://` only, so a paste of `example.com` is caught here.
    Url,
    /// `#RGB` or `#RRGGBB`, normalized to lower-case `#RRGGBB`.
    Color,
    /// `Multiline` in a monospace, unwrapped box: a snippet or a header block.
    Code,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldOption {
    pub value: String,
    #[serde(default)]
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RevealWhen {
    pub key: String,
    pub equals: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Field {
    pub key: String,
    #[serde(default, rename = "type")]
    pub kind: FieldKind,
    /// Label under the input. `label:` reads the same: schemas are written by
    /// hand, and an alias beats a silently empty label.
    #[serde(default, alias = "label")]
    pub title: String,
    /// Hint line under the label; `help:` reads the same.
    #[serde(default, alias = "help")]
    pub description: String,
    #[serde(default)]
    pub placeholder: String,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub default: Option<Value>,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub step: Option<f64>,
    #[serde(default)]
    pub max_length: Option<usize>,
    #[serde(default)]
    pub options: Vec<FieldOption>,
    /// Collapsed under "advanced" so the common case stays short.
    #[serde(default)]
    pub advanced: bool,
    #[serde(default)]
    pub reveal_when: Option<RevealWhen>,
    /// Layout hint for the renderer; empty means "auto". Declared as a plain
    /// string on purpose — this is how a control is drawn, not what is stored,
    /// so an unknown or misspelled value falls back to `auto` instead of
    /// failing the whole schema.
    #[serde(default)]
    pub presentation: String,
    /// Columns to span in a two-column section (1 or 2, clamped).
    #[serde(default)]
    pub span: Option<u8>,
    /// Cap for `list`, `multiselect` and `keyvalue`.
    #[serde(default)]
    pub max_items: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Section {
    /// Anchor and form id — not user text. `load_schema` derives one from the
    /// title when a hand-written schema leaves it out.
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    /// A static line under the description: what the section is for, not a field.
    #[serde(default, alias = "hint")]
    pub note: String,
    /// 1 (default) or 2 columns of fields.
    #[serde(default)]
    pub columns: Option<u8>,
    /// Draw the section folded; the summary line still shows the title.
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigSchema {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub sections: Vec<Section>,
}

fn default_version() -> u32 {
    1
}

/// One field as the window renders it: schema plus the current value.
#[derive(Debug, Clone, Serialize)]
pub struct FormField {
    pub key: String,
    #[serde(rename = "type")]
    pub kind: FieldKind,
    pub title: String,
    pub description: String,
    pub placeholder: String,
    pub unit: String,
    pub value: Value,
    /// `Secret` fields carry no value; `true` means one is stored.
    pub has_value: bool,
    pub required: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub max_length: Option<usize>,
    pub options: Vec<FieldOption>,
    pub advanced: bool,
    pub reveal_when: Option<RevealWhen>,
    /// Declared default, `null` when the schema has none. A `Secret` never
    /// carries one: the schema is a file in the repository, not a vault.
    pub default: Value,
    /// Normalized hint (`""` = auto) out of the documented set.
    pub presentation: String,
    pub span: u8,
    pub max_items: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FormSection {
    pub key: String,
    pub title: String,
    pub description: String,
    pub note: String,
    /// 1 or 2, already clamped — the window draws a grid from it.
    pub columns: u8,
    pub collapsed: bool,
    pub fields: Vec<FormField>,
}

/// Everything the manager window needs to draw one plugin's settings.
#[derive(Debug, Clone, Serialize)]
pub struct ConfigForm {
    pub title: String,
    pub description: String,
    pub sections: Vec<FormSection>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FieldError {
    pub key: String,
    pub message: String,
}

pub fn schema_path(dir: &Path, file: &str) -> PathBuf {
    dir.join(file)
}

pub fn values_path(dir: &Path) -> PathBuf {
    dir.join(VALUES_FILE)
}

/// Read the schema; `Ok(None)` when the plugin has none (no config page).
pub fn load_schema(dir: &Path, file: &str) -> Result<Option<ConfigSchema>, String> {
    let path = schema_path(dir, file);
    if !path.is_file() {
        return Ok(None);
    }
    let raw =
        std::fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut schema: ConfigSchema =
        serde_yaml::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display()))?;
    if schema.title.is_empty() {
        schema.title = "Settings".to_string();
    }
    normalize_section_keys(&mut schema);
    Ok(Some(schema))
}

/// Give every section a unique, non-empty key.
///
/// The key is an anchor rather than plugin content, so a schema that omits it —
/// or repeats one — still loads: the title seeds it, and a title without ASCII
/// letters falls back to the section's position.
fn normalize_section_keys(schema: &mut ConfigSchema) {
    let mut taken: Vec<String> = Vec::new();
    for (index, section) in schema.sections.iter_mut().enumerate() {
        let mut seeded = super::slugify_segment(&section.key);
        if seeded.is_empty() {
            seeded = super::slugify_segment(&section.title);
        }
        if seeded.is_empty() {
            seeded = format!("section_{}", index + 1);
        }
        let mut key = seeded.clone();
        let mut attempt = 2;
        while taken.contains(&key) {
            key = format!("{seeded}_{attempt}");
            attempt += 1;
        }
        taken.push(key.clone());
        section.key = key;
    }
}

/// Read the stored values (missing file = empty).
pub fn load_values(dir: &Path) -> Map<String, Value> {
    let path = values_path(dir);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Map::new();
    };
    match serde_yaml::from_str::<Value>(&raw) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

/// Persist values as a stable, human-diffable YAML mapping.
pub fn write_values(dir: &Path, values: &Map<String, Value>) -> Result<(), String> {
    let path = values_path(dir);
    let text = serde_yaml::to_string(&Value::Object(values.clone()))
        .map_err(|e| format!("serialize values: {e}"))?;
    std::fs::write(&path, text).map_err(|e| format!("write {}: {e}", path.display()))
}

/// Declared fields, in schema order.
pub fn fields(schema: &ConfigSchema) -> Vec<&Field> {
    schema
        .sections
        .iter()
        .flat_map(|s| s.fields.iter())
        .collect()
}

/// Declared keys with their defaults, before stored values are applied.
fn defaults(schema: &ConfigSchema) -> Map<String, Value> {
    let mut out = Map::new();
    for field in fields(schema) {
        if let Some(default) = &field.default {
            out.insert(field.key.clone(), default.clone());
        }
    }
    out
}

/// Defaults overlaid with stored values, restricted to declared keys.
///
/// This is what a plugin receives: it never sees a stale key that the schema
/// no longer declares.
pub fn effective(schema: &ConfigSchema, stored: &Map<String, Value>) -> Map<String, Value> {
    let mut out = defaults(schema);
    for field in fields(schema) {
        if let Some(value) = stored.get(&field.key) {
            out.insert(field.key.clone(), value.clone());
        }
    }
    out
}

/// Coerce and validate form input, returning the values to persist.
///
/// `input` holds raw form values. A `Secret` field set to `null`, absent, or
/// echoing [`SECRET_MASK`] keeps the stored secret; an empty string clears it.
pub fn validate(
    schema: &ConfigSchema,
    stored: &Map<String, Value>,
    input: &Value,
) -> Result<Map<String, Value>, Vec<FieldError>> {
    let Some(input) = input.as_object() else {
        return Err(vec![FieldError {
            key: String::new(),
            message: "expected an object of field values".into(),
        }]);
    };
    let mut out = Map::new();
    let mut errors = Vec::new();
    for field in fields(schema) {
        let raw = input.get(&field.key);
        if field.kind == FieldKind::Secret {
            match raw {
                None | Some(Value::Null) => {
                    if let Some(previous) = stored.get(&field.key) {
                        out.insert(field.key.clone(), previous.clone());
                    }
                    continue;
                }
                Some(Value::String(text)) if text == SECRET_MASK => {
                    if let Some(previous) = stored.get(&field.key) {
                        out.insert(field.key.clone(), previous.clone());
                    }
                    continue;
                }
                Some(Value::String(text)) if text.is_empty() => continue,
                _ => {}
            }
        }
        let Some(raw) = raw.filter(|v| !v.is_null()) else {
            if field.required {
                errors.push(FieldError {
                    key: field.key.clone(),
                    message: "required".into(),
                });
            }
            continue;
        };
        match coerce(field, raw) {
            Ok(value) => {
                out.insert(field.key.clone(), value);
            }
            Err(message) => errors.push(FieldError {
                key: field.key.clone(),
                message,
            }),
        }
    }
    if errors.is_empty() {
        Ok(out)
    } else {
        Err(errors)
    }
}

fn coerce(field: &Field, raw: &Value) -> Result<Value, String> {
    let value = match field.kind {
        FieldKind::Number => {
            let number = match raw {
                Value::Number(n) => n.as_f64(),
                Value::String(s) => s.trim().parse::<f64>().ok(),
                _ => None,
            }
            .ok_or_else(|| "expected a number".to_string())?;
            if !number.is_finite() {
                return Err("expected a finite number".into());
            }
            if let Some(min) = field.min {
                if number < min {
                    return Err(format!("must be at least {min}"));
                }
            }
            if let Some(max) = field.max {
                if number > max {
                    return Err(format!("must be at most {max}"));
                }
            }
            serde_json::json!(number)
        }
        FieldKind::Integer => {
            let number = match raw {
                Value::Number(n) => n.as_f64(),
                Value::String(s) => s.trim().parse::<f64>().ok(),
                _ => None,
            }
            .ok_or_else(|| "expected a whole number".to_string())?;
            if number.fract() != 0.0 {
                return Err("expected a whole number".into());
            }
            if let Some(min) = field.min {
                if number < min {
                    return Err(format!("must be at least {min}"));
                }
            }
            if let Some(max) = field.max {
                if number > max {
                    return Err(format!("must be at most {max}"));
                }
            }
            serde_json::json!(number as i64)
        }
        FieldKind::Boolean => match raw {
            Value::Bool(flag) => Value::Bool(*flag),
            Value::String(text) if text == "true" || text == "1" => Value::Bool(true),
            Value::String(text) if text == "false" || text == "0" => Value::Bool(false),
            _ => return Err("expected true or false".into()),
        },
        FieldKind::Enum => {
            let text = raw.as_str().ok_or_else(|| "expected text".to_string())?;
            if !field.options.is_empty() && !field.options.iter().any(|o| o.value == text) {
                return Err(format!(
                    "not one of: {}",
                    field
                        .options
                        .iter()
                        .map(|o| o.value.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            Value::String(text.to_string())
        }
        FieldKind::Multiselect => {
            let items = text_items(raw).ok_or_else(|| "expected a list of text".to_string())?;
            for item in &items {
                if !field.options.is_empty() && !field.options.iter().any(|o| &o.value == item) {
                    return Err(format!(
                        "not one of: {}",
                        field
                            .options
                            .iter()
                            .map(|o| o.value.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
            }
            check_count(field, items.len())?;
            Value::Array(items.into_iter().map(Value::String).collect())
        }
        FieldKind::List => {
            let items = text_items(raw).ok_or_else(|| "expected a list of text".to_string())?;
            check_count(field, items.len())?;
            Value::Array(items.into_iter().map(Value::String).collect())
        }
        FieldKind::KeyValue => {
            let pairs = text_pairs(raw)
                .ok_or_else(|| "expected a mapping of names to values".to_string())?;
            check_count(field, pairs.len())?;
            let mut map = Map::new();
            for (key, value) in pairs {
                if map.insert(key.clone(), Value::String(value)).is_some() {
                    return Err(format!("duplicate entry: {key}"));
                }
            }
            Value::Object(map)
        }
        FieldKind::Url => {
            let text = raw
                .as_str()
                .ok_or_else(|| "expected text".to_string())?
                .trim();
            if text.is_empty() {
                return Err("must not be empty".into());
            }
            let scheme = text.to_ascii_lowercase();
            if !(scheme.starts_with("http://") || scheme.starts_with("https://")) {
                return Err("expected an http:// or https:// URL".into());
            }
            if let Some(limit) = field.max_length {
                if text.chars().count() > limit {
                    return Err(format!("must be at most {limit} characters"));
                }
            }
            Value::String(text.to_string())
        }
        FieldKind::Color => {
            let text = raw
                .as_str()
                .ok_or_else(|| "expected text".to_string())?
                .trim();
            let hex = text.strip_prefix('#').unwrap_or(text).to_ascii_lowercase();
            if !(hex.len() == 3 || hex.len() == 6) || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err("expected a colour like #1f6feb".into());
            }
            // `input[type=color]` only speaks six digits, so shorten-on-input
            // would come back expanded on the next read.
            let full: String = if hex.len() == 3 {
                hex.chars().flat_map(|c| [c, c]).collect()
            } else {
                hex
            };
            Value::String(format!("#{full}"))
        }
        FieldKind::Json => match raw {
            Value::String(text) if text.trim().is_empty() => return Ok(Value::Null),
            Value::String(text) => {
                serde_json::from_str::<Value>(text).map_err(|e| format!("invalid JSON: {e}"))?
            }
            other => other.clone(),
        },
        FieldKind::Text
        | FieldKind::Multiline
        | FieldKind::Code
        | FieldKind::Path
        | FieldKind::Secret => {
            let text = raw.as_str().ok_or_else(|| "expected text".to_string())?;
            let text = text.trim();
            if text.is_empty() {
                return Err("must not be empty".into());
            }
            if let Some(limit) = field.max_length {
                if text.chars().count() > limit {
                    return Err(format!("must be at most {limit} characters"));
                }
            }
            Value::String(text.to_string())
        }
    };
    Ok(value)
}

/// Trimmed, non-empty, de-duplicated text items out of an array, or out of one
/// string separated by commas or newlines. `None` means "not a list".
fn text_items(raw: &Value) -> Option<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    {
        let mut push = |text: &str| {
            let text = text.trim();
            if !text.is_empty() && !out.iter().any(|item| item == text) {
                out.push(text.to_string());
            }
        };
        match raw {
            Value::Null => {}
            Value::String(text) => {
                for part in text.split(|c: char| c == ',' || c == '\n') {
                    push(part);
                }
            }
            Value::Array(items) => {
                for item in items {
                    match item {
                        Value::String(text) => push(text),
                        Value::Number(_) | Value::Bool(_) => push(&item.to_string()),
                        _ => return None,
                    }
                }
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Name/value pairs out of a mapping, a `[{ key, value }]` array (what the form
/// holds while the user types) or `name=value` lines. Blank rows are dropped, so
/// an editor that always shows one empty row is not an error.
fn text_pairs(raw: &Value) -> Option<Vec<(String, String)>> {
    let mut out: Vec<(String, String)> = Vec::new();
    match raw {
        Value::Null => {}
        Value::Object(map) => {
            for (key, value) in map {
                let key = key.trim();
                if key.is_empty() {
                    continue;
                }
                out.push((key.to_string(), scalar_text(value)?));
            }
        }
        Value::Array(items) => {
            for item in items {
                let Value::Object(entry) = item else {
                    return None;
                };
                let key = entry
                    .get("key")
                    .and_then(|key| key.as_str())
                    .unwrap_or("")
                    .trim();
                if key.is_empty() {
                    continue;
                }
                let value = match entry.get("value") {
                    Some(value) => scalar_text(value)?,
                    None => String::new(),
                };
                out.push((key.to_string(), value));
            }
        }
        Value::String(text) => {
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let (key, value) = line.split_once('=').unwrap_or((line, ""));
                let key = key.trim();
                if key.is_empty() {
                    continue;
                }
                out.push((key.to_string(), value.trim().to_string()));
            }
        }
        _ => return None,
    }
    Some(out)
}

/// One scalar as text; nested JSON has no single-line spelling, so it is refused.
fn scalar_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(_) | Value::Bool(_) => Some(value.to_string()),
        Value::Null => Some(String::new()),
        _ => None,
    }
}

fn check_count(field: &Field, len: usize) -> Result<(), String> {
    if let Some(max) = field.max_items {
        if len > max {
            return Err(format!("at most {max} entries"));
        }
    }
    Ok(())
}

/// Normalize a `presentation:` hint from a hand-written schema.
///
/// Only the documented words survive; anything else is dropped so the renderer
/// applies its own default instead of guessing at a typo.
fn presentation_of(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "dropdown" | "select" => "dropdown",
        "segmented" | "radio" | "chips" => "segmented",
        "slider" | "range" => "slider",
        "textarea" | "multiline" => "textarea",
        "file" => "file",
        "directory" | "folder" => "directory",
        _ => "",
    }
    .to_string()
}

/// Build the form the window renders. Secrets come back masked.
pub fn form(schema: &ConfigSchema, stored: &Map<String, Value>) -> ConfigForm {
    let values = effective(schema, stored);
    let sections = schema
        .sections
        .iter()
        .map(|section| FormSection {
            key: section.key.clone(),
            title: if section.title.is_empty() {
                section.key.clone()
            } else {
                section.title.clone()
            },
            description: section.description.clone(),
            note: section.note.clone(),
            columns: section.columns.unwrap_or(1).clamp(1, 2),
            collapsed: section.collapsed,
            fields: section
                .fields
                .iter()
                .map(|field| {
                    let value = values.get(&field.key).cloned().unwrap_or(Value::Null);
                    let secret = field.kind == FieldKind::Secret;
                    FormField {
                        key: field.key.clone(),
                        kind: field.kind,
                        title: if field.title.is_empty() {
                            field.key.clone()
                        } else {
                            field.title.clone()
                        },
                        description: field.description.clone(),
                        placeholder: field.placeholder.clone(),
                        unit: field.unit.clone(),
                        has_value: secret && !value.is_null(),
                        value: if secret { Value::Null } else { value },
                        required: field.required,
                        min: field.min,
                        max: field.max,
                        step: field.step,
                        max_length: field.max_length,
                        options: field.options.clone(),
                        advanced: field.advanced,
                        reveal_when: field.reveal_when.clone(),
                        // A `secret` default would be a credential in the
                        // repository, so it never reaches the window — not even
                        // as the value a "reset to default" would install.
                        default: if secret {
                            Value::Null
                        } else {
                            field.default.clone().unwrap_or(Value::Null)
                        },
                        presentation: presentation_of(&field.presentation),
                        span: field.span.unwrap_or(1).clamp(1, 2),
                        max_items: field.max_items,
                    }
                })
                .collect(),
        })
        .collect();
    ConfigForm {
        title: schema.title.clone(),
        description: schema.description.clone(),
        sections,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(yaml: &str) -> ConfigSchema {
        serde_yaml::from_str(yaml).unwrap_or_else(|err| panic!("{err}"))
    }

    #[test]
    fn a_section_without_a_key_gets_one_from_its_title() {
        let mut schema =
            parse("sections:\n  - title: Message home\n  - title: Message home\n  - title: 消息\n");
        normalize_section_keys(&mut schema);
        assert_eq!(schema.sections[0].key, "message_home");
        assert_eq!(schema.sections[1].key, "message_home_2");
        assert_eq!(schema.sections[2].key, "section_3");
    }

    #[test]
    fn a_declared_section_key_is_kept() {
        let mut schema = parse("sections:\n  - key: Advanced\n    title: Advanced\n");
        normalize_section_keys(&mut schema);
        assert_eq!(schema.sections[0].key, "advanced");
    }

    #[test]
    fn label_and_help_read_as_title_and_description() {
        let schema = parse(
            "sections:\n  - key: main\n    fields:\n      - key: prefix\n        label: Prefix\n        help: Printed first.\n",
        );
        let field = &schema.sections[0].fields[0];
        assert_eq!(field.title, "Prefix");
        assert_eq!(field.description, "Printed first.");
    }

    #[test]
    fn a_field_without_a_key_is_still_refused() {
        // A field key is a storage name: guessing one would orphan a saved value.
        let err = serde_yaml::from_str::<ConfigSchema>(
            "sections:\n  - key: main\n    fields:\n      - type: text\n",
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("missing field `key`"), "{err}");
    }

    /// The values one round of the form would store, or the first error.
    fn saved(schema: &ConfigSchema, input: Value) -> Map<String, Value> {
        validate(schema, &Map::new(), &input).unwrap_or_else(|errors| {
            panic!(
                "{:?}",
                errors
                    .iter()
                    .map(|e| format!("{}: {}", e.key, e.message))
                    .collect::<Vec<_>>()
            )
        })
    }

    fn refused(schema: &ConfigSchema, input: Value) -> String {
        let errors = validate(schema, &Map::new(), &input).unwrap_err();
        errors.first().map(|e| e.message.clone()).unwrap_or_default()
    }

    fn one_field(field: &str) -> ConfigSchema {
        parse(&format!("sections:\n  - key: main\n    fields:\n{field}"))
    }

    #[test]
    fn a_list_and_a_multiselect_share_one_text_list() {
        let schema = one_field(
            "      - key: tags\n        type: list\n      - key: topics\n        type: multiselect\n        options:\n          - value: a\n          - value: b\n",
        );
        let values = saved(
            &schema,
            serde_json::json!({
                // Both spellings arrive: a typed line and the editor's array.
                "tags": " one, two\none ,, three ",
                "topics": ["a", " a ", "b"],
            }),
        );
        assert_eq!(
            values.get("tags"),
            Some(&serde_json::json!(["one", "two", "three"]))
        );
        assert_eq!(values.get("topics"), Some(&serde_json::json!(["a", "b"])));
    }

    #[test]
    fn a_multiselect_stays_inside_its_options() {
        let schema = one_field(
            "      - key: topics\n        type: multiselect\n        options:\n          - value: a\n",
        );
        assert!(refused(&schema, serde_json::json!({ "topics": ["b"] })).contains("not one of"));
    }

    #[test]
    fn a_capped_list_refuses_one_entry_too_many() {
        let schema = one_field("      - key: tags\n        type: list\n        max_items: 2\n");
        assert!(refused(&schema, serde_json::json!({ "tags": ["a", "b", "c"] }))
            .contains("at most 2"));
    }

    #[test]
    fn a_keyvalue_editor_keeps_names_unique() {
        let schema = one_field("      - key: headers\n        type: keyvalue\n");
        let values = saved(
            &schema,
            serde_json::json!({
                "headers": [
                    { "key": "Accept", "value": "application/json" },
                    { "key": " ", "value": "dropped" }
                ]
            }),
        );
        assert_eq!(
            values.get("headers"),
            Some(&serde_json::json!({ "Accept": "application/json" }))
        );
        let repeated = serde_json::json!({
            "headers": "Accept=one\nAccept=two\n"
        });
        assert!(refused(&schema, repeated).contains("duplicate entry: Accept"));
    }

    #[test]
    fn a_url_needs_a_scheme() {
        let schema = one_field("      - key: home\n        type: url\n");
        assert_eq!(
            saved(&schema, serde_json::json!({ "home": " https://example.com/x " })).get("home"),
            Some(&serde_json::json!("https://example.com/x"))
        );
        assert!(refused(&schema, serde_json::json!({ "home": "example.com" })).contains("http"));
    }

    #[test]
    fn a_colour_is_normalized_to_six_lower_case_digits() {
        let schema = one_field("      - key: accent\n        type: color\n");
        let coerce = |raw: &str| refused(&schema, serde_json::json!({ "accent": raw }));
        assert_eq!(
            saved(&schema, serde_json::json!({ "accent": "#1F6FEB" })).get("accent"),
            Some(&serde_json::json!("#1f6feb"))
        );
        assert_eq!(
            saved(&schema, serde_json::json!({ "accent": "abc" })).get("accent"),
            Some(&serde_json::json!("#aabbcc"))
        );
        assert!(coerce("#12345").contains("colour"));
        assert!(coerce("#zzzzzz").contains("colour"));
    }

    #[test]
    fn a_presentation_hint_is_normalized_or_dropped() {
        assert_eq!(presentation_of("Slider"), "slider");
        assert_eq!(presentation_of("  radio "), "segmented");
        assert_eq!(presentation_of("folder"), "directory");
        assert_eq!(presentation_of("sparkles"), "");
    }

    #[test]
    fn the_form_carries_defaults_and_layout_hints() {
        let schema = parse(
            "title: Echo\nsections:\n  - key: main\n    title: Main\n    note: One line.\n    columns: 9\n    collapsed: true\n    fields:\n      - key: mode\n        type: enum\n        presentation: radio\n        span: 0\n        default: text\n        options:\n          - value: text\n          - value: json\n      - key: token\n        type: secret\n        default: hunter2\n",
        );
        let form = form(&schema, &Map::new());
        let section = &form.sections[0];
        // Out-of-range layout hints are clamped, not refused.
        assert_eq!(section.columns, 2);
        assert_eq!(section.note, "One line.");
        assert!(section.collapsed);
        let mode = &section.fields[0];
        assert_eq!(mode.presentation, "segmented");
        assert_eq!(mode.span, 1);
        assert_eq!(mode.default, serde_json::json!("text"));
        // A secret's declared default is a credential in the repository: the
        // window never sees it, not even as the target of "reset to default".
        assert_eq!(section.fields[1].default, Value::Null);
    }

    #[test]
    fn a_single_column_section_stays_one_column() {
        let schema = one_field("      - key: greeting\n        type: text\n        default: hi\n");
        let form = form(&schema, &Map::new());
        assert_eq!(form.sections[0].columns, 1);
        assert_eq!(form.sections[0].fields[0].default, serde_json::json!("hi"));
    }

    #[test]
    fn the_reference_plugin_s_schema_still_loads() {
        // `echo` is the worked example the wiki points at and the one schema
        // that uses every field kind. It lives in workspace state, so this
        // covers the developer machine and skips anywhere else.
        let dir = Path::new("../.data/plugins/echo");
        if !dir.join(SCHEMA_FILE).is_file() {
            return;
        }
        let schema = load_schema(dir, SCHEMA_FILE)
            .unwrap_or_else(|err| panic!("{err}"))
            .expect("the reference plugin declares a schema");
        let form = form(&schema, &Map::new());
        let fields: Vec<&FormField> = form
            .sections
            .iter()
            .flat_map(|section| section.fields.iter())
            .collect();
        for kind in [
            FieldKind::Text,
            FieldKind::Boolean,
            FieldKind::Integer,
            FieldKind::Enum,
            FieldKind::Secret,
            FieldKind::Url,
            FieldKind::Color,
            FieldKind::List,
            FieldKind::Multiselect,
            FieldKind::KeyValue,
            FieldKind::Code,
            FieldKind::Json,
        ] {
            assert!(
                fields.iter().any(|field| field.kind == kind),
                "{kind:?} is missing from the showcase in {SCHEMA_FILE}"
            );
        }
        // Its declared defaults are the input a fresh page would save.
        let mut input = Map::new();
        for field in &fields {
            if field.kind != FieldKind::Secret {
                input.insert(field.key.clone(), field.value.clone());
            }
        }
        validate(&schema, &Map::new(), &Value::Object(input))
            .expect("the reference defaults validate");
    }
}
