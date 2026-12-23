//! Storage abstraction for backup archives.
//!
//! A backup target is a [`StorageBackend`]: the local file system
//! ([`local::LocalStorage`]) or a collection on a WebDAV server
//! ([`webdav::WebDavStorage`]). `backup` builds the archive once and hands the
//! file to a backend; the backend owns key validation, atomic delivery and
//! listing, so the backup code never learns where the bytes go.
//!
//! Keys are relative, `/`-separated paths below the backend's root
//! (`rabbit-chat-studio-20261224-101500.backup.zip`). They are validated with
//! the same rule the archive import uses (`backup::safe_join`): no `..`, no
//! absolute path, no drive prefix — so a crafted key cannot escape the root.
//!
//! The trait is used as `Box<dyn StorageBackend>`, so its methods return a
//! boxed future instead of being `async fn` (which is not object-safe) and the
//! crate needs no `async-trait` dependency.

pub mod local;
pub mod webdav;

use std::future::Future;
use std::path::{Component, Path};
use std::pin::Pin;
use std::time::SystemTime;

/// A boxed, sendable future — the return type of every [`StorageBackend`]
/// method.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Which kind of backend a request went to (also the value of
/// `BackupConfig::target`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageKind {
    Local,
    WebDav,
}

impl StorageKind {
    /// The config spelling (`BackupConfig::target`).
    pub fn as_str(self) -> &'static str {
        match self {
            StorageKind::Local => "local",
            StorageKind::WebDav => "webdav",
        }
    }
}

/// One stored file, as a listing reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageEntry {
    pub key: String,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

/// Everything that can go wrong on a storage target, classified once so the
/// UI can say what happened without parsing strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageError {
    NotFound,
    /// The server rejected the username or password (401 / 403).
    Auth,
    /// The request never reached an answer (DNS, TLS, connection reset…).
    Network(String),
    /// The server answered, but not with what the protocol promises.
    Protocol(String),
    /// A local file operation failed.
    Io(String),
}

impl StorageError {
    /// One line for the UI and the log. Never carries credentials: the URL is
    /// not in it and neither is the password.
    pub fn message(&self) -> String {
        match self {
            StorageError::NotFound => "The file was not found on the storage target".to_string(),
            StorageError::Auth => {
                "The storage target rejected the username or password".to_string()
            }
            StorageError::Network(err) => format!("Storage network error: {err}"),
            StorageError::Protocol(err) => format!("Storage protocol error: {err}"),
            StorageError::Io(err) => format!("Storage I/O error: {err}"),
        }
    }
}

impl std::fmt::Display for StorageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

/// One place a backup archive can live.
///
/// The file-to-file shape is deliberate: `chat.db` snapshots run to hundreds of
/// megabytes, so a backup is always staged on disk and streamed from there —
/// never buffered in memory.
pub trait StorageBackend: Send + Sync {
    fn kind(&self) -> StorageKind;

    /// Upload `src` under `key`. Delivery is atomic for a reader: a partial
    /// upload is never visible under the final key.
    fn put_file<'a>(
        &'a self,
        key: &'a str,
        src: &'a Path,
    ) -> BoxFuture<'a, Result<StorageEntry, StorageError>>;

    /// Download `key` to `dest`, overwriting it.
    fn get_file<'a>(
        &'a self,
        key: &'a str,
        dest: &'a Path,
    ) -> BoxFuture<'a, Result<StorageEntry, StorageError>>;

    /// Every file under `prefix` ("" = the whole root). Collections are not
    /// listed; the order is unspecified.
    fn list<'a>(&'a self, prefix: &'a str) -> BoxFuture<'a, Result<Vec<StorageEntry>, StorageError>>;

    /// Remove one file.
    fn delete<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<(), StorageError>>;

    /// Reachability + credentials check behind the settings panel's "Test
    /// connection" button. Creates the target directory when it is missing.
    fn probe<'a>(&'a self) -> BoxFuture<'a, Result<(), StorageError>>;
}

/// Validate a storage key: relative, `/`-separated, no `.`/`..`/root/drive
/// component, not empty. Returns the normalised key (`\` becomes `/`).
///
/// The rule mirrors `backup::safe_join`, which guards the same thing for
/// archive entries: a key that survives this cannot address a file outside the
/// backend's root.
pub fn validate_key(key: &str) -> Option<String> {
    let normalised = key.replace('\\', "/");
    // A leading slash is an absolute path, not a key: only trailing slashes are
    // tolerated (a directory prefix from `list`).
    if normalised.starts_with('/') {
        return None;
    }
    let trimmed = normalised.trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    // A drive-letter prefix (`C:\…`, `C:/…`) is an absolute path on Windows and
    // is rejected everywhere, not only where `Path` parses it as one.
    let first = trimmed.split('/').next().unwrap_or("");
    let first_bytes = first.as_bytes();
    if first_bytes.len() >= 2 && first_bytes[0].is_ascii_alphabetic() && first_bytes[1] == b':' {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for component in Path::new(trimmed).components() {
        match component {
            Component::Normal(part) => parts.push(part.to_str()?),
            Component::CurDir => {}
            Component::Prefix(_) | Component::RootDir | Component::ParentDir => return None,
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

/// The backend a [`crate::BackupConfig`] names.
///
/// `app_data_dir` supplies the default local root (`<app-data>/backups`) when
/// `local_dir` is blank.
pub fn storage_from_config(
    cfg: &crate::BackupConfig,
    app_data_dir: &Path,
) -> Result<Box<dyn StorageBackend>, String> {
    if cfg.is_webdav() {
        Ok(Box::new(webdav::WebDavStorage::from_target(&cfg.webdav)?))
    } else {
        Ok(Box::new(local::LocalStorage::new(cfg.local_root(app_data_dir))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_key_accepts_relative_keys_and_normalises_separators() {
        assert_eq!(validate_key("a.zip").as_deref(), Some("a.zip"));
        assert_eq!(validate_key("dir/a.zip").as_deref(), Some("dir/a.zip"));
        assert_eq!(validate_key("dir\\a.zip").as_deref(), Some("dir/a.zip"));
        assert_eq!(validate_key("./dir/./a.zip").as_deref(), Some("dir/a.zip"));
    }

    #[test]
    fn validate_key_rejects_traversal_absolute_and_empty_keys() {
        assert_eq!(validate_key(""), None);
        assert_eq!(validate_key("/"), None);
        assert_eq!(validate_key("../outside.zip"), None);
        assert_eq!(validate_key("a/../../outside.zip"), None);
        assert_eq!(validate_key("/etc/passwd"), None);
        assert_eq!(validate_key("C:\\Windows\\win.ini"), None);
    }
}
