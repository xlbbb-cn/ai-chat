//! A plugin's own settings page (`config_page`), served to a sandboxed frame.
//!
//! `plugin.json` may point at an HTML document inside the plugin folder
//! (`config_page`). The window shows it in a modal
//! (`components/PluginPageModal.tsx`); this module is what puts it there:
//!
//! - [`page_relative`] resolves `config_page` inside the plugin folder and
//!   refuses anything that would leave it (`..`, an absolute path, a symlink
//!   pointing out).
//! - [`page_view`] is what the command hands the window: the URL, and the
//!   settings the page starts with — `config::effective` with every `secret`
//!   field replaced by the same mask the form shows, plus the masked keys.
//! - [`serve`] answers the `pluginpage` URI scheme, which is how the document
//!   and its sibling assets (a stylesheet, an icon) reach the frame.
//!
//! Why a scheme rather than `srcdoc` (which `utils/htmlFigure.ts` uses): a
//! settings page is a small site, not one string — `<link href="page.css">`
//! only resolves when the document has a URL. The price is that the frame gets
//! a real origin, so the scheme has to carry the two walls `srcdoc` gets for
//! free:
//!
//! - **A token per plugin.** Every page shares one scheme origin, so a path
//!   like `/other-plugin/config.yaml` would otherwise read another plugin's
//!   folder. The URL therefore starts with an opaque token minted per plugin
//!   ([`PluginHost::page_token`]) and resolved back to that one folder.
//! - **A CSP on every response.** `default-src` is pinned to the scheme's own
//!   origin — sibling files load, the network does not, except for the loopback
//!   services a manifest names in `page_connect` ([page_connects]), which is
//!   how a settings page reaches the service it belongs to. The frame is
//!   created with `sandbox="allow-scripts"`, which keeps its origin opaque:
//!   no parent DOM, no app storage, no Tauri IPC (`window.__TAURI_INTERNALS__`
//!   is never injected into an opaque-origin frame, the same property
//!   `htmlFigure.ts` relies on). `'self'` would not match there, which is why
//!   the policy names the origin instead of using the keyword.
//!
//! The values file (`config.yaml`) is never served: the page receives secrets
//! masked through the message bridge, and a `fetch` of the file must not
//! become the way around that.

use serde::Serialize;
use serde_json::Value;
use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};
use tauri::http::{header, Request, Response, StatusCode};
use tauri::{Manager, Runtime, UriSchemeContext};

use super::config::{self, FieldKind};
use super::{Plugin, PluginHost};

/// URI scheme the page and its sibling assets are served under.
pub const PAGE_SCHEME: &str = "pluginpage";

/// Largest file the scheme serves (bytes).
pub const MAX_PAGE_ASSET_BYTES: u64 = 2 * 1024 * 1024;

/// Cap on live page tokens. Past it the table is dropped and the next open
/// mints a fresh token; a plugin folder can only ever unlock its own files, so
/// a stale token costs nothing but a reload.
pub const MAX_PAGE_SCOPES: usize = 64;

/// Cap on `page_connect` entries kept for one plugin.
pub const MAX_PAGE_CONNECTS: usize = 4;

/// Schemes a `page_connect` entry may use. Plain `http` / `ws` are allowed
/// on purpose: the address is loopback, so a certificate proves nothing a port
/// does not, and a plugin's own service is usually a local server.
pub const PAGE_CONNECT_SCHEMES: [&str; 4] = ["http", "https", "ws", "wss"];

/// Hosts a `page_connect` entry may point at — the loopback set, nothing else.
pub const PAGE_CONNECT_HOSTS: [&str; 3] = ["127.0.0.1", "localhost", "[::1]"];

/// What one capability token unlocks: the plugin folder a page may read.
#[derive(Debug, Clone)]
pub struct PageScope {
    pub plugin_id: String,
    pub dir: PathBuf,
}

/// One plugin's page, as the modal receives it.
#[derive(Debug, Clone, Serialize)]
pub struct PluginPageView {
    pub plugin_id: String,
    /// Manifest `name`, falling back to the id.
    pub name: String,
    /// URL of the page document under the `pluginpage` scheme.
    pub url: String,
    /// `config_page` as the manifest spells it (plugin-relative, posix style).
    pub page: String,
    /// Effective settings; `secret` fields carry [`config::SECRET_MASK`].
    pub values: Value,
    /// Keys whose value is masked; echoing the mask back keeps the stored one.
    pub secrets: Vec<String>,
    /// Loopback services this page may reach (`page_connect`), normalised.
    pub connect: Vec<String>,
}

/// Origin the `pluginpage` scheme answers on, per platform.
///
/// WebView2 (Windows / Android) serves a custom scheme as
/// `http://<scheme>.localhost`; WebKitGTK and WKWebView keep the scheme
/// (`<scheme>://localhost`). The same string is the URL prefix and the CSP
/// source, so the two cannot drift apart.
pub fn page_origin() -> String {
    #[cfg(any(target_os = "windows", target_os = "android"))]
    {
        format!("http://{PAGE_SCHEME}.localhost")
    }
    #[cfg(not(any(target_os = "windows", target_os = "android")))]
    {
        format!("{PAGE_SCHEME}://localhost")
    }
}

/// Absolute URL of one file inside a token's scope.
pub fn page_url(token: &str, relative: &str) -> String {
    format!("{}/{token}/{}", page_origin(), relative.trim_start_matches('/'))
}

/// The policy every response carries.
///
/// The origin is spelled out rather than `'self'`: the frame's origin is opaque
/// (the sandbox drops `allow-same-origin`), and `'self'` matches nothing there.
/// Everything outside the plugin's own folder is shut, with one deliberate
/// exception: `connect-src` also names the loopback services the manifest lists
/// in `page_connect`, so a settings page can reach the service it belongs to.
/// An empty list leaves the policy exactly as tight as it was, and the list is
/// normalised again here, so a manifest cannot inject policy text.
pub fn page_csp(page_connect: &[String]) -> String {
    let origin = page_origin();
    let (connects, _) = page_connects(page_connect);
    let mut connect = origin.clone();
    for service in &connects {
        connect.push(' ');
        connect.push_str(service);
    }
    [
        format!("default-src {origin}"),
        format!("script-src {origin} 'unsafe-inline'"),
        format!("style-src {origin} 'unsafe-inline'"),
        format!("img-src {origin} data: blob:"),
        format!("media-src {origin} data: blob:"),
        format!("font-src {origin} data:"),
        format!("connect-src {connect}"),
        format!("base-uri {origin}"),
        "form-action 'none'".to_string(),
        "frame-src 'none'".to_string(),
        "object-src 'none'".to_string(),
    ]
    .join("; ")
}

/// Normalise `page_connect`: the loopback services one page may reach.
///
/// Returns `(accepted, rejected)`. An entry survives only when it is
/// `scheme://host:port` with a scheme in [`PAGE_CONNECT_SCHEMES`], a host in
/// [`PAGE_CONNECT_HOSTS`] and an explicit port — the point is a page talking to
/// the service it belongs to, not a page reaching the machine. Everything else
/// is dropped with a reason for the diagnostics, never silently: a typo in the
/// manifest is the usual way a page "cannot connect".
///
/// Accepted entries come back normalised, deduplicated and capped at
/// [`MAX_PAGE_CONNECTS`]. The same function guards the CSP itself, so nothing
/// here trusts the manifest twice.
pub fn page_connects(raw: &[String]) -> (Vec<String>, Vec<String>) {
    let mut accepted: Vec<String> = Vec::new();
    let mut rejected: Vec<String> = Vec::new();
    for entry in raw {
        // A trailing slash is the same address; a path is not.
        let text = entry.trim().trim_end_matches('/');
        if text.is_empty() {
            continue;
        }
        let Some((scheme, rest)) = text.split_once("://") else {
            rejected.push(format!(
                "page_connect `{entry}` needs a scheme (`http://`, `ws://`)"
            ));
            continue;
        };
        let scheme = scheme.to_ascii_lowercase();
        if !PAGE_CONNECT_SCHEMES.contains(&scheme.as_str()) {
            rejected.push(format!(
                "page_connect `{entry}` uses `{scheme}://`; only http/https/ws/wss are allowed"
            ));
            continue;
        }
        // A path, query, fragment or credentials would widen what the entry
        // means: it names a service origin, nothing more.
        if rest.contains(['/', '?', '#', '@', '\\'])
            || rest
                .chars()
                .any(|ch| ch.is_whitespace() || ch == ';' || ch == '\'')
        {
            rejected.push(format!(
                "page_connect `{entry}` must be `scheme://host:port` with no path, query or credentials"
            ));
            continue;
        }
        let Some((host, port)) = split_host_port(rest) else {
            rejected.push(format!(
                "page_connect `{entry}` needs an explicit port (`http://127.0.0.1:8766`)"
            ));
            continue;
        };
        let host = host.to_ascii_lowercase();
        if !PAGE_CONNECT_HOSTS.contains(&host.as_str()) {
            rejected.push(format!(
                "page_connect `{entry}` must point at loopback (127.0.0.1, localhost or [::1])"
            ));
            continue;
        }
        let normalised = format!("{scheme}://{host}:{port}");
        if !accepted.contains(&normalised) {
            accepted.push(normalised);
        }
    }
    if accepted.len() > MAX_PAGE_CONNECTS {
        rejected.push(format!(
            "page_connect keeps only the first {MAX_PAGE_CONNECTS} entries"
        ));
        accepted.truncate(MAX_PAGE_CONNECTS);
    }
    (accepted, rejected)
}

/// Split `host:port`, keeping a bracketed IPv6 host together; `None` when the
/// port is missing or not a number.
fn split_host_port(rest: &str) -> Option<(&str, u16)> {
    let split = rest.rfind(':')?;
    let (host, port) = (&rest[..split], &rest[split + 1..]);
    if host.is_empty() || port.is_empty() || !port.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    match port.parse::<u16>() {
        Ok(0) | Err(_) => None,
        Ok(port) => Some((host, port)),
    }
}

/// Split a relative path into its parts, or `None` when it could leave a root.
///
/// `raw` is untrusted twice over — it comes from the manifest and from a URL
/// path — so the rule is an allow list: plain segments only, no `..`, no `.`,
/// no root, no drive prefix, no empty segment.
pub fn safe_relative(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim().trim_start_matches(['/', '\\']);
    if trimmed.is_empty() {
        return None;
    }
    let mut out = PathBuf::new();
    for segment in trimmed.split(['/', '\\']) {
        if segment.is_empty() || segment == "." || segment == ".." {
            return None;
        }
        if segment.contains(':') || segment.contains('\0') {
            return None;
        }
        out.push(segment);
    }
    // `PathBuf::push` of a bare segment cannot introduce a prefix, but the
    // components check is the guard that keeps this true if the loop changes.
    if out
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
    {
        return None;
    }
    Some(out)
}

/// `config_page` as a validated, posix-style plugin-relative path.
///
/// Refuses a path that leaves the plugin folder (through `..` or a symlink), a
/// file that is not there, and anything that is not an `.html`/`.htm` document.
pub fn page_relative(plugin: &Plugin) -> Result<String, String> {
    let raw = plugin.manifest.config_page.trim();
    if raw.is_empty() {
        return Err(format!("plugin `{}` declares no config_page", plugin.manifest.id));
    }
    let relative = safe_relative(raw)
        .ok_or_else(|| format!("config_page `{raw}` must be a relative path inside the plugin folder"))?;
    let extension = relative
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if extension != "html" && extension != "htm" {
        return Err(format!("config_page `{raw}` must be an .html file"));
    }
    let root = plugin
        .dir
        .canonicalize()
        .map_err(|err| format!("plugin folder {}: {err}", plugin.dir.display()))?;
    let file = plugin
        .dir
        .join(&relative)
        .canonicalize()
        .map_err(|err| format!("config_page `{raw}`: {err}"))?;
    if !file.starts_with(&root) {
        return Err(format!("config_page `{raw}` points outside the plugin folder"));
    }
    if !file.is_file() {
        return Err(format!("config_page `{raw}` is not a file"));
    }
    Ok(relative
        .components()
        .filter_map(|part| match part {
            Component::Normal(text) => Some(text.to_string_lossy().to_string()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/"))
}

/// The settings payload a page starts with, and the keys that are masked.
///
/// Same rule as the form: a `secret` field never leaves the backend in clear
/// text, and echoing the mask back on save keeps the stored value
/// (`config::validate`). A plugin without a schema owns its own shape, so its
/// stored values go through as they are — there is no declared secret to mask.
pub fn page_values(plugin: &Plugin) -> (Value, Vec<String>) {
    let stored = config::load_values(&plugin.dir);
    match config::load_schema(&plugin.dir, plugin.manifest.schema_file()) {
        Ok(Some(schema)) => {
            let mut values = config::effective(&schema, &stored);
            let mut secrets = Vec::new();
            for field in config::fields(&schema) {
                if field.kind == FieldKind::Secret && values.contains_key(&field.key) {
                    values.insert(
                        field.key.clone(),
                        Value::String(config::SECRET_MASK.to_string()),
                    );
                    secrets.push(field.key.clone());
                }
            }
            (Value::Object(values), secrets)
        }
        _ => (Value::Object(stored), Vec::new()),
    }
}

/// Everything the modal needs to open one plugin's page.
pub fn page_view(host: &PluginHost, plugin: &Plugin) -> Result<PluginPageView, String> {
    let page = page_relative(plugin)?;
    let token = host.page_token(&plugin.manifest.id, &plugin.dir);
    let (values, secrets) = page_values(plugin);
    let (connect, _) = page_connects(&plugin.manifest.page_connect);
    Ok(PluginPageView {
        plugin_id: plugin.manifest.id.clone(),
        name: if plugin.manifest.name.trim().is_empty() {
            plugin.manifest.id.clone()
        } else {
            plugin.manifest.name.clone()
        },
        url: page_url(&token, &page),
        page,
        values,
        secrets,
        connect,
    })
}

impl PluginHost {
    /// The capability token of one plugin's page, minted on first open.
    ///
    /// Reused while the plugin stays in the same folder, so re-opening the
    /// modal does not churn tokens; a plugin that moved (workspace switch,
    /// reinstall) gets a fresh one and the old token stops resolving.
    pub fn page_token(&self, plugin_id: &str, dir: &Path) -> String {
        let mut map = crate::util::lock_recover(&self.page_scopes);
        if let Some((token, _)) = map
            .iter()
            .find(|(_, scope)| scope.plugin_id == plugin_id && scope.dir == dir)
        {
            return token.clone();
        }
        map.retain(|_, scope| scope.plugin_id != plugin_id);
        if map.len() >= MAX_PAGE_SCOPES {
            map.clear();
        }
        let token = uuid::Uuid::new_v4().simple().to_string();
        map.insert(
            token.clone(),
            PageScope {
                plugin_id: plugin_id.to_string(),
                dir: dir.to_path_buf(),
            },
        );
        token
    }

    /// The folder a token unlocks; `None` for an unknown token.
    pub fn page_dir(&self, token: &str) -> Option<PathBuf> {
        let map = crate::util::lock_recover(&self.page_scopes);
        map.get(token).map(|scope| scope.dir.clone())
    }

    /// The whole scope a token unlocks — the plugin id as well as the folder —
    /// for the scheme handler, which needs that plugin's current
    /// `page_connect` to build the CSP.
    pub fn page_scope(&self, token: &str) -> Option<PageScope> {
        let map = crate::util::lock_recover(&self.page_scopes);
        map.get(token).cloned()
    }

    /// Forget every page token (workspace switch, plugin removed).
    pub fn clear_page_tokens(&self) {
        crate::util::lock_recover(&self.page_scopes).clear();
    }
}

/// Answer one `pluginpage://` request.
///
/// Path shape: `/<token>/<path inside that token's folder>`. Anything else is
/// a 404 — the token is the only way in, and it names exactly one folder.
pub fn serve<R: Runtime>(
    ctx: UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
) -> Response<Cow<'static, [u8]>> {
    let Some(state) = ctx.app_handle().try_state::<crate::AppState>() else {
        return text(StatusCode::SERVICE_UNAVAILABLE, "app state is not ready");
    };
    let path = request.uri().path().to_string();
    let mut segments = path.trim_start_matches('/').splitn(2, '/');
    let token = segments.next().unwrap_or("");
    let rest = segments.next().unwrap_or("");
    let Some(scope) = state.plugins.page_scope(token) else {
        return text(StatusCode::NOT_FOUND, "not found");
    };
    // The policy follows the *current* manifest: a `page_connect` edit applies
    // on the next reload without re-opening the modal, and a plugin that is gone
    // falls back to the closed policy. The scan is a handful of small reads —
    // the same one an IPC settings call already pays for.
    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    let page_connect = current_connects(&workspace, &scope.plugin_id);
    let dir = scope.dir;
    let Some(relative) = percent_decode(rest).and_then(|text| safe_relative(&text)) else {
        return text(StatusCode::NOT_FOUND, "not found");
    };
    // The values file holds secrets in clear text; the page receives them
    // masked over the bridge instead.
    if is_values_file(&relative) {
        return text(StatusCode::NOT_FOUND, "not found");
    }
    let Ok(root) = dir.canonicalize() else {
        return text(StatusCode::NOT_FOUND, "not found");
    };
    let Ok(file) = dir.join(&relative).canonicalize() else {
        return text(StatusCode::NOT_FOUND, "not found");
    };
    if !file.starts_with(&root) || !file.is_file() {
        return text(StatusCode::NOT_FOUND, "not found");
    }
    let Ok(meta) = std::fs::metadata(&file) else {
        return text(StatusCode::NOT_FOUND, "not found");
    };
    if meta.len() > MAX_PAGE_ASSET_BYTES {
        return text(StatusCode::PAYLOAD_TOO_LARGE, "file is too large to serve");
    }
    let Ok(bytes) = std::fs::read(&file) else {
        return text(StatusCode::NOT_FOUND, "not found");
    };
    let response = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime_for(&file))
        .header("x-content-type-options", "nosniff")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::CONTENT_SECURITY_POLICY, page_csp(&page_connect))
        .body(Cow::Owned(bytes))
        .unwrap_or_else(|_| text(StatusCode::INTERNAL_SERVER_ERROR, "response failed"));
    response
}

/// The `page_connect` of one plugin, as its manifest stands right now.
fn current_connects(workspace: &Path, plugin_id: &str) -> Vec<String> {
    let registry = super::load_plugins(workspace);
    registry
        .get(plugin_id)
        .map(|plugin| plugin.manifest.page_connect.clone())
        .unwrap_or_default()
}

/// Whether a relative path is the plugin's values file.
fn is_values_file(relative: &Path) -> bool {
    relative
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.eq_ignore_ascii_case(config::VALUES_FILE))
        .unwrap_or(false)
}

/// Content type from the extension; an unknown one is served as bytes.
fn mime_for(path: &Path) -> &'static str {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match extension.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "txt" | "md" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Decode `%XX` escapes in a URL path; `None` for a malformed one.
fn percent_decode(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = bytes.get(index + 1..index + 3)?;
            let text = std::str::from_utf8(hex).ok()?;
            out.push(u8::from_str_radix(text, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// A plain-text response for the failure paths.
fn text(status: StatusCode, message: &str) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header("x-content-type-options", "nosniff")
        .body(Cow::Owned(message.as_bytes().to_vec()))
        .unwrap_or_else(|_| {
            Response::builder()
                .status(StatusCode::INTERNAL_SERVER_ERROR)
                .body(Cow::Borrowed(&b"error"[..]))
                .expect("a fixed response always builds")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_decoding_refuses_a_malformed_escape() {
        assert_eq!(percent_decode("ui/page%20one.html").as_deref(), Some("ui/page one.html"));
        assert_eq!(percent_decode("plain.html").as_deref(), Some("plain.html"));
        assert_eq!(percent_decode("bad%2"), None);
        assert_eq!(percent_decode("bad%zz"), None);
    }

    #[test]
    fn the_mime_table_covers_what_a_page_loads() {
        assert_eq!(mime_for(Path::new("page.html")), "text/html; charset=utf-8");
        assert_eq!(mime_for(Path::new("page.CSS")), "text/css; charset=utf-8");
        assert_eq!(mime_for(Path::new("app.js")), "text/javascript; charset=utf-8");
        assert_eq!(mime_for(Path::new("icon.svg")), "image/svg+xml");
        assert_eq!(mime_for(Path::new("data.bin")), "application/octet-stream");
    }

    #[test]
    fn a_relative_path_may_not_leave_its_root() {
        assert!(safe_relative("ui/page.html").is_some());
        assert!(safe_relative("../page.html").is_none());
        assert!(safe_relative("ui/../../page.html").is_none());
        assert!(safe_relative(".").is_none());
        assert!(safe_relative("").is_none());
    }
}
