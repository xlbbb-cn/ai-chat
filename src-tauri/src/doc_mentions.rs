//! Office `@` mentions: one range of a workspace document → Markdown for the
//! composer.
//!
//! A `.docx` is a zip of XML, and sending the container itself needs a model
//! with `supports_files` while the prompt would still be unreadable to most of
//! them. So `@report.docx` takes the PDF road (`pdf_mentions.rs`): the text is
//! lifted out here, cached as Markdown under `<workspace>/.data/tmp/doc/`, and
//! inlined into the request as a *text* attachment — the same path `@notes.md`
//! takes, so every model can discuss it, no capability involved.
//!
//! Four containers are understood in-process, each with the unit `#N` counts:
//!
//! | format  | zip members                                        | unit      |
//! |---------|----------------------------------------------------|-----------|
//! | `.docx` | `word/document.xml`                                | paragraph |
//! | `.odt`  | `content.xml`                                      | paragraph |
//! | `.pptx` | `ppt/presentation.xml` → `ppt/slides/slideN.xml`   | slide     |
//! | `.xlsx` | `xl/workbook.xml` → `xl/worksheets/sheetN.xml`     | sheet     |
//!
//! Everything else (`doc`/`xls`/`ppt` OLE, `epub`, `rtf`) keeps the hand-off the
//! composer already has: the path travels and the assistant parses the file
//! itself. Claiming a format this module cannot read would be worse than saying
//! so.
//!
//! That list is not fixed. The built-in table ([`BUILTINS`]) is a registry, not
//! a `match`, and a plugin that declares `converters` in its `plugin.json`
//! ([`crate::plugins::PluginConverter`]) adds an extension the same way — the
//! only step that moves is the lifting, which goes over the plugin bus instead
//! of calling a function here. Everything around it (range planning, cache file,
//! prompt budget, progress channel, the hand-off for what nobody can read)
//! never names a format, which is why one pipeline serves both sources.
//!
//! The XML reader below is a *scanner*, not a parser. These containers are
//! written by Office, not by hand: they are well-formed, namespace-prefixed and
//! machine-generated, and all we need is "which text runs are visible" plus a
//! handful of attributes (`r:id`, `t`, `r`). A scanner answers that in one pass
//! with no dependency and no entity/namespace machinery we would not use; the
//! entities that do appear (`&amp;`, numeric references) are decoded by
//! [`decode_entities`].

use std::borrow::Cow;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager};
use zip::ZipArchive;

use crate::mention_cache::{read_cached, source_stamp, write_cached, CachedMention};
use crate::pdf_mentions::{
    file_stem, fnv1a, prune_cache, sanitize_stem, slash_path, MAX_MARKDOWN_CHARS,
};
use crate::util::truncate_chars;
use crate::workspace;
use crate::workspace_files::resolve_in_workspace;
use crate::AppState;

/// Largest container a mention may convert (48 MiB) — the ceiling the PDF road
/// uses too: a bigger file is a deliberate whole-report case.
const MAX_DOC_BYTES: u64 = 48 * 1024 * 1024;

/// Rows and columns kept from one worksheet. A database export can hold a
/// million rows, and the Markdown is built in memory before the prompt budget
/// can cut it.
const MAX_SHEET_ROWS: usize = 2_000;
const MAX_SHEET_COLS: usize = 100;

/// Ceiling on the text one plugin converter may return. A parser that runs away
/// (or a mistake that returns a whole database) must not become the prompt; the
/// per-mention character budget below cuts further, this one stops the string
/// from being built at all.
const MAX_PLUGIN_TEXT: usize = 4 * 1024 * 1024;

/// Bumped whenever the extraction changes what the Markdown says: the cache key
/// carries it, so a shipped fix never serves an old conversion (the PDF road
/// does the same through `pdf2md_rs::VERSION`).
const CONVERTER_VERSION: u32 = 1;

/// A converter compiled into this build.
struct Builtin {
    /// Extension (lowercase, no dot) the converter answers to.
    extension: &'static str,
    /// What `#N` counts there.
    unit: &'static str,
    /// Lift the text out of the container bytes.
    extract: fn(&[u8]) -> Result<Extracted, String>,
}

/// The built-in converters.
///
/// `doc`/`xls`/`ppt` (OLE), `epub` and `rtf` are absent on purpose: for those
/// the composer keeps the hand-off — *unless* a parser plugin declared the
/// extension in its `plugin.json` ([`crate::plugins::PluginConverter`]). Then
/// the same pipeline runs and only the lifting step moves over the plugin bus.
static BUILTINS: &[Builtin] = &[
    Builtin { extension: "docx", unit: "paragraph", extract: docx_extract },
    Builtin { extension: "odt", unit: "paragraph", extract: odt_extract },
    Builtin { extension: "pptx", unit: "slide", extract: pptx_extract },
    Builtin { extension: "xlsx", unit: "sheet", extract: xlsx_extract },
];

/// Where a mention's text comes from.
enum ConverterSource {
    /// Lifted in this process, from the container bytes.
    Builtin(fn(&[u8]) -> Result<Extracted, String>),
    /// Lifted by a plugin that declared the extension.
    Plugin {
        plugin: String,
        tool: String,
        /// Unit separator for the text the plugin returns.
        split: String,
        /// The plugin's declared version — part of the cache key, because a
        /// plugin is fixed without the app being rebuilt.
        version: String,
    },
}

/// A converter resolved for one mention.
struct Converter {
    /// Extension it was resolved for, lowercase.
    extension: String,
    /// What `#N` counts: the built-in word, or the plugin's own.
    unit: String,
    source: ConverterSource,
}

impl Converter {
    /// Identity for the cache key.
    ///
    /// A built-in is versioned by [`CONVERTER_VERSION`], a plugin by the version
    /// in its manifest. Without the plugin version, a fixed converter would keep
    /// serving the Markdown it produced before the fix — the cache cannot tell
    /// that the code behind an extension changed.
    fn cache_identity(&self) -> String {
        match &self.source {
            ConverterSource::Builtin(_) => {
                format!("builtin:{}:{CONVERTER_VERSION}", self.extension)
            }
            ConverterSource::Plugin { plugin, tool, version, .. } => {
                format!("plugin:{plugin}:{tool}:{version}")
            }
        }
    }
}

/// The converter for a workspace-relative path.
///
/// A built-in always wins over a plugin claiming the same extension. That is
/// not about trust — a plugin may well read `.docx` better than this module
/// does — but about a stable answer: `@report.docx` must not mean one thing on
/// a machine where a plugin happens to be installed and another where it is
/// not. A plugin fills the formats this build cannot read.
fn resolve(workspace_dir: &Path, relative: &str, plugins_enabled: bool) -> Option<Converter> {
    let (_, extension) = relative.rsplit_once('.')?;
    let extension = extension.to_ascii_lowercase();
    if let Some(builtin) = BUILTINS.iter().find(|builtin| builtin.extension == extension) {
        return Some(Converter {
            extension,
            unit: builtin.unit.to_string(),
            source: ConverterSource::Builtin(builtin.extract),
        });
    }
    if !plugins_enabled {
        return None;
    }
    let registry = crate::plugins::load_plugins(workspace_dir);
    let (plugin, converter) = registry.converter(&extension)?;
    let unit = match converter.unit.trim() {
        // Lowercased like the listing does: the composer maps the word to a
        // translated label, and a manifest that says `Paragraph` must land on
        // that map — the listing promised the composer it would.
        "" => "part".to_string(),
        word => word.to_ascii_lowercase(),
    };
    Some(Converter {
        extension,
        unit,
        source: ConverterSource::Plugin {
            plugin: plugin.manifest.id.clone(),
            tool: converter.tool.clone(),
            split: converter.split.clone(),
            version: plugin.manifest.version.clone(),
        },
    })
}

/// One extension the composer may offer as a convertible `@file` mention.
#[derive(Debug, Clone, Serialize)]
pub struct ConvertibleExtension {
    /// Extension, lowercase, no dot.
    pub extension: String,
    /// What `#N` counts in the text this converter returns: a built-in word
    /// (`paragraph`, `slide`, `sheet`) or whatever a parser plugin declared.
    pub unit: String,
}

/// Extensions the composer may offer as a convertible mention, with their unit:
/// the built-ins plus every enabled plugin converter.
///
/// The unit travels with the extension because the composer words its progress
/// line from it: over a `.pptx` it has to say "slide", and over a plugin format
/// it has to say whatever that plugin counts — the composer cannot derive that
/// from an extension it has never heard of.
pub(crate) fn convertible_extensions(
    workspace_dir: &Path,
    plugins_enabled: bool,
) -> Vec<ConvertibleExtension> {
    let mut extensions: Vec<ConvertibleExtension> = BUILTINS
        .iter()
        .map(|builtin| ConvertibleExtension {
            extension: builtin.extension.to_string(),
            unit: builtin.unit.to_string(),
        })
        .collect();
    if plugins_enabled {
        for plugin in crate::plugins::load_plugins(workspace_dir).enabled() {
            for converter in &plugin.manifest.converters {
                // `.rtf` and `RTF` both mean `rtf` (see `PluginRegistry::converter`).
                let extension = converter
                    .extension
                    .trim()
                    .trim_start_matches('.')
                    .to_ascii_lowercase();
                if extension.is_empty()
                    || extensions.iter().any(|entry| entry.extension == extension)
                {
                    continue;
                }
                // Same default `resolve` uses for a plugin that declared no
                // unit: the whole reply is one part.
                let unit = match converter.unit.trim().to_ascii_lowercase().as_str() {
                    "" => "part".to_string(),
                    word => word.to_string(),
                };
                extensions.push(ConvertibleExtension { extension, unit });
            }
        }
    }
    extensions
}

/// What the frontend appends to the LLM request for one document mention.
#[derive(Debug, Clone, Serialize)]
pub struct DocumentMention {
    /// Markdown to inline into the request, prefixed with a provenance comment.
    pub markdown: String,
    /// Workspace-relative path of the cache file (`".data/tmp/doc/…md"`).
    pub path: String,
    /// Container that was read (`docx`, `odt`, `pptx`, `xlsx`).
    pub format: String,
    /// What `start_unit`/`end_unit` count: `paragraph`, `slide` or `sheet`.
    pub unit: String,
    /// 1-based first unit that was converted.
    pub start_unit: usize,
    /// 1-based last unit that was converted (clamped to the document).
    pub end_unit: usize,
    /// Units the document actually has.
    pub total_units: usize,
    /// The range or the character budget dropped content.
    pub truncated: bool,
    /// This answer came from the cache file instead of a fresh conversion.
    ///
    /// Not on the wire: the composer learns it from the `cached` progress
    /// stage, and the field is here for the log line.
    #[serde(skip)]
    pub cached: bool,
}

/// One progress tick of a document conversion, streamed to the composer.
///
/// The field names are shared with [`crate::pdf_mentions::PdfMentionProgress`]
/// on purpose: the composer renders one progress line for every convertible
/// mention, and a second shape would only buy a second code path in the UI.
/// `page` is therefore "the unit under way" here.
#[derive(Debug, Clone, Serialize)]
pub struct DocumentMentionProgress {
    /// Stage code: `reading`, `parsing`, `rendering` or `done`.
    pub stage: String,
    ///Unit being worked on; 0 outside the per-unit stages.
    pub page: usize,
    /// Units in the document; 0 outside the per-unit stages.
    pub total: usize,
    /// Overall completion, 0–100.
    pub percent: u8,
}

/// The extracted text of one document, grouped into the units `#N` counts.
enum Extracted {
    /// `.docx` / `.odt`: one string per paragraph (a table row is one).
    Paragraphs(Vec<String>),
    /// `.pptx`: one entry per slide, in presentation order.
    Slides(Vec<String>),
    /// `.xlsx`: one entry per worksheet, in workbook order.
    Sheets(Vec<Sheet>),
}

struct Sheet {
    name: String,
    rows: Vec<Vec<String>>,
    /// Rows or columns were dropped by the caps above.
    clipped: bool,
}

impl Extracted {
    fn units(&self) -> usize {
        match self {
            Extracted::Paragraphs(items) | Extracted::Slides(items) => items.len(),
            Extracted::Sheets(sheets) => sheets.len(),
        }
    }

    /// Markdown for units `from..=to` (1-based, already inside the document).
    fn render(&self, from: usize, to: usize) -> String {
        match self {
            Extracted::Paragraphs(items) => items[from - 1..to].join("\n\n"),
            Extracted::Slides(items) => items[from - 1..to]
                .iter()
                .enumerate()
                .map(|(offset, body)| format!("## Slide {}\n\n{body}", from + offset))
                .collect::<Vec<_>>()
                .join("\n\n"),
            Extracted::Sheets(sheets) => sheets[from - 1..to]
                .iter()
                .map(|sheet| format!("### {}\n\n{}", sheet.name, sheet_markdown(sheet)))
                .collect::<Vec<_>>()
                .join("\n\n"),
        }
    }
}

/// Resolved unit window of one mention.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct UnitPlan {
    from: usize,
    to: usize,
    /// Content was dropped: by the document end.
    truncated: bool,
}

/// Turn the mention's (optional) unit bounds into a concrete window.
///
/// Unlike a PDF there is no default cap: a document has no page size to guess
/// at, and the character budget cuts the prompt anyway. `start = None` means
/// "no range in the mention"; `end = None` with a start is the open-ended
/// `#2-`.
fn plan_units(
    total: usize,
    start: Option<usize>,
    end: Option<usize>,
    unit: &str,
) -> Result<UnitPlan, String> {
    if total == 0 {
        return Err("the document has no text to convert".to_string());
    }
    let from = start.unwrap_or(1).max(1);
    if from > total {
        return Err(format!(
            "{unit} {from} is past the end of the document ({total} in total)"
        ));
    }
    match end {
        Some(end) => {
            let to = end.max(from);
            Ok(UnitPlan { from, to: to.min(total), truncated: to > total })
        }
        None => Ok(UnitPlan { from, to: total, truncated: false }),
    }
}

// ─── XML scanning ───────────────────────────────────────────────────────────

/// One markup token: a start tag, an end tag, or the text between two tags.
enum Token<'a> {
    Start { name: &'a str, attrs: &'a str, self_closing: bool },
    End(&'a str),
    Text(Cow<'a, str>),
}

/// Yields the tokens of a document element stream, skipping comments,
/// processing instructions, doctypes and CDATA markers.
struct Tokens<'a> {
    rest: &'a str,
}

impl<'a> Tokens<'a> {
    fn new(xml: &'a str) -> Self {
        Tokens { rest: xml }
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        loop {
            if self.rest.is_empty() {
                return None;
            }
            if let Some(rest) = self.rest.strip_prefix("<!--") {
                self.rest = rest.split_once("-->").map(|(_, tail)| tail).unwrap_or("");
                continue;
            }
            if let Some(rest) = self.rest.strip_prefix("<![CDATA[") {
                let (text, tail) = rest.split_once("]]>").unwrap_or((rest, ""));
                self.rest = tail;
                return Some(Token::Text(Cow::Borrowed(text)));
            }
            if let Some(rest) = self.rest.strip_prefix("<?") {
                self.rest = rest.split_once("?>").map(|(_, tail)| tail).unwrap_or("");
                continue;
            }
            if let Some(rest) = self.rest.strip_prefix("<!") {
                self.rest = rest.split_once('>').map(|(_, tail)| tail).unwrap_or("");
                continue;
            }
            if let Some(rest) = self.rest.strip_prefix('<') {
                // A truncated tag ends the scan instead of panicking: the file
                // is not ours to trust, and half a conversion beats an abort.
                let (body, tail) = rest.split_once('>')?;
                self.rest = tail;
                if let Some(name) = body.strip_prefix('/') {
                    return Some(Token::End(name.trim()));
                }
                let self_closing = body.ends_with('/');
                let body = body.trim_end_matches('/');
                // The name ends at the first whitespace; the rest is the
                // attribute soup, read on demand by `attr`.
                let split = body.find(char::is_whitespace).unwrap_or(body.len());
                let (name, attrs) = body.split_at(split);
                return Some(Token::Start { name: name.trim(), attrs, self_closing });
            }
            let (text, tail) = match self.rest.find('<') {
                Some(at) => self.rest.split_at(at),
                None => (self.rest, ""),
            };
            self.rest = tail;
            if text.trim().is_empty() {
                // Indentation between elements: the walkers decide what a space
                // is worth, this one is worth nothing.
                continue;
            }
            return Some(Token::Text(decode_entities(text)));
        }
    }
}

/// Element name without its namespace prefix (`w:t` → `t`).
fn local(name: &str) -> &str {
    match name.rsplit_once(':') {
        Some((_, local)) => local,
        None => name,
    }
}

/// Value of `key` in a raw attribute string, if present.
///
/// Only what these containers write is supported: `key="value"` or
/// `key='value'`, no whitespace around `=`. The caller must pass the prefixed
/// name (`r:id`) — `id` alone does not match it, which is what keeps `r:id` and
/// `sheetId` apart.
fn attr<'a>(attrs: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = attrs;
    loop {
        let at = rest.find(key)?;
        let boundary = at == 0 || rest[..at].ends_with([' ', '\t', '\n', '\r']);
        let after = &rest[at + key.len()..];
        if boundary {
            if let Some(value) = after.strip_prefix('=') {
                let value = value.trim_start();
                let mut chars = value.chars();
                if let Some(quote) = chars.next().filter(|q| *q == '"' || *q == '\'') {
                    let body = &value[quote.len_utf8()..];
                    if let Some(end) = body.find(quote) {
                        return Some(&body[..end]);
                    }
                }
            }
        }
        rest = after;
        if rest.is_empty() {
            return None;
        }
    }
}

/// Decode the XML entities that appear in document text.
fn decode_entities(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 1..];
        // A reference is short; anything longer is a literal ampersand.
        let Some(semi) = tail.find(';').filter(|semi| *semi <= 12) else {
            out.push('&');
            rest = tail;
            continue;
        };
        let entity = &tail[..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{00a0}'),
            _ => entity.strip_prefix('#').and_then(|digits| {
                let code = match digits.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => digits.parse::<u32>().ok()?,
                };
                char::from_u32(code)
            }),
        };
        match decoded {
            Some(ch) => out.push(ch),
            // Unknown entity: keep it as written rather than lose the text.
            None => {
                out.push('&');
                out.push_str(entity);
                out.push(';');
            }
        }
        rest = &tail[semi + 1..];
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// Append visible text, flattening markup whitespace.
///
/// A space between two runs has to survive (`<w:t>Hello</w:t><w:t> world</w:t>`
/// is one word pair), while the indentation Office puts between elements must
/// not become content.
fn append_text(out: &mut String, text: &str) {
    let mut pending_space = out.is_empty() || out.ends_with(' ');
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !pending_space {
                out.push(' ');
                pending_space = true;
            }
        } else {
            out.push(ch);
            pending_space = false;
        }
    }
}

/// Push the buffered paragraph if it has any content.
fn flush_paragraph(paragraphs: &mut Vec<String>, current: &mut String) {
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        paragraphs.push(trimmed.to_string());
    }
    current.clear();
}

/// Trim the separator a table row leaves behind (`a | b | `).
fn trim_row_end(current: &mut String) {
    while current.ends_with('|') || current.ends_with(' ') {
        current.pop();
    }
}

// ─── Per-format extraction ──────────────────────────────────────────────────

/// Paragraphs of a `.docx` body.
///
/// Text lives in `<w:t>` runs; a paragraph ends at `</w:p>`, a cell at
/// `</w:tc>` (which becomes `" | "` so a table row reads as one line) and a row
/// at `</w:tr>`.
fn docx_paragraphs(xml: &str) -> Vec<String> {
    let mut paragraphs = Vec::new();
    let mut current = String::new();
    let mut in_text = false;
    let mut cells = 0usize;

    for token in Tokens::new(xml) {
        match token {
            Token::Start { name, self_closing, .. } => match local(name) {
                "t" => in_text = !self_closing,
                "tab" if self_closing => current.push('\t'),
                "br" | "cr" if self_closing => current.push('\n'),
                "tc" if !self_closing => cells += 1,
                _ => {}
            },
            Token::End(name) => match local(name) {
                "t" => in_text = false,
                "p" => {
                    if cells == 0 {
                        flush_paragraph(&mut paragraphs, &mut current);
                    } else {
                        current.push(' ');
                    }
                }
                "tc" => {
                    cells = cells.saturating_sub(1);
                    while current.ends_with(' ') {
                        current.pop();
                    }
                    current.push_str(" | ");
                }
                "tr" => {
                    trim_row_end(&mut current);
                    flush_paragraph(&mut paragraphs, &mut current);
                }
                _ => {}
            },
            Token::Text(text) if in_text => append_text(&mut current, &text),
            Token::Text(_) => {}
        }
    }
    flush_paragraph(&mut paragraphs, &mut current);
    paragraphs
}

/// Paragraphs of an `.odt` body.
///
/// ODF puts text directly inside `<text:p>` / `<text:h>` (no run wrapper), so
/// this walker appends every text node of the body — which is why the body
/// element is tracked: metadata elements above it carry text too.
fn odt_paragraphs(xml: &str) -> Vec<String> {
    let mut paragraphs = Vec::new();
    let mut current = String::new();
    let mut cells = 0usize;
    let mut in_body = false;

    for token in Tokens::new(xml) {
        match token {
            Token::Start { name, self_closing, .. } => match local(name) {
                "body" => in_body = !self_closing,
                "tab" if self_closing && in_body => current.push('\t'),
                "line-break" if self_closing && in_body => current.push('\n'),
                "s" if self_closing && in_body => current.push(' '),
                "table-cell" if !self_closing => cells += 1,
                _ => {}
            },
            Token::End(name) => match local(name) {
                "body" => in_body = false,
                "p" | "h" => {
                    if cells == 0 {
                        flush_paragraph(&mut paragraphs, &mut current);
                    } else {
                        current.push(' ');
                    }
                }
                "table-cell" => {
                    cells = cells.saturating_sub(1);
                    while current.ends_with(' ') {
                        current.pop();
                    }
                    current.push_str(" | ");
                }
                "table-row" => {
                    trim_row_end(&mut current);
                    flush_paragraph(&mut paragraphs, &mut current);
                }
                _ => {}
            },
            Token::Text(text) if in_body => append_text(&mut current, &text),
            Token::Text(_) => {}
        }
    }
    flush_paragraph(&mut paragraphs, &mut current);
    paragraphs
}

/// Slides of a `.pptx`, in presentation order.
///
/// The order comes from `ppt/presentation.xml` (`sldIdLst` → relationship ids),
/// not from the file names: deleting a slide leaves a gap in `slideN.xml`, and
/// numbering by name would then shift every later `#N`.
fn pptx_slides(archive: &mut ZipArchive<Cursor<&[u8]>>) -> Result<Vec<String>, String> {
    let relationships =
        relationships(archive, "ppt/_rels/presentation.xml.rels", "ppt")?;
    let mut members = Vec::new();
    if let Some(xml) = member(archive, "ppt/presentation.xml")? {
        for token in Tokens::new(&xml) {
            if let Token::Start { name, attrs, .. } = token {
                if local(name) != "sldId" {
                    continue;
                }
                let Some(relationship) = attr(attrs, "r:id") else {
                    continue;
                };
                if let Some((_, target)) = relationships
                    .iter()
                    .find(|(id, _)| id.eq_ignore_ascii_case(relationship))
                {
                    members.push(target.clone());
                }
            }
        }
    }
    if members.is_empty() {
        // No presentation part (or a broken relationship list): fall back to the
        // file names, which is right for every deck that was never edited.
        members = numbered_members(archive, "ppt/slides/slide", ".xml");
    }

    let mut slides = Vec::new();
    for member_name in members {
        let Some(xml) = member(archive, &member_name)? else {
            continue;
        };
        let mut current = String::new();
        let mut in_text = false;
        for token in Tokens::new(&xml) {
            match token {
                Token::Start { name, self_closing, .. } => match local(name) {
                    "t" => in_text = !self_closing,
                    "br" if self_closing => current.push('\n'),
                    _ => {}
                },
                Token::End(name) => match local(name) {
                    "t" => in_text = false,
                    "p" => current.push('\n'),
                    _ => {}
                },
                Token::Text(text) if in_text => append_text(&mut current, &text),
                Token::Text(_) => {}
            }
        }
        // An empty slide keeps its place: dropping it would renumber the rest.
        let body = current
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        slides.push(if body.is_empty() { "_(no text)_".to_string() } else { body });
    }
    Ok(slides)
}

/// Sheets of a `.xlsx`, in workbook order, as Markdown tables.
fn xlsx_sheets(archive: &mut ZipArchive<Cursor<&[u8]>>) -> Result<Vec<Sheet>, String> {
    let shared = shared_strings(archive)?;
    let relationships = relationships(archive, "xl/_rels/workbook.xml.rels", "xl")?;
    let mut refs: Vec<(String, String)> = Vec::new();
    if let Some(xml) = member(archive, "xl/workbook.xml")? {
        for token in Tokens::new(&xml) {
            if let Token::Start { name, attrs, .. } = token {
                if local(name) != "sheet" {
                    continue;
                }
                let (Some(title), Some(relationship)) =
                    (attr(attrs, "name"), attr(attrs, "r:id"))
                else {
                    continue;
                };
                if let Some((_, target)) = relationships
                    .iter()
                    .find(|(id, _)| id.eq_ignore_ascii_case(relationship))
                {
                    refs.push((title.to_string(), target.clone()));
                }
            }
        }
    }
    if refs.is_empty() {
        for (index, name) in numbered_members(archive, "xl/worksheets/sheet", ".xml")
            .into_iter()
            .enumerate()
        {
            refs.push((format!("Sheet {}", index + 1), name));
        }
    }

    let mut sheets = Vec::new();
    for (name, member_name) in refs {
        // A relationship may point at a chart sheet (`xl/chartsheets/…`) or a
        // part that is not there; the workbook order still counts it, so an
        // empty sheet keeps its index instead of vanishing.
        let xml = member(archive, &member_name)?;
        let (rows, clipped) = match xml {
            Some(xml) => sheet_rows(&xml, &shared),
            None => (Vec::new(), false),
        };
        sheets.push(Sheet { name, rows, clipped });
    }
    Ok(sheets)
}

/// A container opened for reading.
fn open(bytes: &[u8]) -> Result<ZipArchive<Cursor<&[u8]>>, String> {
    ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| format!("not a zip container: {error}"))
}

// The four functions below are the `extract` column of [`CONVERTERS`], and this
// signature is the whole contract a converter has to satisfy.

fn docx_extract(bytes: &[u8]) -> Result<Extracted, String> {
    let mut archive = open(bytes)?;
    let xml = member(&mut archive, "word/document.xml")?
        .ok_or_else(|| "word/document.xml is missing".to_string())?;
    Ok(Extracted::Paragraphs(docx_paragraphs(&xml)))
}

fn odt_extract(bytes: &[u8]) -> Result<Extracted, String> {
    let mut archive = open(bytes)?;
    let xml = member(&mut archive, "content.xml")?
        .ok_or_else(|| "content.xml is missing".to_string())?;
    Ok(Extracted::Paragraphs(odt_paragraphs(&xml)))
}

fn pptx_extract(bytes: &[u8]) -> Result<Extracted, String> {
    let mut archive = open(bytes)?;
    Ok(Extracted::Slides(pptx_slides(&mut archive)?))
}

fn xlsx_extract(bytes: &[u8]) -> Result<Extracted, String> {
    let mut archive = open(bytes)?;
    Ok(Extracted::Sheets(xlsx_sheets(&mut archive)?))
}

/// Read one zip member as text (`None` when the member does not exist).
///
/// Lossy decoding on purpose: a container with one mis-encoded part should
/// still give the rest of its text.
fn member(archive: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<Option<String>, String> {
    let mut file = match archive.by_name(name) {
        Ok(file) => file,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(error) => return Err(format!("{name}: {error}")),
    };
    let mut raw = Vec::new();
    file.read_to_end(&mut raw)
        .map_err(|error| format!("{name}: {error}"))?;
    Ok(Some(String::from_utf8_lossy(&raw).into_owned()))
}

/// `name{N}.{suffix}` members of a container, ordered by `N`.
fn numbered_members(
    archive: &ZipArchive<Cursor<&[u8]>>,
    prefix: &str,
    suffix: &str,
) -> Vec<String> {
    let mut names: Vec<(usize, String)> = archive
        .file_names()
        .filter(|name| name.starts_with(prefix) && name.ends_with(suffix))
        .filter_map(|name| {
            let number = name[prefix.len()..name.len() - suffix.len()].parse::<usize>().ok()?;
            Some((number, name.to_string()))
        })
        .collect();
    names.sort_by_key(|(number, _)| *number);
    names.into_iter().map(|(_, name)| name).collect()
}

/// `Id` → member path of a part's `.rels` file.
///
/// `base` is the folder the relationships are relative to (`ppt`, `xl`).
fn relationships(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    rels_member: &str,
    base: &str,
) -> Result<Vec<(String, String)>, String> {
    let Some(xml) = member(archive, rels_member)? else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for token in Tokens::new(&xml) {
        if let Token::Start { name, attrs, .. } = token {
            if local(name) != "Relationship" {
                continue;
            }
            let (Some(id), Some(target)) = (attr(attrs, "Id"), attr(attrs, "Target")) else {
                continue;
            };
            out.push((id.to_string(), resolve_target(base, target)));
        }
    }
    Ok(out)
}

/// Resolve a relationship `Target` against the folder of its source part.
fn resolve_target(base: &str, target: &str) -> String {
    let joined = if let Some(absolute) = target.strip_prefix('/') {
        absolute.to_string()
    } else if base.is_empty() {
        target.to_string()
    } else if target.starts_with(&format!("{base}/")) {
        target.to_string()
    } else {
        format!("{base}/{target}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// The shared-string table of a workbook (`<si>` → its `<t>` runs joined).
fn shared_strings(archive: &mut ZipArchive<Cursor<&[u8]>>) -> Result<Vec<String>, String> {
    let Some(xml) = member(archive, "xl/sharedStrings.xml")? else {
        return Ok(Vec::new());
    };
    let mut strings = Vec::new();
    let mut current = String::new();
    let mut in_item = false;
    let mut in_text = false;
    for token in Tokens::new(&xml) {
        match token {
            Token::Start { name, self_closing, .. } => match local(name) {
                "si" if !self_closing => {
                    in_item = true;
                    current.clear();
                }
                "t" => in_text = !self_closing,
                _ => {}
            },
            Token::End(name) => match local(name) {
                "t" => in_text = false,
                "si" => {
                    strings.push(current.clone());
                    in_item = false;
                }
                _ => {}
            },
            // Rich text is `<si><r><t>…</t></r>…`, so every run inside the item
            // belongs to the same string.
            Token::Text(text) if in_item && in_text => current.push_str(&text),
            Token::Text(_) => {}
        }
    }
    Ok(strings)
}

/// Rows of one worksheet, plus whether a cap dropped anything.
fn sheet_rows(xml: &str, shared: &[String]) -> (Vec<Vec<String>>, bool) {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut clipped = false;
    let mut row: Vec<String> = Vec::new();
    let mut column = 0usize;
    let mut kind = String::new();
    let mut value = String::new();
    let mut in_value = false;
    let mut in_text = false;

    for token in Tokens::new(xml) {
        match token {
            Token::Start { name, attrs, self_closing } => match local(name) {
                "row" if !self_closing => row.clear(),
                "c" if !self_closing => {
                    kind = attr(attrs, "t").unwrap_or("").to_ascii_lowercase();
                    // A cell without `r` follows the previous one; that only
                    // happens in hand-written files, but the fallback is free.
                    column = attr(attrs, "r")
                        .and_then(column_index)
                        .unwrap_or(row.len());
                    value.clear();
                }
                "v" => in_value = !self_closing,
                // `<is><t>` is the inline-string form of a cell value.
                "t" => in_text = !self_closing,
                _ => {}
            },
            Token::End(name) => match local(name) {
                "v" => in_value = false,
                "t" => in_text = false,
                "c" => {
                    let text = if kind == "s" {
                        value
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .and_then(|index| shared.get(index).cloned())
                            .unwrap_or_default()
                    } else {
                        value.trim().to_string()
                    };
                    if rows.len() < MAX_SHEET_ROWS && column < MAX_SHEET_COLS {
                        if row.len() <= column {
                            row.resize(column + 1, String::new());
                        }
                        row[column] = text;
                    } else {
                        clipped = true;
                    }
                }
                "row" => {
                    if rows.len() < MAX_SHEET_ROWS {
                        let mut filled = std::mem::take(&mut row);
                        while filled.last().map(String::is_empty).unwrap_or(false) {
                            filled.pop();
                        }
                        rows.push(filled);
                    } else {
                        clipped = true;
                    }
                }
                _ => {}
            },
            Token::Text(text) if in_value || in_text => value.push_str(&text),
            Token::Text(_) => {}
        }
    }
    // Blank rows at the end are padding, not content.
    while rows.last().map(Vec::is_empty).unwrap_or(false) {
        rows.pop();
    }
    (rows, clipped)
}

/// 0-based column of an A1-style cell reference (`A1` → 0, `AB12` → 27).
fn column_index(reference: &str) -> Option<usize> {
    let mut column = 0usize;
    let mut letters = 0usize;
    for ch in reference.chars() {
        if !ch.is_ascii_alphabetic() {
            break;
        }
        let digit = (ch.to_ascii_uppercase() as u8 - b'A') as usize + 1;
        column = column.checked_mul(26)?.checked_add(digit)?;
        letters += 1;
    }
    if letters == 0 { None } else { Some(column - 1) }
}

/// A worksheet as a Markdown table (first row as the header).
fn sheet_markdown(sheet: &Sheet) -> String {
    if sheet.rows.is_empty() {
        return "_(empty sheet)_".to_string();
    }
    let width = sheet.rows.iter().map(Vec::len).max().unwrap_or(0);
    let cell = |value: &str| value.replace('|', "\\|").replace('\n', " ");
    let mut out = String::new();
    for (index, row) in sheet.rows.iter().enumerate() {
        out.push('|');
        for column in 0..width {
            out.push(' ');
            out.push_str(&cell(row.get(column).map(String::as_str).unwrap_or("")));
            out.push_str(" |");
        }
        out.push('\n');
        if index == 0 {
            out.push('|');
            for _ in 0..width {
                out.push_str(" --- |");
            }
            out.push('\n');
        }
    }
    if sheet.clipped {
        out.push_str(&format!(
            "\n_(clipped to the first {MAX_SHEET_ROWS} rows and {MAX_SHEET_COLS} columns)_"
        ));
    }
    out.trim_end().to_string()
}

// ─── Cache and prompt budget ────────────────────────────────────────────────

/// Where the Markdown of this mention is cached.
///
/// The key is the *request* (`@report.docx#2`), not the resolved window: the
/// window needs `total`, which is exactly what the cache exists to avoid
/// recomputing. Size and mtime of the source are part of the key, so an edited
/// document is a different file here and misses instead of serving yesterday's
/// text.
fn cache_path(
    workspace_dir: &Path,
    relative: &str,
    converter: &Converter,
    start: Option<usize>,
    end: Option<usize>,
    source: &std::fs::Metadata,
) -> PathBuf {
    let key = format!(
        "{relative}|{start:?}|{end:?}|{}|{}|{}|{}",
        source.len(),
        source_stamp(source)
            .map(|stamp| stamp.to_string())
            .unwrap_or_default(),
        converter.unit,
        converter.cache_identity()
    );
    let digest = fnv1a(key.as_bytes());
    workspace::tmp_root(workspace_dir)
        .join("doc")
        .join(format!("{}-{digest:016x}.md", sanitize_stem(file_stem(relative))))
}

/// The answer a still-valid cache file gives, with the prompt budget re-applied.
///
/// Split out of [`convert`] so the read-through is testable without an
/// `AppHandle`: this is the path a second send takes, and it has to hand back
/// what a fresh conversion would have — same numbers, same truncation flag,
/// same provenance line (which names this very file, so it stays true).
fn cached_answer(
    cached: &Path,
    cached_relative: &str,
    converter: &Converter,
) -> Option<DocumentMention> {
    let (stored, full) = read_cached(cached)?;
    // A manifest edit between the two sends can change the unit or the format a
    // file answers with; the Markdown on disk then belongs to another question.
    if stored.format != converter.extension || stored.unit != converter.unit {
        return None;
    }
    let (markdown, budget_cut) = prompt_markdown(&full, cached_relative, &converter.unit);
    Some(DocumentMention {
        markdown,
        path: cached_relative.to_string(),
        format: stored.format,
        unit: stored.unit,
        start_unit: stored.from,
        end_unit: stored.to,
        total_units: stored.total,
        truncated: stored.clipped || budget_cut,
        cached: true,
    })
}

/// The part of `full` the prompt gets, plus whether anything was dropped.
fn prompt_markdown(full: &str, cached_relative: &str, unit: &str) -> (String, bool) {
    if full.chars().count() <= MAX_MARKDOWN_CHARS {
        return (full.to_string(), false);
    }
    let note = format!(
        "\n\n<!-- truncated: this mention was cut to fit the prompt — the full Markdown \
         stays at {cached_relative} (read it with file_actions), or quote fewer {unit}s with \
         #N or a range with #N-M -->"
    );
    let budget = MAX_MARKDOWN_CHARS
        .saturating_sub(note.chars().count())
        .max(1);
    let mut cut = truncate_chars(full, budget);
    cut.push_str(&note);
    (cut, true)
}

// ─── The conversion ─────────────────────────────────────────────────────────

/// Cut the text a plugin returned into the units `#N` counts.
///
/// Each part keeps its own leading indentation — a table or a code block must
/// survive — while trailing whitespace belongs to the separator (or to a tool
/// that padded its answer) and is dropped, which is what makes `#2` end on the
/// last visible character of a paragraph.
fn split_units(text: &str, separator: &str) -> Vec<String> {
    if separator.is_empty() {
        let whole = text.trim_start_matches('\n').trim_end();
        return if whole.trim().is_empty() {
            Vec::new()
        } else {
            vec![whole.to_string()]
        };
    }
    text.split(separator)
        .map(|part| part.trim_start_matches('\n').trim_end().to_string())
        .filter(|part| !part.trim().is_empty())
        .collect()
}

/// One bus round trip to the plugin that declared this extension.
async fn call_plugin(
    app: &AppHandle,
    plugin_id: &str,
    tool: &str,
    relative: &str,
    extension: &str,
    unit: &str,
) -> Result<String, String> {
    let state = app.state::<AppState>();
    let workspace = state
        .workspace_dir
        .lock()
        .map(|dir| dir.clone())
        .map_err(|_| "workspace directory lock poisoned".to_string())?;
    let registry = crate::plugins::load_plugins(&workspace);
    let plugin = registry
        .get(plugin_id)
        .filter(|plugin| plugin.manifest.enabled)
        .ok_or_else(|| format!("converter plugin '{plugin_id}' is not installed or not enabled"))?;
    // A declared tool may route to its own topic; otherwise the request goes to
    // the plugin id, which is what the bus does for an undeclared tool as well.
    let topic = plugin
        .manifest
        .tools
        .iter()
        .find(|declared| declared.name == tool)
        .map(|declared| declared.topic.trim().to_string())
        .filter(|topic| !topic.is_empty())
        .unwrap_or_else(|| plugin.manifest.id.clone());
    let args = serde_json::json!({
        "path": relative,
        "extension": extension,
        "unit": unit,
    });
    let text = state
        .plugins
        .call(plugin, tool, &topic, args, plugin.manifest.call_timeout())
        .await
        .map_err(|error| format!("converter plugin '{plugin_id}': {error}"))?;
    if text.chars().count() > MAX_PLUGIN_TEXT {
        return Err(format!(
            "converter plugin '{plugin_id}' returned more than {MAX_PLUGIN_TEXT} characters"
        ));
    }
    Ok(text)
}

/// Lift the text out of the mention's container, wherever its converter lives.
async fn lift(
    app: &AppHandle,
    workspace_dir: &Path,
    relative: &str,
    converter: &Converter,
) -> Result<Extracted, String> {
    match &converter.source {
        ConverterSource::Builtin(extract) => {
            let file = resolve_in_workspace(workspace_dir, relative)?;
            let bytes = std::fs::read(&file).map_err(|error| format!("{relative}: {error}"))?;
            let extract = *extract;
            // Unzipping and scanning is CPU-bound: keep it off the IPC thread,
            // which is what makes a large workbook unable to freeze the UI.
            tauri::async_runtime::spawn_blocking(move || extract(&bytes))
                .await
                .map_err(|error| format!("document conversion task failed: {error}"))?
                .map_err(|error| format!("{relative}: {error}"))
        }
        ConverterSource::Plugin { plugin, tool, split, .. } => {
            let text =
                call_plugin(app, plugin, tool, relative, &converter.extension, &converter.unit)
                    .await?;
            Ok(Extracted::Paragraphs(split_units(&text, split)))
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn convert(
    app: &AppHandle,
    workspace_dir: &Path,
    relative: &str,
    converter: &Converter,
    start: Option<usize>,
    end: Option<usize>,
    // `Send` because this runs across the plugin bus await: the converter may
    // live in another process, and the progress sink has to travel with it.
    progress: &mut (dyn FnMut(DocumentMentionProgress) + Send),
) -> Result<DocumentMention, String> {
    let file = resolve_in_workspace(workspace_dir, relative)?;
    let meta = std::fs::metadata(&file).map_err(|error| format!("{relative}: {error}"))?;
    if !meta.is_file() {
        return Err(format!("not a file: {relative}"));
    }
    if meta.len() > MAX_DOC_BYTES {
        return Err(format!(
            "{relative} is too large to convert ({} bytes, limit {MAX_DOC_BYTES})",
            meta.len()
        ));
    }

    let cached = cache_path(workspace_dir, relative, converter, start, end, &meta);
    let cached_relative = slash_path(workspace_dir, &cached);

    // Read-through. The same attachment sent twice must not unzip twice, and a
    // plugin converter must not be asked twice — the composer re-resolves every
    // mention of the message on each send. The key carries size and mtime, so an
    // edited document misses; a filesystem without an mtime never reads here.
    if source_stamp(&meta).is_some() {
        if let Some(answer) = cached_answer(&cached, &cached_relative, converter) {
            progress(DocumentMentionProgress {
                stage: "cached".to_string(),
                page: answer.end_unit,
                total: answer.total_units,
                percent: 100,
            });
            return Ok(answer);
        }
    }

    progress(DocumentMentionProgress {
        stage: "reading".to_string(),
        page: 0,
        total: 0,
        percent: 10,
    });
    let extracted = lift(app, workspace_dir, relative, converter).await?;
    let total_units = extracted.units();
    let plan = plan_units(total_units, start, end, &converter.unit)?;

    progress(DocumentMentionProgress {
        stage: "rendering".to_string(),
        page: plan.to,
        total: total_units,
        percent: 75,
    });
    let body = extracted.render(plan.from, plan.to);
    if body.trim().is_empty() {
        return Err(format!(
            "{relative}: no text in {}s {}-{}",
            converter.unit,
            plan.from,
            plan.to
        ));
    }

    if let Some(parent) = cached.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    let unit = &converter.unit;

    // The provenance line names the source and the cache file, so the model can
    // ask for the rest of the document with a tool call when the prompt cut it.
    let full = format!(
        "<!-- {format}: {relative} · {unit}s {}-{} of {total_units} · cached at {cached_relative} -->\n\n{body}",
        plan.from,
        plan.to,
        format = converter.extension,
    );
    let stored = CachedMention {
        format: converter.extension.clone(),
        unit: unit.to_string(),
        from: plan.from,
        to: plan.to,
        total: total_units,
        clipped: plan.truncated,
    };
    write_cached(&cached, &stored, &full)
        .map_err(|error| format!("{}: {error}", cached.display()))?;
    // Sweep stale conversions while we are writing into that directory anyway.
    if let Some(dir) = cached.parent() {
        prune_cache(dir, std::time::SystemTime::now());
    }
    let (markdown, budget_cut) = prompt_markdown(&full, &cached_relative, unit);
    progress(DocumentMentionProgress {
        stage: "done".to_string(),
        page: plan.to,
        total: total_units,
        percent: 100,
    });

    Ok(DocumentMention {
        markdown,
        path: cached_relative,
        format: converter.extension.to_string(),
        unit: unit.to_string(),
        start_unit: plan.from,
        end_unit: plan.to,
        total_units,
        truncated: plan.truncated || budget_cut,
        cached: false,
    })
}

/// Log one mention conversion (`INFO` on success, `WARN` on failure).
fn log_conversion(
    app: &AppHandle,
    name: &str,
    outcome: &Result<DocumentMention, String>,
    elapsed: std::time::Duration,
) {
    let state = app.state::<AppState>();
    let Ok(logger) = state.logger.lock() else {
        return;
    };
    match outcome {
        Ok(mention) => logger.log(
            "INFO",
            &format!(
                "{}2md {name}: {}s {}-{} of {} → {} ({} chars{}{}) in {} ms",
                mention.format,
                mention.unit,
                mention.start_unit,
                mention.end_unit,
                mention.total_units,
                mention.path,
                mention.markdown.chars().count(),
                if mention.truncated { ", truncated" } else { "" },
                if mention.cached { ", cached" } else { "" },
                elapsed.as_millis()
            ),
        ),
        Err(error) => logger.log("WARN", &format!("document2md {name} failed: {error}")),
    }
}

/// Convert one range of a workspace document into Markdown for the composer.
///
/// Arguments come from the `@path#N` mention: `start_unit`/`end_unit` are
/// 1-based and inclusive, `end_unit = None` with a start means "to the end".
/// The Markdown is cached under `<workspace>/.data/tmp/doc/` and also returned,
/// so the caller can append it to the LLM request without touching the disk
/// twice.
pub(crate) async fn convert_document_mention(
    app: AppHandle,
    path: String,
    start_unit: Option<usize>,
    end_unit: Option<usize>,
    on_progress: Channel<DocumentMentionProgress>,
) -> Result<DocumentMention, String> {
    let (workspace_dir, plugins_enabled) = {
        let state = app.state::<AppState>();
        let dir = state
            .workspace_dir
            .lock()
            .map(|dir| dir.clone())
            .map_err(|_| "workspace directory lock poisoned".to_string())?;
        let enabled = state
            .config
            .lock()
            .map(|config| config.plugins_enabled)
            .unwrap_or(true);
        (dir, enabled)
    };

    let started = std::time::Instant::now();
    let mut last: Option<(String, usize, usize)> = None;
    let mut progress = |update: DocumentMentionProgress| {
        let key = (update.stage.clone(), update.page, update.total);
        if last.as_ref() == Some(&key) {
            return;
        }
        last = Some(key);
        let _ = on_progress.send(update);
    };
    let outcome = match resolve(&workspace_dir, &path, plugins_enabled) {
        Some(converter) => {
            convert(
                &app,
                &workspace_dir,
                &path,
                &converter,
                start_unit,
                end_unit,
                &mut progress,
            )
            .await
        }
        // The frontend only calls this for the extensions it was told about, so
        // this is the "someone typed `@x.doc` anyway" path.
        None => Err(format!(
            "{path} is not a document this build can read (built in: docx, odt, pptx, xlsx; \
             plus any format an enabled parser plugin declares)"
        )),
    };
    drop(progress);
    log_conversion(&app, &path, &outcome, started.elapsed());
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Build a container from `(member name, text)` pairs.
    fn container(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::FileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, text) in entries {
            writer.start_file(*name, options).expect("start");
            writer.write_all(text.as_bytes()).expect("write");
        }
        writer.finish().expect("finish").into_inner()
    }

    const DOCX: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
<w:p><w:r><w:t>Hello</w:t></w:r><w:r><w:t xml:space="preserve"> world</w:t></w:r></w:p>
<w:p><w:r><w:t>A &amp; B</w:t></w:r></w:p>
<w:tbl><w:tr>
  <w:tc><w:p><w:r><w:t>name</w:t></w:r></w:p></w:tc>
  <w:tc><w:p><w:r><w:t>age</w:t></w:r></w:p></w:tc>
</w:tr></w:tbl>
</w:body></w:document>"#;

    fn docx() -> Vec<u8> {
        container(&[("word/document.xml", DOCX)])
    }

    #[test]
    fn docx_reads_paragraphs_runs_and_entities() {
        let paragraphs = docx_paragraphs(DOCX);
        assert_eq!(paragraphs, vec!["Hello world", "A & B", "name | age"]);
    }

    #[test]
    fn docx_ranges_count_paragraphs() {
        let extracted = docx_extract(&docx()).expect("extract");
        assert_eq!(extracted.units(), 3);
        assert_eq!(extracted.render(2, 2), "A & B");
        assert_eq!(extracted.render(3, 3), "name | age");
        let error = plan_units(3, Some(9), None, "paragraph").expect_err("past the end");
        assert!(error.contains("paragraph 9"), "{error}");
    }

    #[test]
    fn pptx_follows_presentation_order_not_file_names() {
        let bytes = container(&[
            (
                "ppt/presentation.xml",
                r#"<p:presentation><p:sldIdLst>
                   <p:sldId id="256" r:id="rId3"/><p:sldId id="257" r:id="rId2"/>
                   </p:sldIdLst></p:presentation>"#,
            ),
            (
                "ppt/_rels/presentation.xml.rels",
                r#"<Relationships>
                   <Relationship Id="rId2" Target="slides/slide2.xml"/>
                   <Relationship Id="rId3" Target="slides/slide7.xml"/>
                   </Relationships>"#,
            ),
            (
                "ppt/slides/slide2.xml",
                r#"<p:sld><a:p><a:r><a:t>second</a:t></a:r></a:p></p:sld>"#,
            ),
            (
                "ppt/slides/slide7.xml",
                r#"<p:sld><a:p><a:r><a:t>first</a:t></a:r></a:p><a:p><a:r><a:t>slide</a:t></a:r></a:p></p:sld>"#,
            ),
        ]);
        let extracted = pptx_extract(&bytes).expect("extract");
        assert_eq!(extracted.units(), 2);
        assert_eq!(extracted.render(1, 1), "## Slide 1\n\nfirst\nslide");
        assert_eq!(extracted.render(2, 2), "## Slide 2\n\nsecond");
    }

    #[test]
    fn xlsx_reads_shared_strings_and_sheet_names() {
        let bytes = container(&[
            (
                "xl/workbook.xml",
                r#"<workbook><sheets><sheet name="People" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>"#,
            ),
            (
                "xl/sharedStrings.xml",
                r#"<sst><si><t>Name</t></si><si><t>Age</t></si><si><r><t>Ann</t></r></si></sst>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<worksheet><sheetData>
                   <row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row>
                   <row r="2"><c r="A2" t="s"><v>2</v></c><c r="B2"><v>31</v></c></row>
                   </sheetData></worksheet>"#,
            ),
        ]);
        let extracted = xlsx_extract(&bytes).expect("extract");
        assert_eq!(extracted.units(), 1);
        assert_eq!(
            extracted.render(1, 1),
            "### People\n\n| Name | Age |\n| --- | --- |\n| Ann | 31 |"
        );
    }

    #[test]
    fn odt_skips_metadata_and_joins_cells() {
        let xml = r#"<office:document-content><office:meta><dc:title>T</dc:title></office:meta>
            <office:body><office:text>
            <text:p>One</text:p>
            <table:table><table:table-row>
              <table:table-cell><text:p>a</text:p></table:table-cell>
              <table:table-cell><text:p>b</text:p></table:table-cell>
            </table:table-row></table:table></office:text></office:body>
            </office:document-content>"#;
        assert_eq!(odt_paragraphs(xml), vec!["One", "a | b"]);
    }

    #[test]
    fn other_containers_keep_the_hand_off() {
        // No plugins directory behind this path: only the built-ins answer.
        let root = Path::new(".");
        for name in ["a.doc", "a.xls", "a.ppt", "a.epub", "a.rtf", "a.csv", "a"] {
            assert!(resolve(root, name, false).is_none(), "{name}");
        }
        assert_eq!(
            resolve(root, "Reports/Q3.DOCX", false).map(|converter| converter.extension),
            Some("docx".to_string())
        );
    }

    #[test]
    fn plugin_text_is_cut_into_units() {
        assert_eq!(split_units("a\n\nb\n\n\n c \n", "\n\n"), vec!["a", "b", " c"]);
        // Empty separator: the whole reply is one unit (only `#1` can work).
        assert_eq!(split_units("one\n\ntwo", ""), vec!["one\n\ntwo"]);
        assert!(split_units("  \n\n ", "\n\n").is_empty());
        // A table keeps its own indentation; only the separator's blank lines go.
        assert_eq!(split_units("x\n\n| a |\n|---|", "\n\n"), vec!["x", "| a |\n|---|"]);
    }

    #[test]
    fn a_plugin_row_is_listed_and_resolved_only_when_enabled() {
        let root = std::env::temp_dir().join(format!("doc-mentions-{}", std::process::id()));
        let plugin_dir = root.join(".data").join("plugins").join("parsers");
        std::fs::create_dir_all(&plugin_dir).expect("plugin dir");
        std::fs::write(
            plugin_dir.join("plugin.json"),
            r#"{
                "name": "Parsers",
                "entry": "index.js",
                "runtime": "node",
                "tools": [{ "name": "rtf", "description": "RTF to text" }],
                "converters": [{ "extension": "RTF", "unit": "paragraph", "tool": "rtf" }]
            }"#,
        )
        .expect("manifest");

        // The list carries the unit word the composer needs for its progress
        // line, not just the extension.
        let listed = |enabled: bool| {
            convertible_extensions(&root, enabled)
                .into_iter()
                .map(|entry| format!("{}:{}", entry.extension, entry.unit))
                .collect::<Vec<_>>()
        };
        // Built-ins always answer, with or without the plugin switch.
        assert_eq!(
            listed(false),
            vec!["docx:paragraph", "odt:paragraph", "pptx:slide", "xlsx:sheet"]
        );
        // The plugin adds one, normalized to lowercase, with its own unit.
        assert_eq!(
            listed(true),
            vec![
                "docx:paragraph",
                "odt:paragraph",
                "pptx:slide",
                "xlsx:sheet",
                "rtf:paragraph",
            ]
        );
        assert!(resolve(&root, "notes.rtf", false).is_none());
        let converter = resolve(&root, "notes.RTF", true).expect("plugin converter");
        assert_eq!(converter.extension, "rtf");
        assert_eq!(converter.unit, "paragraph");
        assert!(matches!(converter.source, ConverterSource::Plugin { .. }));
        // A built-in still wins over a plugin that claims the same extension.
        assert!(matches!(
            resolve(&root, "notes.docx", true).map(|c| c.source),
            Some(ConverterSource::Builtin(_))
        ));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn column_references_are_zero_based() {
        assert_eq!(column_index("A1"), Some(0));
        assert_eq!(column_index("B12"), Some(1));
        assert_eq!(column_index("AB12"), Some(27));
        assert_eq!(column_index("12"), None);
    }

    #[test]
    fn relationship_targets_resolve_against_their_folder() {
        assert_eq!(resolve_target("xl", "worksheets/sheet1.xml"), "xl/worksheets/sheet1.xml");
        assert_eq!(resolve_target("ppt", "../slides/slide1.xml"), "slides/slide1.xml");
        assert_eq!(resolve_target("xl", "/xl/charts/chart1.xml"), "xl/charts/chart1.xml");
        assert_eq!(resolve_target("ppt", "ppt/slides/slide1.xml"), "ppt/slides/slide1.xml");
    }

    #[test]
    fn attribute_lookup_ignores_the_wrong_prefix() {
        let attrs = r#" r:id="rId2" sheetId="3" id="7""#;
        assert_eq!(attr(attrs, "r:id"), Some("rId2"));
        assert_eq!(attr(attrs, "id"), Some("7"));
        assert_eq!(attr(attrs, "missing"), None);
    }

    #[test]
    fn a_budget_cut_points_at_the_cache() {
        let full = "x".repeat(MAX_MARKDOWN_CHARS + 10);
        let (cut, truncated) = prompt_markdown(&full, ".data/tmp/doc/kk-0f.md", "paragraph");

        assert!(truncated);
        assert!(cut.chars().count() <= MAX_MARKDOWN_CHARS);
        assert!(cut.contains(".data/tmp/doc/kk-0f.md"));
    }

    /// A scratch directory of its own per test, so the parallel test threads
    /// never share a cache file.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("doc-mentions-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }

    #[test]
    fn an_edited_document_or_another_range_lands_on_another_cache_file() {
        let dir = scratch("keys");
        let file = dir.join("report.docx");
        let converter = Converter {
            extension: "docx".to_string(),
            unit: "paragraph".to_string(),
            source: ConverterSource::Builtin(docx_extract),
        };

        std::fs::write(&file, b"one").expect("write");
        let before = std::fs::metadata(&file).expect("metadata");
        let whole = cache_path(&dir, "report.docx", &converter, None, None, &before);

        // Same length, different content: only the stamp can tell them apart.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&file, b"two").expect("write");
        let after = std::fs::metadata(&file).expect("metadata");
        assert_ne!(cache_path(&dir, "report.docx", &converter, None, None, &after), whole);

        // A range is a different question and gets its own answer.
        assert_ne!(
            cache_path(&dir, "report.docx", &converter, Some(2), Some(2), &after),
            cache_path(&dir, "report.docx", &converter, None, None, &after)
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_second_send_is_answered_from_the_cache_file() {
        let dir = scratch("second-send");
        let path = dir.join("report-ab.md");
        let stored = CachedMention {
            format: "docx".to_string(),
            unit: "paragraph".to_string(),
            from: 2,
            to: 5,
            total: 9,
            clipped: true,
        };
        let provenance =
            "<!-- docx: report.docx · paragraphs 2-5 of 9 · cached at .data/tmp/doc/report-ab.md -->";
        write_cached(&path, &stored, &format!("{provenance}\n\nbody")).expect("write");
        let converter = Converter {
            extension: "docx".to_string(),
            unit: "paragraph".to_string(),
            source: ConverterSource::Builtin(docx_extract),
        };

        let answer = cached_answer(&path, ".data/tmp/doc/report-ab.md", &converter).expect("hit");
        assert!(answer.cached);
        assert_eq!(
            (answer.start_unit, answer.end_unit, answer.total_units),
            (2, 5, 9)
        );
        assert!(answer.truncated, "the range dropped content");
        // The provenance line the model reads is the one on disk, unchanged.
        assert!(answer.markdown.starts_with(provenance), "{}", answer.markdown);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_cache_written_for_another_converter_is_not_served() {
        let dir = scratch("other-converter");
        let path = dir.join("notes.md");
        let stored = CachedMention {
            format: "rtf".to_string(),
            unit: "paragraph".to_string(),
            from: 1,
            to: 1,
            total: 1,
            clipped: false,
        };
        write_cached(&path, &stored, "<!-- rtf: notes.rtf -->\n\nbody").expect("write");
        let converter = Converter {
            extension: "docx".to_string(),
            unit: "paragraph".to_string(),
            source: ConverterSource::Builtin(docx_extract),
        };
        assert!(cached_answer(&path, ".data/tmp/doc/notes.md", &converter).is_none());
        std::fs::remove_dir_all(&dir).ok();
    }
}
