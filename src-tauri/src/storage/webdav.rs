//! WebDAV backend: a collection on a WebDAV server (Nextcloud, 坚果云, Alist …).
//!
//! Every request is plain HTTP with Basic auth — the `Authorization` header,
//! never credentials in the URL: `PROPFIND` to list and to probe, `MKCOL` to
//! create the remote directory, `PUT` to upload, `MOVE` to publish an upload
//! under its final name, `GET` to download and `DELETE` to prune.
//!
//! An upload never lands under the final key in pieces: it is `PUT` under
//! `<key>.part` and then `MOVE`d onto `<key>`, so a listing (and a restore) can
//! never see a half-written archive. A server that does not implement `MOVE`
//! (405/501) gets a direct `PUT` as the fallback.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

use futures_util::StreamExt;
use regex::Regex;
use reqwest::header::{CONTENT_LENGTH, CONTENT_TYPE};
use reqwest::{Method, StatusCode};
use tokio::io::AsyncWriteExt;

use super::{validate_key, BoxFuture, StorageBackend, StorageEntry, StorageError, StorageKind};

/// `PROPFIND` body asking for the properties a listing needs.
const PROPFIND_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:"><d:prop><d:getcontentlength/><d:getlastmodified/><d:resourcetype/></d:prop></d:propfind>"#;

pub struct WebDavStorage {
    /// Base URL without a trailing slash, e.g.
    /// `https://dav.example.com/remote.php/dav/files/me`.
    base: String,
    username: String,
    password: String,
    /// Collection below `base` that holds the backups; empty = `base` itself.
    remote_dir: String,
    client: reqwest::Client,
}

impl WebDavStorage {
    /// Build a backend from the saved settings. Rejects a plain-`http://` URL
    /// unless the user explicitly allowed it: Basic auth over http hands the
    /// password to anyone on the path.
    pub fn from_target(target: &crate::WebDavTarget) -> Result<Self, String> {
        let base = target.url.trim().trim_end_matches('/').to_string();
        if base.is_empty() {
            return Err("Enter the WebDAV URL first.".to_string());
        }
        let lower = base.to_ascii_lowercase();
        if lower.starts_with("http://") && !target.allow_insecure_http {
            return Err(
                "The WebDAV URL must use https:// (enable \"Allow plain HTTP\" to send the \
                 password over an unencrypted connection)."
                    .to_string(),
            );
        }
        if !lower.starts_with("https://") && !lower.starts_with("http://") {
            return Err("The WebDAV URL must start with https://".to_string());
        }
        let remote_dir = target.remote_dir.trim().trim_matches('/').to_string();
        if !remote_dir.is_empty() && validate_key(&remote_dir).is_none() {
            return Err(format!(
                "Invalid WebDAV remote directory: {}",
                target.remote_dir
            ));
        }
        let client = crate::http::build_transfer_client()?;
        Ok(Self {
            base,
            username: target.username.trim().to_string(),
            password: target.password.clone(),
            remote_dir,
            client,
        })
    }

    /// `{base}/{remote_dir}/{segments…}` — every segment percent-encoded by the
    /// `url` crate, so a file name with a space or a `#` is addressed correctly.
    fn url_with_segments(&self, segments: &[&str], trailing_slash: bool) -> Result<String, StorageError> {
        let mut url = url::Url::parse(&self.base)
            .map_err(|e| StorageError::Protocol(format!("invalid WebDAV URL: {e}")))?;
        {
            let mut path = url
                .path_segments_mut()
                .map_err(|_| StorageError::Protocol("the WebDAV URL cannot be used as a base".to_string()))?;
            for part in self.remote_dir.split('/').filter(|s| !s.is_empty()) {
                path.push(part);
            }
            for part in segments.iter().filter(|s| !s.is_empty()) {
                path.push(part);
            }
            if trailing_slash {
                path.push("");
            }
        }
        Ok(url.to_string())
    }

    fn url_for(&self, key: &str) -> Result<(String, String), StorageError> {
        let key = validate_key(key)
            .ok_or_else(|| StorageError::Protocol(format!("invalid storage key: {key}")))?;
        let url = {
            let segments: Vec<&str> = key.split('/').collect();
            self.url_with_segments(&segments, false)?
        };
        Ok((key, url))
    }

    /// The collection a directory key names ("" = the remote root).
    fn collection_url(&self, dir: &str) -> Result<String, StorageError> {
        let segments: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
        self.url_with_segments(&segments, true)
    }

    fn request(&self, method: Method, url: &str) -> reqwest::RequestBuilder {
        let mut builder = self.client.request(method, url);
        if !self.username.is_empty() || !self.password.is_empty() {
            builder = builder.basic_auth(&self.username, Some(&self.password));
        }
        builder
    }

    /// `MKCOL` every level of `dir` below the remote root. 405 = already there.
    async fn ensure_collection(&self, dir: &str) -> Result<(), StorageError> {
        let mut cumulative = String::new();
        let mut levels: Vec<String> = Vec::new();
        if !self.remote_dir.is_empty() {
            levels.push(String::new());
        }
        for part in dir.split('/').filter(|s| !s.is_empty()) {
            if !cumulative.is_empty() {
                cumulative.push('/');
            }
            cumulative.push_str(part);
            levels.push(cumulative.clone());
        }
        for level in levels {
            let url = self.collection_url(&level)?;
            let res = self
                .request(method("MKCOL"), &url)
                .send()
                .await
                .map_err(network)?;
            let status = res.status();
            if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
                return Err(StorageError::Auth);
            }
            if !status.is_success() && status != StatusCode::METHOD_NOT_ALLOWED {
                let body = res.text().await.unwrap_or_default();
                return Err(map_status(status, &body));
            }
        }
        Ok(())
    }

    /// One `PUT` of `src` to `url`, streamed from the file.
    async fn put_once(&self, url: &str, src: &Path, size: u64) -> Result<StatusCode, StorageError> {
        let file = tokio::fs::File::open(src)
            .await
            .map_err(|e| StorageError::Io(e.to_string()))?;
        let res = self
            .request(Method::PUT, url)
            .header(CONTENT_LENGTH, size)
            .header(CONTENT_TYPE, "application/zip")
            .body(reqwest::Body::from(file))
            .send()
            .await
            .map_err(network)?;
        let status = res.status();
        if status.is_success() {
            return Ok(status);
        }
        let body = res.text().await.unwrap_or_default();
        Err(map_status(status, &body))
    }

    /// Turn a `PROPFIND` `href` back into a key below the remote root.
    fn key_from_href(&self, href: &str) -> Option<String> {
        let base = url::Url::parse(&self.base).ok()?;
        let target = base.join(href.trim()).ok()?;
        if target.host_str() != base.host_str() {
            return None;
        }
        let base_segments: Vec<&str> = base.path_segments()?.filter(|s| !s.is_empty()).collect();
        let target_segments: Vec<&str> = target.path_segments()?.filter(|s| !s.is_empty()).collect();
        if target_segments.len() < base_segments.len()
            || target_segments[..base_segments.len()] != base_segments[..]
        {
            return None;
        }
        let mut rest: Vec<&str> = target_segments[base_segments.len()..].to_vec();
        for dir in self.remote_dir.split('/').filter(|s| !s.is_empty()) {
            if rest.first() == Some(&dir) {
                rest.remove(0);
            } else {
                return None;
            }
        }
        if rest.is_empty() {
            None
        } else {
            Some(rest.join("/"))
        }
    }
}

impl StorageBackend for WebDavStorage {
    fn kind(&self) -> StorageKind {
        StorageKind::WebDav
    }

    fn put_file<'a>(
        &'a self,
        key: &'a str,
        src: &'a Path,
    ) -> BoxFuture<'a, Result<StorageEntry, StorageError>> {
        Box::pin(async move {
            let (key, final_url) = self.url_for(key)?;
            let size = std::fs::metadata(src)
                .map_err(|e| StorageError::Io(e.to_string()))?
                .len();
            let dir = match key.rsplit_once('/') {
                Some((dir, _)) => dir,
                None => "",
            };
            self.ensure_collection(dir).await?;

            let part_key = format!("{key}.part");
            let (_, part_url) = self.url_for(&part_key)?;
            if let Err(err) = self.put_once(&part_url, src, size).await {
                let _ = self.delete(&part_key).await;
                return Err(err);
            }

            let res = self
                .request(method("MOVE"), &part_url)
                .header("Destination", final_url.as_str())
                .header("Overwrite", "T")
                .send()
                .await
                .map_err(network)?;
            let status = res.status();
            if status.is_success() {
                return Ok(StorageEntry {
                    key,
                    size,
                    modified: Some(SystemTime::now()),
                });
            }
            let body = res.text().await.unwrap_or_default();
            if status == StatusCode::METHOD_NOT_ALLOWED || status == StatusCode::NOT_IMPLEMENTED {
                // No MOVE on this server: publish by uploading to the final
                // name directly and drop the `.part` copy.
                let _ = self.delete(&part_key).await;
                self.put_once(&final_url, src, size).await?;
                return Ok(StorageEntry {
                    key,
                    size,
                    modified: Some(SystemTime::now()),
                });
            }
            let _ = self.delete(&part_key).await;
            Err(map_status(status, &body))
        })
    }

    fn get_file<'a>(
        &'a self,
        key: &'a str,
        dest: &'a Path,
    ) -> BoxFuture<'a, Result<StorageEntry, StorageError>> {
        Box::pin(async move {
            let (key, url) = self.url_for(key)?;
            let res = self
                .request(Method::GET, &url)
                .send()
                .await
                .map_err(network)?;
            let status = res.status();
            if !status.is_success() {
                let body = res.text().await.unwrap_or_default();
                return Err(map_status(status, &body));
            }
            if let Some(parent) = dest.parent() {
                tokio::fs::create_dir_all(parent)
                    .await
                    .map_err(|e| StorageError::Io(e.to_string()))?;
            }
            let mut part_name = dest.as_os_str().to_os_string();
            part_name.push(".part");
            let part = PathBuf::from(part_name);
            let mut file = tokio::fs::File::create(&part)
                .await
                .map_err(|e| StorageError::Io(e.to_string()))?;
            let mut stream = res.bytes_stream();
            let mut size: u64 = 0;
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(|e| StorageError::Network(e.to_string()))?;
                file.write_all(&chunk)
                    .await
                    .map_err(|e| StorageError::Io(e.to_string()))?;
                size += chunk.len() as u64;
            }
            file.flush()
                .await
                .map_err(|e| StorageError::Io(e.to_string()))?;
            drop(file);
            tokio::fs::rename(&part, dest)
                .await
                .map_err(|e| StorageError::Io(e.to_string()))?;
            Ok(StorageEntry {
                key,
                size,
                modified: None,
            })
        })
    }

    fn list<'a>(&'a self, prefix: &'a str) -> BoxFuture<'a, Result<Vec<StorageEntry>, StorageError>> {
        Box::pin(async move {
            let prefix = prefix.trim_matches('/');
            let dir = match prefix.rsplit_once('/') {
                Some((dir, _)) => dir,
                None => "",
            };
            let url = self.collection_url(dir)?;
            let res = self
                .request(method("PROPFIND"), &url)
                .header("Depth", "1")
                .header(CONTENT_TYPE, "application/xml; charset=utf-8")
                .body(PROPFIND_BODY)
                .send()
                .await
                .map_err(network)?;
            let status = res.status();
            if status == StatusCode::NOT_FOUND {
                return Ok(Vec::new());
            }
            if !status.is_success() {
                let body = res.text().await.unwrap_or_default();
                return Err(map_status(status, &body));
            }
            let xml = res.text().await.map_err(network)?;
            let mut out = Vec::new();
            for entry in parse_multistatus(&xml) {
                if entry.is_collection {
                    continue;
                }
                let Some(key) = self.key_from_href(&entry.href) else {
                    continue;
                };
                if !prefix.is_empty() && !key.starts_with(prefix) {
                    continue;
                }
                out.push(StorageEntry {
                    key,
                    size: entry.size,
                    modified: entry.modified,
                });
            }
            Ok(out)
        })
    }

    fn delete<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<(), StorageError>> {
        Box::pin(async move {
            let (_, url) = self.url_for(key)?;
            let res = self
                .request(Method::DELETE, &url)
                .send()
                .await
                .map_err(network)?;
            let status = res.status();
            if status.is_success() {
                return Ok(());
            }
            let body = res.text().await.unwrap_or_default();
            Err(map_status(status, &body))
        })
    }

    fn probe<'a>(&'a self) -> BoxFuture<'a, Result<(), StorageError>> {
        Box::pin(async move {
            let res = self
                .request(method("PROPFIND"), &self.base)
                .header("Depth", "0")
                .send()
                .await
                .map_err(network)?;
            let status = res.status();
            if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
                return Err(StorageError::Auth);
            }
            if !status.is_success() {
                let body = res.text().await.unwrap_or_default();
                return Err(map_status(status, &body));
            }
            if self.remote_dir.is_empty() {
                return Ok(());
            }
            self.ensure_collection("").await?;
            let url = self.collection_url("")?;
            let res = self
                .request(method("PROPFIND"), &url)
                .header("Depth", "0")
                .send()
                .await
                .map_err(network)?;
            let status = res.status();
            if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
                return Err(StorageError::Auth);
            }
            if !status.is_success() {
                let body = res.text().await.unwrap_or_default();
                return Err(map_status(status, &body));
            }
            Ok(())
        })
    }
}

fn method(name: &'static str) -> Method {
    Method::from_bytes(name.as_bytes()).expect("valid HTTP method")
}

fn network(err: reqwest::Error) -> StorageError {
    // `err` carries the URL, never the credentials (Basic auth is a header).
    StorageError::Network(err.to_string())
}

fn map_status(status: StatusCode, body: &str) -> StorageError {
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => StorageError::Auth,
        StatusCode::NOT_FOUND => StorageError::NotFound,
        _ => {
            let snippet: String = body
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(200)
                .collect();
            if snippet.is_empty() {
                StorageError::Protocol(format!("WebDAV answered HTTP {}", status.as_u16()))
            } else {
                StorageError::Protocol(format!("WebDAV answered HTTP {}: {snippet}", status.as_u16()))
            }
        }
    }
}

// ─── PROPFIND response parsing ───────────────────────────────────────────────

/// One `<response>` of a `multistatus` body.
struct DavEntry {
    href: String,
    size: u64,
    modified: Option<SystemTime>,
    is_collection: bool,
}

/// Namespace prefixes vary per server (`d:href`, `D:href`, `<href>`), so every
/// pattern ignores the prefix and matches the local name only.
fn pattern(local: &str) -> Regex {
    Regex::new(&format!(
        r"(?s)<(?:[A-Za-z0-9_.-]+:)?{local}\b[^>]*>(.*?)</(?:[A-Za-z0-9_.-]+:)?{local}>"
    ))
    .expect("valid regex")
}

fn first_text(re: &Regex, text: &str) -> Option<String> {
    re.captures(text)
        .and_then(|caps| caps.get(1))
        .map(|m| xml_unescape(m.as_str().trim()))
}

fn parse_multistatus(xml: &str) -> Vec<DavEntry> {
    static RESPONSE: OnceLock<Regex> = OnceLock::new();
    static HREF: OnceLock<Regex> = OnceLock::new();
    static SIZE: OnceLock<Regex> = OnceLock::new();
    static MODIFIED: OnceLock<Regex> = OnceLock::new();
    static COLLECTION: OnceLock<Regex> = OnceLock::new();

    let response = RESPONSE.get_or_init(|| pattern("response"));
    let href = HREF.get_or_init(|| pattern("href"));
    let size = SIZE.get_or_init(|| pattern("getcontentlength"));
    let modified = MODIFIED.get_or_init(|| pattern("getlastmodified"));
    let collection =
        COLLECTION.get_or_init(|| Regex::new(r"(?i)<(?:[A-Za-z0-9_.-]+:)?collection\b").unwrap());

    let mut out = Vec::new();
    for block in response.captures_iter(xml) {
        let Some(block) = block.get(1) else { continue };
        let block = block.as_str();
        let Some(href) = first_text(href, block) else {
            continue;
        };
        let size = first_text(size, block)
            .and_then(|text| text.trim().parse::<u64>().ok())
            .unwrap_or(0);
        let modified = first_text(modified, block).and_then(|text| {
            chrono::DateTime::parse_from_rfc2822(text.trim())
                .ok()
                .map(SystemTime::from)
        });
        out.push(DavEntry {
            href,
            size,
            modified,
            is_collection: collection.is_match(block),
        });
    }
    out
}

/// The five predefined entities and numeric references a server may put in an
/// `href` (a file name with `&` comes back as `&amp;`).
fn xml_unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];
        let Some(end) = after.find(';') else {
            out.push_str(after);
            return out;
        };
        let entity = &after[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|dec| dec.parse::<u32>().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(ch) => out.push(ch),
            None => out.push_str(&after[..=end]),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    #[derive(Debug, Clone)]
    struct Seen {
        method: String,
        path: String,
        authorization: Option<String>,
        destination: Option<String>,
    }

    /// A minimal WebDAV server: records every request and answers by method.
    struct FakeDav {
        base: String,
        seen: Arc<Mutex<Vec<Seen>>>,
    }

    impl FakeDav {
        fn start(user: &str, password: &str) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
            let addr = listener.local_addr().expect("addr");
            let seen: Arc<Mutex<Vec<Seen>>> = Arc::new(Mutex::new(Vec::new()));
            let expected = format!("basic {}", BASE64.encode(format!("{user}:{password}")));
            let seen_thread = seen.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { break };
                    let seen = seen_thread.clone();
                    let expected = expected.clone();
                    std::thread::spawn(move || {
                        let Ok(clone) = stream.try_clone() else { return };
                        let mut reader = BufReader::new(clone);
                        let mut request_line = String::new();
                        if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
                            return;
                        }
                        let mut parts = request_line.split_whitespace();
                        let method = parts.next().unwrap_or("").to_string();
                        let path = parts.next().unwrap_or("").to_string();
                        let mut content_length = 0usize;
                        let mut authorization = None;
                        let mut destination = None;
                        loop {
                            let mut line = String::new();
                            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                                break;
                            }
                            let line = line.trim_end();
                            if line.is_empty() {
                                break;
                            }
                            if let Some((name, value)) = line.split_once(':') {
                                match name.trim().to_ascii_lowercase().as_str() {
                                    "content-length" => {
                                        content_length = value.trim().parse().unwrap_or(0)
                                    }
                                    "authorization" => authorization = Some(value.trim().to_string()),
                                    "destination" => destination = Some(value.trim().to_string()),
                                    _ => {}
                                }
                            }
                        }
                        if content_length > 0 {
                            let mut body = vec![0u8; content_length];
                            let _ = reader.read_exact(&mut body);
                        }
                        seen.lock().unwrap().push(Seen {
                            method: method.clone(),
                            path: path.clone(),
                            authorization: authorization.clone(),
                            destination,
                        });
                        let authed = authorization
                            .map(|value| {
                                value.to_ascii_lowercase() == expected.to_ascii_lowercase()
                            })
                            .unwrap_or(false);
                        let (status, body): (u16, &str) = if !authed {
                            (401, "")
                        } else {
                            match method.as_str() {
                                "PROPFIND" => (207, MULTISTATUS),
                                "MKCOL" => (405, ""),
                                "PUT" | "MOVE" => (201, ""),
                                "GET" => (200, "hello dav"),
                                "DELETE" => (204, ""),
                                _ => (405, ""),
                            }
                        };
                        let reason = match status {
                            200 => "OK",
                            201 => "Created",
                            204 => "No Content",
                            207 => "Multi-Status",
                            401 => "Unauthorized",
                            405 => "Method Not Allowed",
                            _ => "Status",
                        };
                        let response = format!(
                            "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(response.as_bytes());
                        let _ = stream.flush();
                    });
                }
            });
            Self {
                base: format!("http://{addr}/dav"),
                seen,
            }
        }

        fn target(&self) -> crate::WebDavTarget {
            crate::WebDavTarget {
                url: self.base.clone(),
                username: "alice".to_string(),
                password: "secret".to_string(),
                remote_dir: "backups".to_string(),
                allow_insecure_http: true,
            }
        }
    }

    const MULTISTATUS: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:">
<d:response><d:href>/dav/backups/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat></d:response>
<d:response><d:href>/dav/backups/rabbit-chat-studio-20261224-101500.backup.zip</d:href><d:propstat><d:prop><d:getcontentlength>1234</d:getcontentlength><d:getlastmodified>Thu, 24 Dec 2026 10:15:00 GMT</d:getlastmodified><d:resourcetype/></d:prop></d:propstat></d:response>
<d:response><d:href>/dav/backups/other.zip</d:href><d:propstat><d:prop><d:getcontentlength>7</d:getcontentlength><d:resourcetype/></d:prop></d:propstat></d:response>
<d:response><d:href>/dav/backups/sub/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat></d:response>
</d:multistatus>"#;

    fn scratch_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rabbit-dav-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("scratch");
        let path = dir.join(name);
        std::fs::write(&path, b"archive bytes").expect("write");
        path
    }

    #[tokio::test]
    async fn put_uploads_to_a_part_file_then_moves_it_into_place() {
        let dav = FakeDav::start("alice", "secret");
        let storage = WebDavStorage::from_target(&dav.target()).expect("storage");
        let src = scratch_file("backup.zip");

        let entry = storage
            .put_file("rabbit-chat-studio-20261224-101500.backup.zip", &src)
            .await
            .expect("put");
        assert_eq!(entry.key, "rabbit-chat-studio-20261224-101500.backup.zip");
        assert_eq!(entry.size, 13);

        let seen = dav.seen.lock().unwrap().clone();
        let methods: Vec<&str> = seen.iter().map(|s| s.method.as_str()).collect();
        assert_eq!(methods, vec!["MKCOL", "PUT", "MOVE"]);
        assert_eq!(
            seen[1].path,
            "/dav/backups/rabbit-chat-studio-20261224-101500.backup.zip.part"
        );
        assert_eq!(seen[2].path, seen[1].path);
        assert_eq!(
            seen[2].destination.clone(),
            Some(format!(
                "{}/backups/rabbit-chat-studio-20261224-101500.backup.zip",
                dav.base
            ))
        );
        // Basic auth travels in the header, never in the URL.
        assert_eq!(
            seen[1].authorization.as_deref().map(str::to_ascii_lowercase),
            Some(format!("basic {}", BASE64.encode("alice:secret")).to_ascii_lowercase())
        );
        assert!(!seen.iter().any(|s| s.path.contains("alice")));
        let _ = std::fs::remove_dir_all(src.parent().unwrap());
    }

    #[tokio::test]
    async fn list_reads_the_multistatus_body_and_skips_collections() {
        let dav = FakeDav::start("alice", "secret");
        let storage = WebDavStorage::from_target(&dav.target()).expect("storage");
        let mut entries = storage.list("").await.expect("list");
        entries.sort_by(|a, b| a.key.cmp(&b.key));
        let keys: Vec<&str> = entries.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(
            keys,
            vec!["other.zip", "rabbit-chat-studio-20261224-101500.backup.zip"]
        );
        assert_eq!(entries[1].size, 1234);
        assert_eq!(entries[0].size, 7);
        assert!(entries[1].modified.is_some());

        let backups = storage
            .list("rabbit-chat-studio-")
            .await
            .expect("list prefix");
        assert_eq!(backups.len(), 1);
        let seen = dav.seen.lock().unwrap().clone();
        assert_eq!(seen[0].method, "PROPFIND");
        assert_eq!(seen[0].path, "/dav/backups/");
    }

    #[tokio::test]
    async fn get_downloads_to_the_destination_file() {
        let dav = FakeDav::start("alice", "secret");
        let storage = WebDavStorage::from_target(&dav.target()).expect("storage");
        let dir = std::env::temp_dir().join(format!("rabbit-dav-get-{}", uuid::Uuid::new_v4()));
        let dest = dir.join("restored.zip");
        let entry = storage.get_file("other.zip", &dest).await.expect("get");
        assert_eq!(entry.key, "other.zip");
        assert_eq!(std::fs::read(&dest).expect("read"), b"hello dav");
        assert!(!dir.join("restored.zip.part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_wrong_password_maps_to_auth() {
        let dav = FakeDav::start("alice", "secret");
        let mut target = dav.target();
        target.password = "wrong".to_string();
        let storage = WebDavStorage::from_target(&target).expect("storage");
        assert_eq!(storage.list("").await, Err(StorageError::Auth));
        assert_eq!(storage.probe().await, Err(StorageError::Auth));
    }

    #[test]
    fn status_codes_map_to_classified_errors() {
        assert_eq!(map_status(StatusCode::NOT_FOUND, ""), StorageError::NotFound);
        assert_eq!(map_status(StatusCode::UNAUTHORIZED, ""), StorageError::Auth);
        assert_eq!(map_status(StatusCode::FORBIDDEN, ""), StorageError::Auth);
        let other = map_status(StatusCode::INTERNAL_SERVER_ERROR, "  boom\n details ");
        assert!(matches!(other, StorageError::Protocol(ref text) if text.contains("500") && text.contains("boom details")));
    }

    #[tokio::test]
    async fn probe_creates_the_remote_directory() {
        let dav = FakeDav::start("alice", "secret");
        let storage = WebDavStorage::from_target(&dav.target()).expect("storage");
        storage.probe().await.expect("probe");
        let seen = dav.seen.lock().unwrap().clone();
        let methods: Vec<&str> = seen.iter().map(|s| s.method.as_str()).collect();
        assert_eq!(methods, vec!["PROPFIND", "MKCOL", "PROPFIND"]);
    }

    #[test]
    fn from_target_rejects_plain_http_unless_allowed_and_bad_dirs() {
        let mut target = crate::WebDavTarget {
            url: "http://dav.example.com/".into(),
            username: "u".into(),
            password: "p".into(),
            remote_dir: "backups".into(),
            allow_insecure_http: false,
        };
        assert!(WebDavStorage::from_target(&target).is_err());
        target.allow_insecure_http = true;
        assert!(WebDavStorage::from_target(&target).is_ok());
        target.remote_dir = "../escape".into();
        assert!(WebDavStorage::from_target(&target).is_err());
        target.remote_dir = "backups".into();
        target.url = "ftp://example.com".into();
        assert!(WebDavStorage::from_target(&target).is_err());
    }

    #[test]
    fn xml_entities_in_hrefs_are_unescaped() {
        assert_eq!(xml_unescape("a&amp;b.zip"), "a&b.zip");
        assert_eq!(xml_unescape("&#x41;&#66;"), "AB");
        assert_eq!(xml_unescape("plain"), "plain");
    }
}