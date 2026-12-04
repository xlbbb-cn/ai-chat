//! "Go there" cards: a `webbrowse` / `webfile` block in a reply, opened on click.
//!
//! The destination is written by the model, so it is untrusted input that ends
//! up in the OS shell. Both rules live here rather than in the webview: a link
//! may only be `http(s)`, and a file may only be inside the workspace — and a
//! file is only *opened* when the OS would display it. Anything that could run
//! (`.exe`, `.bat`, `.ps1`, `.lnk`…) is refused and can be revealed in the file
//! manager instead: starting a program is a decision the user makes in Explorer,
//! not one a model makes in a fence.
//!
//! `src/utils/linkTarget.ts` mirrors the link rule so a card can say "this is not
//! a link" before it draws a button; this module is the copy that decides.

use std::path::Path;

use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use crate::AppState;

/// Longest accepted link. Browsers disagree above this, and a card is a one-line
/// address anyway.
const MAX_URL_LEN: usize = 2048;

/// Extensions the card may hand to the OS default handler.
///
/// A display whitelist, not a security device on its own: every entry is a
/// document, an image, a media file or a page — something a default handler
/// *shows*. `.exe`, `.bat`, `.cmd`, `.ps1`, `.msi`, `.lnk`, `.vbs`, `.js` and
/// `.jar` are deliberately absent, so a fence cannot make the user run a file by
/// dressing it as "here is the report".
const OPENABLE_EXTENSIONS: &[&str] = &[
    // documents
    "pdf", "doc", "docx", "odt", "rtf", "tex", "epub",
    // spreadsheets and data
    "xls", "xlsx", "ods", "csv", "tsv", "json", "xml", "yaml", "yml", "toml", "ini",
    // plain text
    "txt", "md", "markdown", "log",
    // pages
    "html", "htm", "svg",
    // images
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "avif", "ico",
    // media
    "mp3", "wav", "m4a", "ogg", "flac", "mp4", "webm", "mov", "mkv",
];

/// Accept only a plain `http(s)` URL and return it in the spelling the user saw.
///
/// `javascript:`, `data:`, `file:` and `vbscript:` are exactly what makes an
/// "open this link" button dangerous, so the scheme is a whitelist. Credentials
/// (`https://github.com@evil.example`) are refused too: the card shows the host,
/// and a URL that reads as one host while opening another has no use here.
pub(crate) fn validate_web_target(raw: &str) -> Result<String, String> {
    let url = raw.trim();
    if url.is_empty() {
        return Err("the card holds no link".to_string());
    }
    if url.len() > MAX_URL_LEN {
        return Err(format!("the link is longer than {MAX_URL_LEN} characters"));
    }
    // A space or a control character means this is not an address; the OS
    // opener would either refuse it or split it at the first space.
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("the link contains whitespace or control characters".to_string());
    }
    let lower = url.to_ascii_lowercase();
    let after_scheme = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .ok_or_else(|| "only http and https links are opened".to_string())?;
    let host = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    if host.is_empty() || host.starts_with(':') {
        return Err("the link has no host".to_string());
    }
    if host.contains('@') {
        return Err("the link carries credentials, which are refused".to_string());
    }
    Ok(url.to_string())
}

/// Would the OS *show* this file, rather than run it?
pub(crate) fn is_openable_extension(path: &Path) -> bool {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some(ext) => OPENABLE_EXTENSIONS
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(ext)),
        None => false,
    }
}

/// Open one link from a `webbrowse` card in the user's default browser.
pub(crate) fn open_web_target(app: AppHandle, url: String) -> Result<(), String> {
    let url = validate_web_target(&url)?;
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

/// Open (or reveal) one workspace file from a `webfile` card.
///
/// `open` goes through the same sandbox every other workspace write uses, so a
/// card cannot reach a path outside the workspace even if the model writes one;
/// `reveal` selects the entry in the file manager and is always available.
pub(crate) fn open_workspace_target(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    mode: String,
) -> Result<(), String> {
    let workspace = state
        .workspace_dir
        .lock()
        .map(|dir| dir.clone())
        .map_err(|_| "workspace directory lock poisoned".to_string())?;
    let relative = crate::tools::paths::normalize_input_path(&path);
    if relative.trim().is_empty() {
        return Err("the card names no file".to_string());
    }
    let resolved = crate::tools::paths::resolve_safe_path(&workspace, &relative)?;
    if !resolved.exists() {
        return Err(format!("{relative} is not in the workspace"));
    }
    match mode.as_str() {
        "reveal" => app
            .opener()
            .reveal_item_in_dir(&resolved)
            .map_err(|e| e.to_string()),
        "open" => {
            if !is_openable_extension(&resolved) {
                return Err(format!(
                    "{relative} is not a file type that opens here; show it in the folder instead"
                ));
            }
            app.opener()
                .open_path(resolved.to_string_lossy().into_owned(), None::<&str>)
                .map_err(|e| e.to_string())
        }
        other => Err(format!("unknown open mode: {other}")),
    }
}

/// Whether each named path resolves to a file that is actually there.
///
/// The same sandbox `open_workspace_target` walks (`normalize_input_path`
/// then `resolve_safe_path`), applied to a batch: the reply's path chips are
/// rendered before anyone clicks them, so the webview asks once which
/// citations are real. A `false` is rendered as plain text — a chip promises
/// "reveal on click", and that promise only holds for files that exist.
pub(crate) fn stat_workspace_paths(
    state: State<'_, AppState>,
    paths: Vec<String>,
) -> Vec<bool> {
    let workspace = match state
        .workspace_dir
        .lock()
        .map(|dir| dir.clone())
    {
        Ok(dir) => dir,
        Err(_) => return vec![false; paths.len()],
    };
    stat_paths_in(&workspace, &paths)
}

/// `stat_workspace_paths` against an explicit root, so the batch check is
/// testable without the app state.
pub(crate) fn stat_paths_in(workspace: &Path, paths: &[String]) -> Vec<bool> {
    paths
        .iter()
        .map(|raw| {
            let relative = crate::tools::paths::normalize_input_path(raw);
            crate::tools::paths::resolve_safe_path(workspace, &relative)
                .map(|resolved| resolved.exists())
                .unwrap_or(false)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_http_and_https() {
        assert_eq!(
            validate_web_target("https://example.com/docs?q=1#top").unwrap(),
            "https://example.com/docs?q=1#top"
        );
        assert!(validate_web_target("  http://localhost:1420/x  ").is_ok());
        // The spelling is preserved: what the card shows is what opens.
        assert_eq!(
            validate_web_target("HTTPS://Example.COM/A").unwrap(),
            "HTTPS://Example.COM/A"
        );
    }

    #[test]
    fn refuses_other_schemes() {
        for url in [
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            "data:text/html,<script>alert(1)</script>",
            "file:///C:/Windows/System32/cmd.exe",
            "vbscript:msgbox(1)",
            "mailto:someone@example.com",
            "ms-settings:privacy",
        ] {
            assert!(validate_web_target(url).is_err(), "{url} must be refused");
        }
    }

    #[test]
    fn refuses_malformed_and_credentialed_links() {
        for url in [
            "",
            "   ",
            "https://",
            "https:///path",
            "https://:8080/",
            "https://github.com@evil.example/x",
            "https://user:secret@example.com/",
            "https://example.com/a b",
            "https://example.com/\nsecond",
        ] {
            assert!(validate_web_target(url).is_err(), "{url:?} must be refused");
        }
        let long = format!("https://example.com/{}", "x".repeat(MAX_URL_LEN));
        assert!(validate_web_target(&long).is_err());
    }

    #[test]
    fn only_displayable_files_are_opened() {
        for name in ["report.pdf", "chart.PNG", "notes.md", "data.csv", "clip.mp4"] {
            assert!(is_openable_extension(Path::new(name)), "{name} should open");
        }
        for name in [
            "setup.exe",
            "run.bat",
            "hook.cmd",
            "x.ps1",
            "shortcut.lnk",
            "evil.vbs",
            "app.jar",
            "no-extension",
        ] {
            assert!(
                !is_openable_extension(Path::new(name)),
                "{name} must not be opened"
            );
        }
    }

    #[test]
    fn stat_reports_only_existing_files_inside_the_workspace() {
        let root = std::env::temp_dir().join(format!(
            "ai-chat-stat-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/App.tsx"), "x").unwrap();
        let paths = vec![
            "src/App.tsx".to_string(),
            "src/missing.tsx".to_string(),
            "../escape.txt".to_string(),
            "/etc/passwd".to_string(),
        ];
        let answers = super::stat_paths_in(&root, &paths);
        assert_eq!(answers, vec![true, false, false, false]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
