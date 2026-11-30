//! The on-disk shape of a converted mention, shared by both converters.
//!
//! `pdf_mentions.rs` and `doc_mentions.rs` write the same kind of file into
//! `<workspace>/.data/tmp/{pdf,doc}/`: a header with the numbers a repeat
//! mention would otherwise have to convert again to learn, then the provenance
//! line the model reads, then the body. One format lives here so there is one
//! reader, one writer and one set of tests — a second copy would drift, and the
//! two roads are supposed to behave the same to the user.
//!
//! The file is also the "full text" pointer: a prompt that was cut to the budget
//! names it, so a later tool call can read the rest of the document. That is why
//! the body is stored in full even when the prompt only gets a slice.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// What a cache file says about the conversion that produced it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct CachedMention {
    /// The extension the converter answered for: `pdf`, `docx`, `rtf`…
    pub(crate) format: String,
    /// What `from`/`to`/`total` count: `page`, `paragraph`, `slide`, `sheet`.
    pub(crate) unit: String,
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(crate) total: usize,
    /// The *range* dropped content. The prompt budget is deliberately not
    /// stored: it depends on the text the caller gets, so it is recomputed on
    /// every read.
    pub(crate) clipped: bool,
}

/// The source's modification time in nanoseconds, when the filesystem reports
/// one.
///
/// A missing stamp disables the read-through — there is no way to tell an
/// untouched file from one replaced behind our back — but the file is still
/// written: the full text has to stay readable for a model that was handed a
/// truncated mention.
pub(crate) fn source_stamp(source: &std::fs::Metadata) -> Option<u128> {
    source
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|since| since.as_nanos())
}

/// Write the conversion, header first.
pub(crate) fn write_cached(
    path: &Path,
    meta: &CachedMention,
    full: &str,
) -> std::io::Result<()> {
    let header = serde_json::to_string(meta).unwrap_or_else(|_| "{}".to_string());
    std::fs::write(path, format!("<!-- mention {header} -->\n\n{full}"))
}

/// The conversion this file holds, provided its header still parses.
///
/// A cache file without the header (written before the read-through existed, or
/// by hand) is a miss on purpose: the numbers the caller needs are not in the
/// Markdown, and guessing them from the prose would be worse than converting
/// again.
pub(crate) fn read_cached(path: &Path) -> Option<(CachedMention, String)> {
    let text = std::fs::read_to_string(path).ok()?;
    let (header, tail) = text.strip_prefix("<!-- mention ")?.split_once(" -->")?;
    let meta: CachedMention = serde_json::from_str(header).ok()?;
    let full = tail.trim_start_matches('\n');
    if full.trim().is_empty() {
        return None;
    }
    Some((meta, full.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("mention-cache-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }

    #[test]
    fn a_conversion_is_read_back_with_its_numbers() {
        let dir = scratch("round-trip");
        let path = dir.join("report-ab.md");
        let stored = CachedMention {
            format: "docx".to_string(),
            unit: "paragraph".to_string(),
            from: 2,
            to: 5,
            total: 9,
            clipped: false,
        };
        write_cached(&path, &stored, "<!-- docx: report.docx -->\n\nbody").expect("write");

        let (read, full) = read_cached(&path).expect("hit");
        assert_eq!(read, stored);
        // The header is not part of the text the prompt gets.
        assert!(full.starts_with("<!-- docx: report.docx -->"), "{full}");
        assert!(full.ends_with("body"), "{full}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_file_without_a_usable_header_is_a_miss() {
        let dir = scratch("legacy");
        let path = dir.join("old.md");

        // The shape the converters wrote before the read-through existed.
        std::fs::write(&path, "<!-- docx: a.docx -->\n\nbody").expect("write");
        assert!(read_cached(&path).is_none());

        // A corrupt header is a miss, not a panic.
        std::fs::write(&path, "<!-- mention not-json -->\n\nbody").expect("write");
        assert!(read_cached(&path).is_none());

        // A header with no text behind it is worth nothing.
        std::fs::write(
            &path,
            "<!-- mention {\"format\":\"docx\",\"unit\":\"paragraph\",\"from\":1,\"to\":1,\"total\":1,\"clipped\":false} -->\n\n   \n",
        )
        .expect("write");
        assert!(read_cached(&path).is_none());
        std::fs::remove_dir_all(&dir).ok();
    }
}
