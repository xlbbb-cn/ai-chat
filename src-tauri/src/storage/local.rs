//! Local file-system backend: a directory on this machine.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::{validate_key, BoxFuture, StorageBackend, StorageEntry, StorageError, StorageKind};

/// A directory on this machine.
///
/// Every key is resolved below `root` after [`validate_key`], and a write lands
/// through a `.part` file + rename, so a failed copy never leaves a
/// half-written backup under the final name.
pub struct LocalStorage {
    root: PathBuf,
}

impl LocalStorage {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Normalised key and the file it names below the root.
    fn resolve(&self, key: &str) -> Result<(String, PathBuf), StorageError> {
        let key = validate_key(key)
            .ok_or_else(|| StorageError::Protocol(format!("invalid storage key: {key}")))?;
        let path = self
            .root
            .join(key.replace('/', std::path::MAIN_SEPARATOR_STR));
        Ok((key, path))
    }
}

fn io_error(err: std::io::Error) -> StorageError {
    if err.kind() == std::io::ErrorKind::NotFound {
        StorageError::NotFound
    } else {
        StorageError::Io(err.to_string())
    }
}

fn part_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".part");
    PathBuf::from(name)
}

fn modified_time(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok().and_then(|meta| meta.modified().ok())
}

impl StorageBackend for LocalStorage {
    fn kind(&self) -> StorageKind {
        StorageKind::Local
    }

    fn put_file<'a>(
        &'a self,
        key: &'a str,
        src: &'a Path,
    ) -> BoxFuture<'a, Result<StorageEntry, StorageError>> {
        Box::pin(async move {
            let (key, dest) = self.resolve(key)?;
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| StorageError::Io(e.to_string()))?;
            }
            let part = part_path(&dest);
            let size = match fs::copy(src, &part) {
                Ok(size) => size,
                Err(err) => {
                    let _ = fs::remove_file(&part);
                    return Err(io_error(err));
                }
            };
            fs::rename(&part, &dest).map_err(|err| {
                let _ = fs::remove_file(&part);
                StorageError::Io(err.to_string())
            })?;
            Ok(StorageEntry {
                key,
                size,
                modified: modified_time(&dest),
            })
        })
    }

    fn get_file<'a>(
        &'a self,
        key: &'a str,
        dest: &'a Path,
    ) -> BoxFuture<'a, Result<StorageEntry, StorageError>> {
        Box::pin(async move {
            let (key, src) = self.resolve(key)?;
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| StorageError::Io(e.to_string()))?;
            }
            let size = fs::copy(&src, dest).map_err(io_error)?;
            Ok(StorageEntry {
                key,
                size,
                modified: modified_time(&src),
            })
        })
    }

    fn list<'a>(&'a self, prefix: &'a str) -> BoxFuture<'a, Result<Vec<StorageEntry>, StorageError>> {
        Box::pin(async move {
            let prefix = prefix.trim_matches('/');
            if !self.root.is_dir() {
                return Ok(Vec::new());
            }
            let mut out = Vec::new();
            let mut stack = vec![self.root.clone()];
            while let Some(dir) = stack.pop() {
                let entries = fs::read_dir(&dir).map_err(|e| StorageError::Io(e.to_string()))?;
                for entry in entries {
                    let entry = entry.map_err(|e| StorageError::Io(e.to_string()))?;
                    let name = entry.file_name().to_string_lossy().to_string();
                    // Hidden entries (`.probe-…`) and in-flight `.part` files
                    // are never backups.
                    if name.starts_with('.') || name.ends_with(".part") {
                        continue;
                    }
                    let file_type = entry
                        .file_type()
                        .map_err(|e| StorageError::Io(e.to_string()))?;
                    let path = entry.path();
                    if file_type.is_dir() {
                        stack.push(path);
                        continue;
                    }
                    if !file_type.is_file() {
                        continue;
                    }
                    let Ok(relative) = path.strip_prefix(&self.root) else {
                        continue;
                    };
                    let Some(key) = validate_key(&relative.to_string_lossy()) else {
                        continue;
                    };
                    if !prefix.is_empty() && !key.starts_with(prefix) {
                        continue;
                    }
                    let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    out.push(StorageEntry {
                        key,
                        size,
                        modified: modified_time(&path),
                    });
                }
            }
            Ok(out)
        })
    }

    fn delete<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<(), StorageError>> {
        Box::pin(async move {
            let (_, path) = self.resolve(key)?;
            fs::remove_file(&path).map_err(io_error)
        })
    }

    fn probe<'a>(&'a self) -> BoxFuture<'a, Result<(), StorageError>> {
        Box::pin(async move {
            fs::create_dir_all(&self.root).map_err(|e| StorageError::Io(e.to_string()))?;
            let probe = self.root.join(format!(".probe-{}", uuid::Uuid::new_v4()));
            fs::write(&probe, b"ok").map_err(|e| StorageError::Io(e.to_string()))?;
            let _ = fs::remove_file(&probe);
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rabbit-storage-{name}-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }

    #[tokio::test]
    async fn put_get_list_delete_round_trip() {
        let root = scratch("roundtrip");
        let src = root.join("source.zip");
        fs::write(&src, b"hello backup").expect("write source");
        let storage = LocalStorage::new(root.join("store"));

        let entry = storage.put_file("a/one.zip", &src).await.expect("put");
        assert_eq!(entry.key, "a/one.zip");
        assert_eq!(entry.size, 12);
        assert!(root.join("store").join("a").join("one.zip").is_file());
        // No in-flight file survives a successful write.
        assert!(!root.join("store").join("a").join("one.zip.part").exists());

        let listed = storage.list("").await.expect("list");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].key, "a/one.zip");
        assert_eq!(listed[0].size, 12);
        assert!(storage.list("other/").await.expect("list prefix").is_empty());

        let dest = root.join("restored.zip");
        storage.get_file("a/one.zip", &dest).await.expect("get");
        assert_eq!(fs::read(&dest).expect("read restored"), b"hello backup");

        storage.delete("a/one.zip").await.expect("delete");
        assert_eq!(
            storage.delete("a/one.zip").await,
            Err(StorageError::NotFound)
        );
        assert_eq!(
            storage.get_file("a/one.zip", &dest).await,
            Err(StorageError::NotFound)
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn put_overwrites_an_existing_key() {
        let root = scratch("overwrite");
        let first = root.join("first.zip");
        let second = root.join("second.zip");
        fs::write(&first, b"one").expect("write");
        fs::write(&second, b"two-two").expect("write");
        let storage = LocalStorage::new(root.join("store"));

        storage.put_file("same.zip", &first).await.expect("first put");
        let entry = storage.put_file("same.zip", &second).await.expect("second put");
        assert_eq!(entry.size, 7);
        let dest = root.join("out.zip");
        storage.get_file("same.zip", &dest).await.expect("get");
        assert_eq!(fs::read(&dest).expect("read"), b"two-two");
        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn keys_cannot_escape_the_root() {
        let root = scratch("escape");
        let src = root.join("s.zip");
        fs::write(&src, b"x").expect("write");
        let storage = LocalStorage::new(root.join("store"));

        assert!(matches!(
            storage.put_file("../escape.zip", &src).await,
            Err(StorageError::Protocol(_))
        ));
        assert!(!root.join("escape.zip").exists());
        assert!(matches!(
            storage.delete("a/../../escape.zip").await,
            Err(StorageError::Protocol(_))
        ));
        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn probe_creates_the_root() {
        let root = scratch("probe");
        let storage = LocalStorage::new(root.join("fresh").join("store"));
        storage.probe().await.expect("probe");
        assert!(root.join("fresh").join("store").is_dir());
        let _ = fs::remove_dir_all(&root);
    }
}
