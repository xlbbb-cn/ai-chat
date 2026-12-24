//! Workspace file listing and reading for the composer's `@file` mentions.
//!
//! The chat input box offers an inline file picker: typing `@` opens a popup
//! that filters workspace files by name, and a mention may carry a line range
//! (`@src/App.tsx#12`, `@src/App.tsx#12-24`, `@src/App.tsx#12-`). The webview
//! has no filesystem access of its own, so these three commands expose exactly
//! what that picker needs:
//!
//! * [`list_workspace_files`] — relative paths of the files the model could be
//!   shown (hidden/gitignore aware, capped);
//! * [`read_workspace_file_range`] — a text file, optionally sliced to a line
//!   range;
//! * [`read_workspace_file_bytes`] — base64 payload for image/binary mentions,
//!   which are attached whole (a line range is meaningless there).
//!
//! The composer also *writes*: a file pasted with `Ctrl+V` or dropped onto the
//! input box lands in `<workspace>/.data/tmp/` and becomes an `@@<name>` mention
//! ([`save_pasted_file`], [`import_workspace_paths`]). That is the app's scratch
//! area ([`crate::workspace::tmp_root`]), so a paste never shows up among the
//! user's tracked files — and [`resolve_in_workspace`] opens exactly that one
//! subdirectory of `.data`, so the mention can still be read back while the
//! database, skills and scripts stay unreachable from the composer. The stored
//! name is the file's own (no timestamp prefix), which is what keeps `@@<name>`
//! short; the folder is shared with the PDF cache and the sub-agent exchange
//! batches (`agents/`), and those are directories, so the stale sweep never
//! touches them.
//!
//! Every path is resolved against the workspace root and must stay inside it:
//! the UI can only *name* a path, so this check is the only thing between a
//! typo (or `../`) and reading arbitrary files.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use ignore::WalkBuilder;
use serde::Serialize;
use std::path::{Component, Path, PathBuf};
use tauri::State;

use crate::AppState;

/// Cap on the popup's file list. A larger tree is not navigable in a keyboard
/// popup anyway, and the walk would stall the command.
const MAX_LISTED_FILES: usize = 20_000;

/// Directories never offered as `@` mentions: VCS metadata, build output and
/// this application's own state (`.data` holds the database, skills, scripts).
const SKIP_DIRS: &[&str] = &[
    ".git",
    ".svn",
    ".hg",
    ".data",
    "node_modules",
    "target",
    "dist",
    "build",
    ".venv",
    "venv",
    "__pycache__",
    ".next",
    ".cache",
];

/// Largest text file offered whole or sliced (8 MiB).
const MAX_TEXT_BYTES: u64 = 8 * 1024 * 1024;

/// Largest binary file attached through a mention (24 MiB before base64).
const MAX_BINARY_BYTES: u64 = 24 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceFileEntry {
    /// Workspace-relative path with `/` separators.
    pub path: String,
    /// File name (basename) — the "extern name" the popup filters on.
    pub name: String,
    /// Lowercase extension without the dot (`""` when there is none).
    pub ext: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceFileRange {
    pub text: String,
    pub total_lines: u64,
    /// 1-based first line held by `text`.
    pub start_line: u64,
    /// 1-based last line held by `text`.
    pub end_line: u64,
    /// The requested range ran past the end of the file and was clamped.
    pub truncated: bool,
}

fn workspace_root(state: &State<'_, AppState>) -> Result<PathBuf, String> {
    state
        .workspace_dir
        .lock()
        .map(|dir| dir.clone())
        .map_err(|_| "workspace directory lock poisoned".to_string())
}

/// Resolve a UI-provided relative path, refusing anything outside the
/// workspace or inside the app's own `.data` state — except `.data/tmp`.
///
/// `.data/tmp` is the one writable/readable corner of `.data`: composer pastes
/// land there ([`save_pasted_file`]) and a PDF mention is cached there, so a
/// mention has to be able to read its own paste back. Everything else under
/// `.data` (the database, skills, scripts, memory) stays unreachable from the
/// composer, and the comparison is component-wise so a sibling such as
/// `.data/tmpx` is *not* waved through.
///
/// Shared with [`crate::pdf_mentions`], which converts a mentioned PDF: the
/// rule is the same one (`@` can only *name* a path inside the workspace), so
/// it must not be re-implemented next to it.
pub(crate) fn resolve_in_workspace(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let trimmed = relative.trim();
    if trimmed.is_empty() {
        return Err("empty path".to_string());
    }
    let rel = Path::new(trimmed);
    // Only plain components: rejects absolute paths, `..`, drive prefixes and
    // `.`-padded tricks before anything touches the filesystem.
    if !rel
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
    {
        return Err(format!("path escapes the workspace: {trimmed}"));
    }
    let mut parts = rel.components();
    if parts.next().map(|c| c.as_os_str() == ".data").unwrap_or(false)
        && parts.next().map(|c| c.as_os_str() == "tmp") != Some(true)
    {
        return Err("only .data/tmp is readable from the composer".to_string());
    }

    let canonical = root
        .join(rel)
        .canonicalize()
        .map_err(|e| format!("{trimmed}: {e}"))?;
    let canonical_root = root.canonicalize().map_err(|e| format!("workspace: {e}"))?;
    if !canonical.starts_with(&canonical_root) {
        return Err(format!("path escapes the workspace: {trimmed}"));
    }
    Ok(canonical)
}

/// Slice `text` to the requested 1-based line range.
///
/// * `start = None` → from line 1
/// * `end = None` → to the last line (`#12-`)
/// * `start = end` → a single line (`#12`)
fn slice_lines(
    text: &str,
    start: Option<u64>,
    end: Option<u64>,
) -> Result<WorkspaceFileRange, String> {
    let lines: Vec<&str> = text.lines().collect();
    let total = lines.len() as u64;
    if total == 0 {
        return Err("file is empty".to_string());
    }

    let start_line = start.unwrap_or(1).max(1);
    if start_line > total {
        return Err(format!(
            "line {start_line} is past the end of the file ({total} lines)"
        ));
    }
    let requested_end = end.unwrap_or(total);
    let truncated = requested_end > total;
    let end_line = requested_end.min(total).max(start_line);

    let text = lines[(start_line - 1) as usize..end_line as usize].join("\n");
    Ok(WorkspaceFileRange {
        text,
        total_lines: total,
        start_line,
        end_line,
        truncated,
    })
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn extension_of_name(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() => ext.to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// Relative path with `/` separators, so the frontend never has to care about
/// the platform separator.
fn relative_path_of(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    Some(
        rel.components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
    )
}

fn is_skipped_dir(name: &str) -> bool {
    SKIP_DIRS.iter().any(|dir| name.eq_ignore_ascii_case(dir))
}

/// The directory the `@` list walks: the workspace root, narrowed to the
/// conversation's `#` sub-workspace when one is named.
///
/// The folder is **joined** onto `root`, never canonicalized: [`relative_path_of`]
/// strips `root` off every entry below, and a canonical `\\?\`-prefixed root on
/// Windows would fail that strip for every single file — the popup would come
/// back empty. A name that does not resolve falls back to the whole workspace,
/// so the popup always lists something.
fn listing_root(root: &Path, under: Option<&str>) -> PathBuf {
    under
        .map(str::trim)
        .filter(|relative| !relative.is_empty())
        .and_then(|relative| crate::workspace::normalize_sub_workspace(relative).ok())
        .map(|relative| root.join(relative))
        .filter(|dir| dir.is_dir())
        .unwrap_or_else(|| root.to_path_buf())
}

/// List the workspace's files for the `@` mention popup.
///
/// `under` narrows the listing to one folder — the `#` sub-workspace a
/// conversation is pinned to, which is all that conversation may attach. The
/// paths stay **workspace-relative** either way (`project/src/App.tsx`), so a
/// mention resolves exactly like one picked from the whole workspace: the
/// reader, the PDF/document converters and the plain-file fallback all take a
/// workspace-relative path.
///
/// Hidden files and everything `.gitignore` excludes are skipped, as are the
/// directories in [`SKIP_DIRS`]. Sorted by path so the popup order is stable.
pub(crate) async fn list_workspace_files(
    state: State<'_, AppState>,
    under: Option<String>,
) -> Result<Vec<WorkspaceFileEntry>, String> {
    let root = workspace_root(&state)?;
    if !root.is_dir() {
        return Err(format!("workspace is not a directory: {}", root.display()));
    }
    let walk_root = listing_root(&root, under.as_deref());

    let mut builder = WalkBuilder::new(&walk_root);
    builder
        .hidden(true)
        .follow_links(false)
        .filter_entry(|entry| {
            entry.depth() == 0 || !is_skipped_dir(&entry.file_name().to_string_lossy())
        });

    let mut files = Vec::new();
    for result in builder.build() {
        let entry = match result {
            Ok(entry) => entry,
            // Unreadable directories are not a reason to fail the popup.
            Err(_) => continue,
        };
        if !entry.file_type().map(|ft| ft.is_file()).unwrap_or(false) {
            continue;
        }
        let Some(path) = relative_path_of(&root, entry.path()) else {
            continue;
        };
        let name = file_name_of(entry.path());
        let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
        files.push(WorkspaceFileEntry {
            ext: extension_of_name(&name),
            path,
            name,
            size,
        });
        if files.len() >= MAX_LISTED_FILES {
            break;
        }
    }

    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// One folder the composer's `#` popup can offer as a sub-workspace.
#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceDirEntry {
    /// Workspace-relative path with `/` separators.
    pub path: String,
    /// Folder name (basename), the part the popup filters on.
    pub name: String,
}

/// Cap on the `#` popup's folder list — the same reasoning as the file list: a
/// tree larger than this is not navigable in a keyboard popup.
const MAX_LISTED_DIRS: usize = 4_000;

/// List the workspace's folders for the `#` sub-workspace popup.
///
/// The same filters as the file list (`hidden`, `.gitignore`, [`SKIP_DIRS`]),
/// so `.data`, `target` and `node_modules` are never offered as a sub-workspace.
pub(crate) async fn list_workspace_dirs(
    state: State<'_, AppState>,
) -> Result<Vec<WorkspaceDirEntry>, String> {
    let root = workspace_root(&state)?;
    if !root.is_dir() {
        return Err(format!("workspace is not a directory: {}", root.display()));
    }

    let mut builder = WalkBuilder::new(&root);
    builder
        .hidden(true)
        .follow_links(false)
        .filter_entry(|entry| {
            entry.depth() == 0 || !is_skipped_dir(&entry.file_name().to_string_lossy())
        });

    let mut dirs = Vec::new();
    for result in builder.build() {
        let entry = match result {
            Ok(entry) => entry,
            Err(_) => continue,
        };
        if entry.depth() == 0 {
            continue;
        }
        if !entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false) {
            continue;
        }
        let Some(path) = relative_path_of(&root, entry.path()) else {
            continue;
        };
        dirs.push(WorkspaceDirEntry {
            name: file_name_of(entry.path()),
            path,
        });
        if dirs.len() >= MAX_LISTED_DIRS {
            break;
        }
    }

    dirs.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(dirs)
}

/// Create (when missing) the folder the composer's `#` popup named as a
/// sub-workspace, and return its normalized workspace-relative path.
///
/// The name is the user's own typing, so it goes through
/// [`crate::workspace::resolve_sub_workspace`]: plain components only, inside
/// the workspace, and never the app's `.data`. Nested names (`workspace/app`)
/// create every missing level.
pub(crate) async fn create_workspace_folder(
    state: State<'_, AppState>,
    path: String,
) -> Result<String, String> {
    let root = workspace_root(&state)?;
    let normalized = crate::workspace::normalize_sub_workspace(&path)?;
    crate::workspace::resolve_sub_workspace(&root, &normalized, true)?;
    Ok(normalized)
}

/// Read a text file, optionally sliced to a 1-based line range.
pub(crate) async fn read_workspace_file_range(
    state: State<'_, AppState>,
    path: String,
    start_line: Option<u64>,
    end_line: Option<u64>,
) -> Result<WorkspaceFileRange, String> {
    let root = workspace_root(&state)?;
    let file = resolve_in_workspace(&root, &path)?;
    let meta = std::fs::metadata(&file).map_err(|e| format!("{path}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("not a file: {path}"));
    }
    if meta.len() > MAX_TEXT_BYTES {
        return Err(format!(
            "{path} is too large to attach ({} bytes, limit {MAX_TEXT_BYTES})",
            meta.len()
        ));
    }

    let bytes = std::fs::read(&file).map_err(|e| format!("{path}: {e}"))?;
    let text = String::from_utf8_lossy(&bytes);
    slice_lines(&text, start_line, end_line).map_err(|e| format!("{path}: {e}"))
}

/// Read an image/binary file as a base64 payload (the UI builds the `data:`
/// URL from the MIME type it derived from the extension).
pub(crate) async fn read_workspace_file_bytes(
    state: State<'_, AppState>,
    path: String,
) -> Result<String, String> {
    let root = workspace_root(&state)?;
    let file = resolve_in_workspace(&root, &path)?;
    let meta = std::fs::metadata(&file).map_err(|e| format!("{path}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("not a file: {path}"));
    }
    if meta.len() > MAX_BINARY_BYTES {
        return Err(format!(
            "{path} is too large to attach ({} bytes, limit {MAX_BINARY_BYTES})",
            meta.len()
        ));
    }

    let bytes = std::fs::read(&file).map_err(|e| format!("{path}: {e}"))?;
    Ok(STANDARD.encode(bytes))
}

/// Largest image a reply may embed (8 MiB before base64).
///
/// Tighter than the mention cap on purpose: a mention is a file the user chose
/// to attach, while a markdown image is fetched on every render of a streamed
/// reply, and a multi-megabyte payload would stall the webview.
const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;

/// The MIME type of one image extension, or `None` when it is not a renderable
/// image.
///
/// A display whitelist: every entry paints inside an `<img>` without executing
/// anything (an SVG in an image context is inert), and anything else stays
/// prose.
fn image_mime(ext: &str) -> Option<&'static str> {
    match ext.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        "svg" => Some("image/svg+xml"),
        "ico" => Some("image/x-icon"),
        "avif" => Some("image/avif"),
        _ => None,
    }
}

/// Read one workspace image as a complete `data:` URL, for a local `![](path)`
/// in a reply.
///
/// A model writes the path, so it is untrusted: it goes through the same
/// sandbox every other workspace read uses (`crate::tools::paths` — absolute,
/// `..`-climbing and either-separator spellings included), and refuses
/// anything that is not an image or is too large. The webview has no
/// filesystem access of its own, so this command is the only thing between a
/// path in a reply and a rendered picture.
pub(crate) async fn read_workspace_image(
    state: State<'_, AppState>,
    path: String,
) -> Result<String, String> {
    let root = workspace_root(&state)?;
    let relative = crate::tools::paths::normalize_input_path(&path);
    if relative.trim().is_empty() {
        return Err("the image names no file".to_string());
    }
    let resolved = crate::tools::paths::resolve_safe_path(&root, &relative)?;
    if !resolved.exists() {
        return Err(format!("{relative} is not in the workspace"));
    }
    let mime = image_mime(
        resolved
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default(),
    )
    .ok_or_else(|| format!("{relative} is not an image type that renders here"))?;
    let meta = std::fs::metadata(&resolved).map_err(|e| format!("{relative}: {e}"))?;
    if meta.len() > MAX_IMAGE_BYTES {
        return Err(format!(
            "{relative} is too large to embed ({} bytes, limit {MAX_IMAGE_BYTES})",
            meta.len()
        ));
    }
    let bytes = std::fs::read(&resolved).map_err(|e| format!("{relative}: {e}"))?;
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

// ─── Pasted / dropped files ──────────────────────────────────────────────────

/// Workspace-relative folder that receives composer pastes.
///
/// It is the app's own scratch area ([`crate::workspace::tmp_root`]) rather than
/// a top-level `tmp/`, so nothing appears among the user's tracked files.
/// [`resolve_in_workspace`] opens exactly this subdirectory of `.data` and
/// nothing else, and a file in it is addressed by the short `@@<name>` mention
/// (`fileMention.ts` / `composerFiles.ts`) instead of the full path.
const COMPOSER_TMP_REL: &str = ".data/tmp";

/// Absolute folder that receives files pasted (`Ctrl+V`) or dropped onto the
/// composer.
pub(crate) fn composer_tmp_root(workspace: &Path) -> PathBuf {
    crate::workspace::tmp_root(workspace)
}

/// A pasted file travels through the mention pipeline, so it is capped like any
/// other binary mention (24 MiB before base64).
const MAX_PASTE_BYTES: u64 = MAX_BINARY_BYTES;

/// base64 inflates by 4/3; checked before decoding so a bogus payload never
/// reaches the decoder.
const MAX_PASTE_BASE64_LEN: usize = (MAX_BINARY_BYTES as usize) / 3 * 4 + 8;

/// Longest file stem kept from a paste.
const MAX_PASTE_STEM_LEN: usize = 80;

/// Longest extension kept from a paste (`tar.gz` is `gz`; this is generous).
const MAX_PASTE_EXT_LEN: usize = 12;

/// Anything sitting directly in `.data/tmp` for a day was never used: a paste is
/// kept alive by the mention inside a message, not by the folder.
const TMP_TTL_SECS: u64 = 24 * 60 * 60;

/// Most files accepted from one drop (dragging a folder names thousands).
const MAX_IMPORTED_PATHS: usize = 20;

/// Split a file name into (stem, extension) on the last dot, ignoring a leading
/// dot (`.env` has no extension) and an over-long tail.
fn split_paste_name(name: &str) -> (String, String) {
    match name.rsplit_once('.') {
        Some((stem, ext))
            if !stem.is_empty()
                && !ext.is_empty()
                && ext.len() <= MAX_PASTE_EXT_LEN
                && ext.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            (stem.to_string(), ext.to_ascii_lowercase())
        }
        _ => (name.to_string(), String::new()),
    }
}

/// Replace everything the mention grammar (or Windows) cannot carry with `-`.
fn squish_name_part(value: &str) -> String {
    let mut out = String::new();
    let mut pending_dash = false;
    for c in value.chars() {
        // Letters/digits only, which keeps CJK names readable; `-`/`_` are the
        // two safe separators. Everything else (` `, `#`, `@`, `<`, `>`, `%`,
        // control chars, path separators) collapses into a single dash.
        if c.is_alphanumeric() || matches!(c, '-' | '_') {
            out.push(c);
            pending_dash = false;
        } else if !pending_dash && !out.is_empty() {
            out.push('-');
            pending_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

/// Build the stored name for a pasted file: `<stem>.<ext>`.
///
/// The name must survive the mention grammar, which ends a token at whitespace,
/// `#`, `@`, `<` or `>`, so it is rebuilt from a whitelist instead of being
/// escaped. There is no timestamp: the file is addressed as `@@<name>`, and a
/// stamp would be noise in every message that references it.
/// [`next_free_paste_name`] keeps two pastes of the same screenshot apart.
pub(crate) fn sanitize_tmp_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let (raw_stem, ext) = split_paste_name(base);
    let mut stem = squish_name_part(&raw_stem);
    if stem.is_empty() {
        stem = "file".to_string();
    }
    if stem.chars().count() > MAX_PASTE_STEM_LEN {
        stem = stem.chars().take(MAX_PASTE_STEM_LEN).collect();
    }
    let stem = stem.trim_matches('-');
    if ext.is_empty() {
        stem.to_string()
    } else {
        format!("{stem}.{ext}")
    }
}

/// First free name in `dir`: the name itself, else `-2`, `-3`… before the dot.
fn next_free_paste_name(dir: &Path, file_name: &str) -> String {
    if !dir.join(file_name).exists() {
        return file_name.to_string();
    }
    let (stem, ext) = split_paste_name(file_name);
    for n in 2..=99u32 {
        let candidate = if ext.is_empty() {
            format!("{stem}-{n}")
        } else {
            format!("{stem}-{n}.{ext}")
        };
        if !dir.join(&candidate).exists() {
            return candidate;
        }
    }
    // 99 pastes inside one second: overwrite the last slot instead of failing.
    file_name.to_string()
}

/// Write `bytes` as `.data/tmp/<file_name>` and return the workspace-relative
/// path.
fn write_composer_paste(
    workspace: &Path,
    file_name: &str,
    bytes: &[u8],
) -> Result<String, String> {
    let root = composer_tmp_root(workspace);
    std::fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
    let file_name = next_free_paste_name(&root, file_name);
    let relative = format!("{COMPOSER_TMP_REL}/{file_name}");
    // The name was rebuilt from a whitelist and carries no separator, but the
    // write still goes through the workspace sandbox every other write uses.
    let target = crate::tools::paths::resolve_safe_path(workspace, &relative)?;
    std::fs::write(&target, bytes).map_err(|e| format!("{relative}: {e}"))?;
    Ok(relative)
}

/// Drop files that have sat directly in `.data/tmp` for [`TMP_TTL_SECS`].
///
/// Best effort: a locked or vanished file is skipped, never an error — this runs
/// on the way into an unrelated paste.
///
/// Everything directly inside `.data/tmp` is scratch by contract (that is what
/// `@@<name>` addresses), so a day-old file there was never used. Only *files*
/// are considered: the sub-agent exchange area
/// ([`crate::agents::exchange`], under `agents/`) and the PDF conversion cache
/// ([`crate::pdf_mentions`]) are directories, and a directory is never touched.
fn sweep_composer_tmp(workspace: &Path) {
    let root = composer_tmp_root(workspace);
    let Ok(entries) = std::fs::read_dir(&root) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let age = meta
            .modified()
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .map(|elapsed| elapsed.as_secs())
            .unwrap_or(0);
        if age > TMP_TTL_SECS {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Workspace-relative path of a dropped file that can be mentioned *in place*.
///
/// Dropping a file that already lives in the workspace must not duplicate it
/// into `.data/tmp` (and must not put a project file on the paste expiry clock),
/// so it is referenced where it is. Two cases still have to be copied: `.data`
/// outside `tmp/` (the composer cannot read it back) and a path the mention
/// grammar cannot carry (whitespace, `#`, `@`, `<`, `>` — the token would end in
/// the middle of the name).
fn mentionable_workspace_path(workspace: &Path, path: &Path) -> Option<String> {
    let root = std::fs::canonicalize(workspace).ok()?;
    let target = std::fs::canonicalize(path).ok()?;
    if !target.is_file() {
        return None;
    }
    let relative = target.strip_prefix(&root).ok()?;
    let text = relative
        .components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    if text.is_empty() {
        return None;
    }
    // `.data` is mention-readable only under `tmp/` (see `resolve_in_workspace`).
    if text.starts_with(".data/") && !text.starts_with(".data/tmp/") {
        return None;
    }
    // The mention grammar ends a token at these characters; such a path is
    // copied instead, which rebuilds the name from a whitelist.
    if text.chars().any(|c| {
        c.is_whitespace() || matches!(c, '#' | '@' | '<' | '>' | '`' | '|' | '"' | '\'')
    }) {
        return None;
    }
    Some(text)
}

/// Decode a clipboard payload into bytes, tolerating the `data:<mime>;base64,`
/// prefix the webview's `FileReader` may leave on it.
pub(crate) fn decode_paste(payload: &str) -> Result<Vec<u8>, String> {
    let payload = payload.trim();
    let payload = match payload.find(";base64,") {
        Some(index) => &payload[index + ";base64,".len()..],
        None => payload,
    };
    if payload.len() > MAX_PASTE_BASE64_LEN {
        return Err(format!(
            "file is too large to attach ({} characters of base64, limit {MAX_PASTE_BASE64_LEN})",
            payload.len()
        ));
    }
    let bytes = STANDARD
        .decode(payload)
        .map_err(|e| format!("pasted data is not valid base64: {e}"))?;
    if bytes.is_empty() {
        return Err("the pasted file is empty".to_string());
    }
    if bytes.len() as u64 > MAX_PASTE_BYTES {
        return Err(format!(
            "file is too large to attach ({} bytes, limit {MAX_PASTE_BYTES})",
            bytes.len()
        ));
    }
    Ok(bytes)
}

/// Store the bytes of one file pasted into the composer (`Ctrl+V`).
///
/// Returns the workspace-relative path (`.data/tmp/<name>`), which the composer
/// inserts as an `@@<name>` mention — so the file is attached by the normal
/// pipeline when the turn is sent, exactly like a workspace file that was
/// already there.
pub(crate) async fn save_pasted_file(
    state: State<'_, AppState>,
    name: String,
    data_base64: String,
) -> Result<String, String> {
    let root = workspace_root(&state)?;
    let bytes = decode_paste(&data_base64)?;
    let file_name = sanitize_tmp_name(&name);
    sweep_composer_tmp(&root);
    write_composer_paste(&root, &file_name, &bytes)
}

/// What [`import_workspace_paths`] managed to copy out of one drop.
#[derive(Debug, Clone, Serialize)]
pub struct ImportedPaths {
    /// Workspace-relative paths to attach: a dropped file that already lives in
    /// the workspace is referenced where it is, everything else arrives as a
    /// copy under `.data/tmp/`.
    pub imported: Vec<String>,
    /// One line per refused path (folder, oversized, unreadable).
    pub problems: Vec<String>,
}

/// Attach files dropped onto the composer.
///
/// The native drag-drop event hands over real filesystem paths, so the bytes
/// never travel through the webview. A file from inside the workspace is
/// mentioned in place (see [`mentionable_workspace_path`]); anything else —
/// desktop, another drive, `.data` outside `tmp/` — is copied into
/// `<workspace>/.data/tmp/` exactly like a clipboard paste, so the turn reads a
/// stable workspace path. A path that is a folder, unreadable or oversized is
/// reported without discarding the rest; the caller attaches what arrived and
/// shows the leftovers as a warning.
pub(crate) async fn import_workspace_paths(
    state: State<'_, AppState>,
    paths: Vec<String>,
) -> Result<ImportedPaths, String> {
    let root = workspace_root(&state)?;
    if paths.is_empty() {
        return Ok(ImportedPaths {
            imported: Vec::new(),
            problems: Vec::new(),
        });
    }
    sweep_composer_tmp(&root);
    let mut imported = Vec::new();
    let mut problems: Vec<String> = Vec::new();

    for path in paths.iter().take(MAX_IMPORTED_PATHS) {
        let source = PathBuf::from(path);
        // Referenced where it is: copying would duplicate a project file and
        // put it on the paste expiry clock.
        if let Some(relative) = mentionable_workspace_path(&root, &source) {
            imported.push(relative);
            continue;
        }
        let meta = match std::fs::metadata(&source) {
            Ok(meta) if meta.is_file() => meta,
            Ok(_) => {
                problems.push(format!("{path}: not a file"));
                continue;
            }
            Err(e) => {
                problems.push(format!("{path}: {e}"));
                continue;
            }
        };
        if meta.len() > MAX_PASTE_BYTES {
            problems.push(format!(
                "{path}: too large to attach ({} bytes, limit {MAX_PASTE_BYTES})",
                meta.len()
            ));
            continue;
        }
        let bytes = match std::fs::read(&source) {
            Ok(bytes) => bytes,
            Err(e) => {
                problems.push(format!("{path}: {e}"));
                continue;
            }
        };
        let file_name = sanitize_tmp_name(&file_name_of(&source));
        match write_composer_paste(&root, &file_name, &bytes) {
            Ok(relative) => imported.push(relative),
            Err(e) => problems.push(e),
        }
    }

    if imported.is_empty() && problems.is_empty() {
        problems.push("no files to import".to_string());
    }
    Ok(ImportedPaths { imported, problems })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    fn range(text: &str, start: Option<u64>, end: Option<u64>) -> WorkspaceFileRange {
        slice_lines(text, start, end).expect("range should be valid")
    }

    #[test]
    fn slices_a_line_range() {
        let text = "a\nb\nc\nd\ne\n";
        let got = range(text, Some(2), Some(4));
        assert_eq!(got.text, "b\nc\nd");
        assert_eq!((got.start_line, got.end_line, got.total_lines), (2, 4, 5));
        assert!(!got.truncated);
    }

    #[test]
    fn single_line_and_open_end() {
        assert_eq!(range("a\nb\nc", Some(2), Some(2)).text, "b");
        let to_eof = range("a\nb\nc", Some(2), None);
        assert_eq!(to_eof.text, "b\nc");
        assert_eq!(to_eof.end_line, 3);
    }

    #[test]
    fn clamps_a_range_past_the_end() {
        let got = range("a\nb\nc", Some(2), Some(99));
        assert_eq!((got.start_line, got.end_line), (2, 3));
        assert!(got.truncated);
    }

    #[test]
    fn rejects_a_start_past_the_end() {
        assert!(slice_lines("a\nb", Some(5), None).is_err());
    }

    #[test]
    fn only_image_extensions_render() {
        for (ext, mime) in [
            ("png", Some("image/png")),
            ("jpg", Some("image/jpeg")),
            ("jpeg", Some("image/jpeg")),
            ("gif", Some("image/gif")),
            ("webp", Some("image/webp")),
            ("bmp", Some("image/bmp")),
            ("svg", Some("image/svg+xml")),
            ("ico", Some("image/x-icon")),
            ("avif", Some("image/avif")),
            ("PNG", Some("image/png")),
            ("exe", None),
            ("txt", None),
            ("", None),
        ] {
            assert_eq!(image_mime(ext), mime, "{ext} should {mime:?}");
        }
    }

    #[test]
    fn rejects_paths_outside_the_workspace() {
        let root = std::env::current_dir().expect("cwd");
        assert!(resolve_in_workspace(&root, "../outside.txt").is_err());
        assert!(resolve_in_workspace(&root, "/etc/passwd").is_err());
        assert!(resolve_in_workspace(&root, ".data/chat.db").is_err());
        // Only `.data/tmp` is opened; the rest of the state folder stays shut,
        // and the comparison is component-wise, so a lookalike sibling is out.
        assert!(resolve_in_workspace(&root, ".data/skills/demo/skill.md").is_err());
        assert!(resolve_in_workspace(&root, ".data/tmpx/a.png").is_err());
        assert!(resolve_in_workspace(&root, ".data").is_err());
        assert!(resolve_in_workspace(&root, "").is_err());
        // A file that really is inside the crate root still resolves.
        assert!(resolve_in_workspace(&root, "Cargo.toml").is_ok());
    }

    #[test]
    fn paste_names_survive_the_mention_grammar() {
        // The token ends at whitespace, `#`, `@`, `<` and `>`, so none of them
        // may reach the stored name.
        let name = sanitize_tmp_name("my screenshot #2 (final).png");
        assert_eq!(name, "my-screenshot-2-final.png");
        assert!(!name.contains([' ', '#', '@', '<', '>']));

        // CJK names stay readable, a missing extension stays missing, and a
        // name without letters still gets a usable stem.
        assert_eq!(sanitize_tmp_name("会议记录.md"), "会议记录.md");
        // Only the last segment is an extension; a dot inside the stem is
        // collapsed like any other separator, so the stored name has one
        // unambiguous extension.
        assert_eq!(sanitize_tmp_name("archive.tar.gz"), "archive-tar.gz");
        assert_eq!(sanitize_tmp_name("noext"), "noext");
        assert_eq!(sanitize_tmp_name("  ???  "), "file");
        // Only the basename is used: a pasted name can never carry a directory.
        assert_eq!(sanitize_tmp_name("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_tmp_name("C:\\Windows\\x.txt"), "x.txt");
    }

    #[test]
    fn paste_names_are_length_capped() {
        let long = "a".repeat(300);
        let name = sanitize_tmp_name(&format!("{long}.png"));
        let (stem, ext) = split_paste_name(&name);
        assert_eq!(ext, "png");
        assert!(stem.chars().count() <= MAX_PASTE_STEM_LEN);
    }

    #[test]
    fn decodes_a_clipboard_payload_and_refuses_junk() {
        let encoded = STANDARD.encode(b"hello");
        assert_eq!(decode_paste(&encoded).unwrap(), b"hello");
        // A `data:` URL prefix is tolerated.
        assert_eq!(
            decode_paste(&format!("data:image/png;base64,{encoded}")).unwrap(),
            b"hello"
        );
        assert!(decode_paste("").is_err());
        assert!(decode_paste("not base64 !!").is_err());
        assert!(decode_paste(&"A".repeat(MAX_PASTE_BASE64_LEN + 4)).is_err());
    }

    #[test]
    fn a_sub_workspace_walk_root_is_spelled_like_the_workspace_root() {
        let root = std::env::temp_dir().join(format!("sub-walk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let nested = root.join("project").join("src");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("App.tsx"), "x").unwrap();

        // The `@` list of a pinned conversation walks the folder itself, and
        // every entry still carries a workspace-relative path.
        let walk_root = listing_root(&root, Some("project"));
        assert_eq!(walk_root, root.join("project"));
        assert_eq!(
            relative_path_of(&root, &walk_root.join("src").join("App.tsx")).as_deref(),
            Some("project/src/App.tsx")
        );
        // A name that is not a folder, and no name at all, stay on the workspace.
        assert_eq!(listing_root(&root, Some("nope")), root);
        assert_eq!(listing_root(&root, Some("  ")), root);
        assert_eq!(listing_root(&root, None), root);
        // `.data` is never offered as a sub-workspace.
        std::fs::create_dir_all(root.join(".data").join("tmp")).unwrap();
        assert_eq!(listing_root(&root, Some(".data")), root);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn writes_a_paste_into_tmp_and_never_overwrites() {
        let workspace =
            std::env::temp_dir().join(format!("pasted-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&workspace);
        std::fs::create_dir_all(&workspace).unwrap();

        let first = write_composer_paste(&workspace, "shot.png", b"one").unwrap();
        assert_eq!(first, ".data/tmp/shot.png");
        assert_eq!(
            std::fs::read(workspace.join(&first)).unwrap(),
            b"one".to_vec()
        );

        let second = write_composer_paste(&workspace, "shot.png", b"two").unwrap();
        assert_eq!(second, ".data/tmp/shot-2.png");

        // The written path is readable through the `@@` pipeline: `.data/tmp` is
        // the single subdirectory of `.data` the composer may touch, while the
        // state next to it stays unreachable.
        assert!(resolve_in_workspace(&workspace, &first).is_ok());
        assert!(resolve_in_workspace(&workspace, ".data/tmp/shot.png").is_ok());
        std::fs::write(workspace.join(".data/chat.db"), b"db").unwrap();
        assert!(resolve_in_workspace(&workspace, ".data/chat.db").is_err());

        let _ = std::fs::remove_dir_all(&workspace);
    }

    #[test]
    fn sweep_drops_stale_files_and_keeps_directories() {
        let workspace =
            std::env::temp_dir().join(format!("swept-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&workspace);
        let root = composer_tmp_root(&workspace);
        std::fs::create_dir_all(root.join("pdf")).unwrap();
        std::fs::write(root.join("stale.json"), b"old").unwrap();
        std::fs::write(root.join("fresh.json"), b"new").unwrap();
        std::fs::write(root.join("pdf/cached.md"), b"cache").unwrap();

        // Age the file the sweep is supposed to drop, and the cached conversion
        // next to it: `.data/tmp` is shared with the PDF cache, which lives in a
        // directory and must survive no matter how old it is.
        let stale_at = SystemTime::now() - Duration::from_secs(TMP_TTL_SECS + 60);
        for path in ["stale.json", "pdf/cached.md"] {
            let file = std::fs::File::options()
                .write(true)
                .open(root.join(path))
                .unwrap();
            file.set_modified(stale_at).unwrap();
        }

        sweep_composer_tmp(&workspace);

        assert!(!root.join("stale.json").exists());
        assert!(root.join("fresh.json").exists());
        assert!(root.join("pdf/cached.md").exists());

        let _ = std::fs::remove_dir_all(&workspace);
    }

    #[test]
    fn a_dropped_workspace_file_is_referenced_in_place() {
        let workspace =
            std::env::temp_dir().join(format!("dropped-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&workspace);
        std::fs::create_dir_all(workspace.join("src")).unwrap();
        std::fs::create_dir_all(workspace.join(".data/skills/demo")).unwrap();
        std::fs::create_dir_all(workspace.join(".data/tmp")).unwrap();
        std::fs::write(workspace.join("src/main.rs"), b"fn main() {}").unwrap();
        std::fs::write(workspace.join("my notes.md"), b"# notes").unwrap();
        std::fs::write(workspace.join(".data/skills/demo/skill.md"), b"# skill").unwrap();
        std::fs::write(workspace.join(".data/tmp/shot.png"), b"shot").unwrap();

        // Already part of the workspace: no copy, no expiry clock.
        assert_eq!(
            mentionable_workspace_path(&workspace, &workspace.join("src/main.rs")),
            Some("src/main.rs".to_string())
        );
        assert_eq!(
            mentionable_workspace_path(&workspace, &workspace.join(".data/tmp/shot.png")),
            Some(".data/tmp/shot.png".to_string())
        );
        // The mention grammar would end the token at the space, so this one is
        // copied instead — the copy rebuilds the name from a whitelist.
        assert_eq!(
            mentionable_workspace_path(&workspace, &workspace.join("my notes.md")),
            None
        );
        // `.data` outside `tmp/` is not mention-readable.
        assert_eq!(
            mentionable_workspace_path(&workspace, &workspace.join(".data/skills/demo/skill.md")),
            None
        );
        // Outside the workspace entirely.
        assert_eq!(
            mentionable_workspace_path(&workspace, Path::new("Cargo.toml")),
            None
        );

        let _ = std::fs::remove_dir_all(&workspace);
    }
}
