//! At-rest protection for the model API key (`AppConfig::api_key`).
//!
//! The key is persisted as `security:<scheme>:<base64>` instead of plaintext:
//!
//! ```text
//! security:aesgcm:<base64(nonce[12] || ciphertext || tag[16])>
//! ```
//!
//! * `security:` marks the value as ciphertext. A real key never starts with
//!   it, so a `config.json` written by an older build (plaintext `sk-…`) still
//!   loads unchanged and is upgraded on the next write; `needs_upgrade` lets
//!   `setup` force that write at startup.
//! * `aesgcm` is the scheme tag: AES-256-GCM with a 32-byte master key kept in
//!   `<app-data>/secret.key` — a DPAPI blob on Windows (`CryptProtectData`,
//!   user scope), raw bytes with mode 0600 elsewhere. The tag is read back on
//!   every open, so a config written by a build with a different backend is
//!   left untouched instead of being misread.
//!
//! Everything happens at the serde boundary: `AppConfig::api_key` carries
//! `#[serde(with = "crate::secret::sealed_string")]`, so `seal` runs on every
//! serialization (config save, shadow snapshot, backup export) and `open` on
//! every deserialization. In memory the field is always the plaintext key, so
//! no request builder or UI component had to change.
//!
//! The one exception is an IPC *reply*: Tauri serializes a command's return
//! value with the same `Serialize`, so handing the UI an `AppConfig` directly
//! ships the ciphertext (`security:aesgcm:…`), which the Settings panel then
//! sends back as the bearer token and the provider rejects. Every IPC reply
//! that carries the config must go through [`ipc_value`] instead.
//!
//! Failure policy — nothing is ever destroyed. A value that cannot be opened
//! (another Windows user, a config restored on a different machine, a deleted
//! `secret.key`) stays exactly as it is: `open` fails, the ciphertext string
//! is kept in memory, and `seal` is idempotent on it, so the next save writes
//! the same bytes back. The user then re-enters the key in Settings.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;

/// Marks a stored value as ciphertext rather than a usable key.
pub const PREFIX: &str = "security:";
/// Scheme tag this build writes (see the module docs).
const SCHEME: &str = "aesgcm";
/// Bound into the GCM tag: a blob moved into another field cannot be opened.
const AAD: &[u8] = b"com.leonard.aichat.api_key.v1";
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const KEY_LEN: usize = 32;
/// Master key file, next to `config.json`.
const KEY_FILE: &str = "secret.key";
/// Fallback app-data directory when `setup` has not pinned one (tests):
/// `dirs::data_dir()/<identifier>`, the path `window::app_data_dir_before_tauri`
/// resolves and `tauri.conf.json` declares.
const IDENTIFIER: &str = "com.leonard.aichat";

/// App-data directory holding `secret.key`. `setup` pins it to Tauri's own
/// `app_data_dir()`, which is authoritative.
static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Point the module at the app-data directory the process really uses.
/// Idempotent: the first caller wins, and `setup` is the only one.
pub fn set_data_dir(dir: &Path) {
    let _ = DATA_DIR.set(dir.to_path_buf());
}

fn key_path() -> PathBuf {
    DATA_DIR
        .get()
        .cloned()
        .or_else(|| dirs::data_dir().map(|dir| dir.join(IDENTIFIER)))
        .unwrap_or_else(|| PathBuf::from(IDENTIFIER))
        .join(KEY_FILE)
}

/// True when `value` is a stored ciphertext rather than a plaintext key.
pub fn is_sealed(value: &str) -> bool {
    value.starts_with(PREFIX)
}

/// Seal `plain` into the stored form, or `None` when that is not possible
/// (no usable master key). Callers that must not lose the key use
/// [`seal_or_keep`].
pub fn seal(plain: &str) -> Option<String> {
    let key = master_key()?;
    seal_with(&key, plain)
}

/// Open a stored value written by [`seal`], or `None` when it is not ours,
/// uses an unknown scheme, or the master key cannot decrypt it.
pub fn open(stored: &str) -> Option<String> {
    let rest = stored.strip_prefix(PREFIX)?;
    let (scheme, payload) = rest.split_once(':')?;
    if scheme != SCHEME {
        warn_once(&UNKNOWN_SCHEME_WARNED, "api_key", &format!("unknown scheme '{scheme}', value left as-is"));
        return None;
    }
    let key = master_key()?;
    open_with(&key, payload)
}

/// The form the serde boundary writes: an empty key, an already-sealed value
/// and a value that cannot be sealed are all written back unchanged.
pub fn seal_or_keep(value: &str) -> String {
    if value.is_empty() || is_sealed(value) {
        return value.to_string();
    }
    match seal(value) {
        Some(sealed) => sealed,
        None => {
            warn_once(&SEAL_FAILED_WARNED, "api_key", "no usable master key, value written as plaintext");
            value.to_string()
        }
    }
}

/// The form the serde boundary reads: anything that is not a ciphertext is
/// returned as-is (an old plaintext key keeps working), and a ciphertext that
/// cannot be opened is kept verbatim so the next write cannot destroy it.
pub fn open_or_keep(stored: &str) -> String {
    if !is_sealed(stored) {
        return stored.to_string();
    }
    match open(stored) {
        Some(plain) => plain,
        None => {
            warn_once(&OPEN_FAILED_WARNED, "api_key", "stored ciphertext cannot be opened on this machine; enter the key again in Settings");
            stored.to_string()
        }
    }
}

/// True when a persisted config still carries a plaintext key, i.e. the next
/// write upgrades it. `setup` uses this to force that write at startup.
pub fn needs_upgrade(raw_config: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(raw_config)
        .ok()
        .and_then(|value| {
            value
                .get("api_key")
                .and_then(|key| key.as_str())
                .map(|key| !key.is_empty() && !is_sealed(key))
        })
        .unwrap_or(false)
}

// ─── serde boundary ──────────────────────────────────────────────────────────

/// `#[serde(with = "crate::secret::sealed_string")]` on `AppConfig::api_key`.
pub mod sealed_string {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(value: &String, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&super::seal_or_keep(value))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Ok(super::open_or_keep(&raw))
    }
}

/// The JSON an IPC reply sends to the UI: the same object `serde_json` would
/// build from `AppConfig`, except every sealed field (`api_key`, the WebDAV
/// password at `backup.webdav.password`, and each `providers[].api_key`) is
/// the in-memory **plaintext** value rather than a fresh ciphertext.
///
/// The key is taken out before serializing, so this never seals anything and
/// never needs the master key. Disk writes keep serializing `AppConfig`
/// directly, so `config.json`, shadow snapshots and backup exports stay
/// sealed.
pub fn ipc_value(config: &crate::AppConfig) -> serde_json::Value {
    let mut plain = config.clone();
    let key = std::mem::take(&mut plain.api_key);
    // Every sealed field has to be taken out before serializing, or the reply
    // ships the ciphertext to the UI (see the module docs).
    let webdav_password = std::mem::take(&mut plain.backup.webdav.password);
    let provider_keys: Vec<String> = plain
        .providers
        .iter_mut()
        .map(|profile| std::mem::take(&mut profile.api_key))
        .collect();
    let mut value = serde_json::to_value(&plain).unwrap_or(serde_json::Value::Null);
    if let Some(object) = value.as_object_mut() {
        object.insert("api_key".to_string(), serde_json::Value::String(key));
    }
    if let Some(password) = value.pointer_mut("/backup/webdav/password") {
        *password = serde_json::Value::String(webdav_password);
    }
    if let Some(providers) = value.get_mut("providers").and_then(|v| v.as_array_mut()) {
        for (profile, key) in providers.iter_mut().zip(provider_keys) {
            if let Some(object) = profile.as_object_mut() {
                object.insert("api_key".to_string(), serde_json::Value::String(key));
            }
        }
    }
    value
}

// ─── crypto ──────────────────────────────────────────────────────────────────

fn seal_with(key: &[u8; KEY_LEN], plain: &str) -> Option<String> {
    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::getrandom(&mut nonce).ok()?;
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: plain.as_bytes(),
                aad: AAD,
            },
        )
        .ok()?;
    let mut blob = Vec::with_capacity(NONCE_LEN + ciphertext.len());
    blob.extend_from_slice(&nonce);
    blob.extend_from_slice(&ciphertext);
    Some(format!("{PREFIX}{SCHEME}:{}", BASE64.encode(blob)))
}

fn open_with(key: &[u8; KEY_LEN], payload: &str) -> Option<String> {
    let blob = BASE64.decode(payload).ok()?;
    if blob.len() < NONCE_LEN + TAG_LEN {
        return None;
    }
    let (nonce, ciphertext) = blob.split_at(NONCE_LEN);
    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    let plain = cipher
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: ciphertext,
                aad: AAD,
            },
        )
        .ok()?;
    String::from_utf8(plain).ok()
}

// ─── master key ──────────────────────────────────────────────────────────────

fn master_key() -> Option<[u8; KEY_LEN]> {
    static KEY: OnceLock<Option<[u8; KEY_LEN]>> = OnceLock::new();
    *KEY.get_or_init(|| load_or_create_key(&key_path()))
}

/// Read the master key, creating the file on first use. Two processes racing
/// on the first launch are safe: `write_key` creates with `create_new`, so
/// exactly one wins and the loser reads the winner's key.
fn load_or_create_key(path: &Path) -> Option<[u8; KEY_LEN]> {
    if let Some(key) = read_key(path) {
        return Some(key);
    }
    let mut key = [0u8; KEY_LEN];
    getrandom::getrandom(&mut key).ok()?;
    match write_key(path, &key) {
        Ok(true) => Some(key),
        Ok(false) => read_key(path),
        Err(err) => {
            eprintln!("[secret] cannot create '{}': {err}", path.display());
            None
        }
    }
}

fn read_key(path: &Path) -> Option<[u8; KEY_LEN]> {
    let raw = fs::read(path).ok()?;
    let plain = unprotect_key(&raw)?;
    plain.try_into().ok()
}

/// `Ok(true)` when this call created the file, `Ok(false)` when it already
/// existed (another process won the race).
fn write_key(path: &Path, key: &[u8; KEY_LEN]) -> std::io::Result<bool> {
    let blob = protect_key(key)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::Other, "protecting the master key failed"))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(mut file) => {
            file.write_all(&blob)?;
            file.sync_all().ok();
            Ok(true)
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(err) => Err(err),
    }
}

/// What lands in `secret.key`: a DPAPI blob on Windows, the raw key elsewhere.
#[cfg(windows)]
fn protect_key(key: &[u8; KEY_LEN]) -> Option<Vec<u8>> {
    dpapi(true, key)
}

#[cfg(windows)]
fn unprotect_key(blob: &[u8]) -> Option<Vec<u8>> {
    dpapi(false, blob)
}

#[cfg(not(windows))]
fn protect_key(key: &[u8; KEY_LEN]) -> Option<Vec<u8>> {
    Some(key.to_vec())
}

#[cfg(not(windows))]
fn unprotect_key(blob: &[u8]) -> Option<Vec<u8>> {
    Some(blob.to_vec())
}

/// `CryptProtectData` / `CryptUnprotectData`, user scope, no prompt. Ties the
/// master key to this Windows account: another user on the same machine, or
/// the same config on another machine, cannot open it.
#[cfg(windows)]
fn dpapi(protect: bool, input: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN,
    };

    let mut input = input.to_vec();
    let data_in = CRYPT_INTEGER_BLOB {
        cbData: input.len() as u32,
        pbData: input.as_mut_ptr(),
    };
    let mut data_out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &data_in,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut data_out,
            )
        } else {
            CryptUnprotectData(
                &data_in,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut data_out,
            )
        }
    };
    if ok == 0 {
        return None;
    }
    let out =
        unsafe { std::slice::from_raw_parts(data_out.pbData, data_out.cbData as usize) }.to_vec();
    unsafe { LocalFree(data_out.pbData as _) };
    Some(out)
}

// ─── warnings (once per process, never the value itself) ─────────────────────

static SEAL_FAILED_WARNED: AtomicBool = AtomicBool::new(false);
static OPEN_FAILED_WARNED: AtomicBool = AtomicBool::new(false);
static UNKNOWN_SCHEME_WARNED: AtomicBool = AtomicBool::new(false);

fn warn_once(flag: &AtomicBool, field: &str, message: &str) {
    if !flag.swap(true, Ordering::Relaxed) {
        eprintln!("[secret] {field}: {message}");
    }
}

// ─── tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; KEY_LEN] = [7u8; KEY_LEN];
    const OTHER_KEY: [u8; KEY_LEN] = [9u8; KEY_LEN];

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rabbit-secret-{tag}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn seals_and_opens_a_key() {
        let sealed = seal_with(&KEY, "sk-live-1234567890").unwrap();
        assert!(sealed.starts_with("security:aesgcm:"), "{sealed}");
        assert!(!sealed.contains("sk-live"), "the plaintext key leaked into {sealed}");
        assert_eq!(open_with(&KEY, sealed.splitn(3, ':').nth(2).unwrap()).unwrap(), "sk-live-1234567890");
    }

    #[test]
    fn every_seal_uses_a_fresh_nonce() {
        let first = seal_with(&KEY, "sk-same").unwrap();
        let second = seal_with(&KEY, "sk-same").unwrap();
        assert_ne!(first, second, "a repeated nonce would break GCM");
        assert_eq!(open_with(&KEY, first.splitn(3, ':').nth(2).unwrap()).unwrap(), "sk-same");
        assert_eq!(open_with(&KEY, second.splitn(3, ':').nth(2).unwrap()).unwrap(), "sk-same");
    }

    #[test]
    fn opening_needs_the_same_key_and_an_untouched_payload() {
        let sealed = seal_with(&KEY, "sk-live").unwrap();
        let payload = sealed.splitn(3, ':').nth(2).unwrap();
        assert!(open_with(&OTHER_KEY, payload).is_none());

        let mut tampered = payload.to_string();
        tampered.push('A');
        assert!(open_with(&KEY, &tampered).is_none());

        assert!(open_with(&KEY, "not base64 at all!").is_none());
        assert!(open_with(&KEY, "AAAA").is_none(), "shorter than nonce + tag");
    }

    #[test]
    fn sealing_is_idempotent_and_leaves_empty_values_alone() {
        assert_eq!(seal_or_keep(""), "");
        let sealed = seal_with(&KEY, "sk-live").unwrap();
        assert_eq!(seal_or_keep(&sealed), sealed, "a ciphertext must never be sealed twice");
    }

    #[test]
    fn plaintext_values_pass_through_the_reader() {
        assert_eq!(open_or_keep("sk-legacy"), "sk-legacy");
        assert!(!is_sealed("sk-legacy"));
        assert!(is_sealed("security:aesgcm:AAAA"));
    }

    #[test]
    fn a_ciphertext_that_cannot_be_opened_is_kept_verbatim() {
        // Encrypted under a key this process does not have — the shape of a
        // config restored on another machine. The reader keeps it, and the
        // writer writes that same string back instead of destroying it.
        let foreign = seal_with(&OTHER_KEY, "sk-live").unwrap();
        let kept = open_or_keep(&foreign);
        assert_eq!(kept, foreign);
        assert_eq!(seal_or_keep(&kept), foreign);
    }

    #[test]
    fn an_unknown_scheme_is_left_untouched() {
        let future = "security:future:AAAA";
        assert!(open(future).is_none());
        assert_eq!(open_or_keep(future), future);
        assert_eq!(seal_or_keep(future), future);
    }

    #[test]
    fn the_master_key_file_round_trips() {
        let dir = temp_dir("key");
        let path = dir.join(KEY_FILE);
        assert!(read_key(&path).is_none(), "a missing file has no key");
        assert!(write_key(&path, &KEY).unwrap(), "first write creates the file");
        assert!(!write_key(&path, &OTHER_KEY).unwrap(), "second write must not overwrite");
        assert_eq!(read_key(&path).unwrap(), KEY);
        #[cfg(windows)]
        assert_ne!(fs::read(&path).unwrap(), KEY.to_vec(), "DPAPI must wrap the raw key");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn needs_upgrade_spots_a_plaintext_key_only() {
        assert!(needs_upgrade(r#"{"api_key":"sk-legacy","model":"m"}"#));
        assert!(!needs_upgrade(r#"{"api_key":"security:aesgcm:AAAA","model":"m"}"#));
        assert!(!needs_upgrade(r#"{"api_key":"","model":"m"}"#));
        assert!(!needs_upgrade(r#"{"model":"m"}"#));
        assert!(!needs_upgrade("not json"));
    }

    #[test]
    fn the_serde_boundary_seals_and_opens_the_field() {
        #[derive(serde::Serialize, serde::Deserialize)]
        struct Holder {
            #[serde(with = "crate::secret::sealed_string")]
            api_key: String,
        }

        let json = serde_json::to_string(&Holder {
            api_key: "sk-boundary".to_string(),
        })
        .unwrap();
        assert!(json.contains(r#""api_key":"security:aesgcm:"#), "{json}");
        assert!(!json.contains("sk-boundary"), "{json}");

        let back: Holder = serde_json::from_str(&json).unwrap();
        assert_eq!(back.api_key, "sk-boundary");

        let legacy: Holder = serde_json::from_str(r#"{"api_key":"sk-legacy"}"#).unwrap();
        assert_eq!(legacy.api_key, "sk-legacy");
    }

    #[test]
    fn the_ipc_value_carries_the_plaintext_key() {
        // The shape of `get_config`: the UI must receive the key it shows in
        // Settings and sends to `fetch_models`, never the sealed form.
        let mut config = crate::AppConfig::default();
        config.api_key = "sk-ipc-plain".to_string();

        let value = ipc_value(&config);
        assert_eq!(value["api_key"], "sk-ipc-plain");
        let text = value.to_string();
        assert!(!text.contains(PREFIX), "the ciphertext must not reach the UI: {text}");
        assert_eq!(value["api_base_url"], config.api_base_url.as_str(), "other fields survive");

        // And the frontend sending that value back lands on the same key.
        let back: crate::AppConfig = serde_json::from_value(value).unwrap();
        assert_eq!(back.api_key, "sk-ipc-plain");
    }

    /// The WebDAV password is sealed on disk like the API key, so the IPC reply
    /// has to open it too — a nested sealed field would otherwise reach the
    /// settings panel as `security:aesgcm:…` and be sent back as the password.
    #[test]
    fn the_ipc_value_carries_the_plaintext_webdav_password() {
        let mut config = crate::AppConfig::default();
        config.backup.webdav.password = "dav-secret".to_string();

        let value = ipc_value(&config);
        assert_eq!(value["backup"]["webdav"]["password"], "dav-secret");
        let text = value.to_string();
        assert!(!text.contains(PREFIX), "the ciphertext must not reach the UI: {text}");

        let back: crate::AppConfig = serde_json::from_value(value).unwrap();
        assert_eq!(back.backup.webdav.password, "dav-secret");
    }

    /// The same rule covers every provider profile key: each is sealed on disk
    /// and has to reach the settings list in plaintext.
    #[test]
    fn the_ipc_value_carries_each_provider_profiles_plaintext_key() {
        let mut config = crate::AppConfig::default();
        config.providers = vec![
            crate::ProviderProfile {
                id: "p1".to_string(),
                name: "Kimi".to_string(),
                base_url: "https://api.moonshot.cn/v1".to_string(),
                api_key: "sk-kimi".to_string(),
                models: vec!["kimi-*".to_string()],
            },
            crate::ProviderProfile {
                id: "p2".to_string(),
                name: "DeepSeek".to_string(),
                base_url: "https://api.deepseek.com/v1".to_string(),
                api_key: "sk-deepseek".to_string(),
                models: vec!["deepseek-chat".to_string()],
            },
        ];

        let value = ipc_value(&config);
        assert_eq!(value["providers"][0]["api_key"], "sk-kimi");
        assert_eq!(value["providers"][1]["api_key"], "sk-deepseek");
        let text = value.to_string();
        assert!(!text.contains(PREFIX), "the ciphertext must not reach the UI: {text}");

        let back: crate::AppConfig = serde_json::from_value(value).unwrap();
        assert_eq!(back.providers[0].api_key, "sk-kimi");
        assert_eq!(back.providers[1].api_key, "sk-deepseek");
    }
}
