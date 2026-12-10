//! Document importers (Phase 1, IMP-02..IMP-12, IMP-26, IMP-28).
//!
//! [`sniff`] detects the format from the bytes (IMP-02); [`import`] turns a file
//! into a one-story [`Document`](pm_model::doc::Document) with provenance on every
//! block and an [`ImportReport`](pm_model::import::ImportReport). All importers
//! are rules-only (IMP-26): they never call out to a model, and they flag the
//! blocks they are unsure about for the semantic pass and the review panel.
//!
//! The guiding rule is **never lose text**: every character of body text in the
//! source ends up in the document (body, table cells, notes, figure alt text or
//! page furniture).
//!
//! | Format | Reader |
//! |---|---|
//! | DOCX | in-house OOXML reader (`zip` + `quick-xml`), IMP-03..IMP-10 |
//! | Markdown | `pulldown-cmark`, IMP-11 |
//! | Plain text | encoding detection and paragraph rules, IMP-12 |
//! | ODT | `content.xml` reader |
//! | RTF | minimal in-house tokenizer |
//! | HTML | tolerant tag scanner |
//! | Images | one figure block |
//! | PDF | handled by `pm-pdfin` (returns an error here) |

mod common;
pub mod consistency;
mod docx;
mod html;
mod image;
pub mod manuscript;
mod markdown;
mod odt;
mod rtf;
pub mod suggest;
mod text;
mod xml;

use std::path::Path;

use pm_model::doc::StyleSheet;
use pm_model::import::{ImportError, Imported, SourceKind};
use pm_model::page::PageSetup;

use common::{extension, Package};

/// Detect the format of a file by its content (IMP-02). The extension is only used
/// to tell Markdown from plain text (and HTML saved without a doctype).
pub fn sniff(bytes: &[u8], file_name: &str) -> Option<SourceKind> {
    let ext = extension(file_name);
    if bytes.starts_with(b"PK\x03\x04") {
        let mut pkg = Package::open(bytes).ok()?;
        if docx::is_docx(&pkg) {
            return Some(SourceKind::Docx);
        }
        if odt::is_odt(&mut pkg) {
            return Some(SourceKind::Odt);
        }
        return None;
    }
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        return Some(SourceKind::Doc);
    }
    if bytes[..bytes.len().min(1024)]
        .windows(5)
        .any(|w| w == b"%PDF-")
    {
        return Some(SourceKind::Pdf);
    }
    if image::is_image(bytes, &ext) {
        return Some(SourceKind::Image);
    }
    let head = text::decode(&bytes[..bytes.len().min(8192)]).0;
    let trimmed = head.trim_start();
    if trimmed.starts_with("{\\rtf") {
        return Some(SourceKind::Rtf);
    }
    if !text::looks_like_text(bytes) {
        return None;
    }
    let lower = trimmed
        .get(..trimmed.len().min(1024))
        .unwrap_or(trimmed)
        .to_ascii_lowercase();
    if lower.starts_with("<!doctype html")
        || lower.starts_with("<html")
        || (lower.starts_with('<') && (lower.contains("<html") || lower.contains("<body")))
        || (matches!(ext.as_str(), "htm" | "html" | "xhtml") && lower.starts_with('<'))
    {
        return Some(SourceKind::Html);
    }
    match ext.as_str() {
        "md" | "markdown" | "mdown" | "mkd" | "mdwn" => Some(SourceKind::Markdown),
        "txt" | "text" => Some(SourceKind::Text),
        _ if markdown::looks_like_markdown(&head) => Some(SourceKind::Markdown),
        _ => Some(SourceKind::Text),
    }
}

/// Import a file into a new document. Formats are detected with [`sniff`].
pub fn import(
    bytes: &[u8],
    file_name: &str,
    setup: PageSetup,
    styles: StyleSheet,
) -> Result<Imported, ImportError> {
    import_with_base(bytes, file_name, setup, styles, None)
}

/// Like [`import`], with the directory the file came from so that Markdown and
/// HTML images referenced by relative path can be embedded.
pub fn import_with_base(
    bytes: &[u8],
    file_name: &str,
    setup: PageSetup,
    styles: StyleSheet,
    base_dir: Option<&Path>,
) -> Result<Imported, ImportError> {
    let kind = sniff(bytes, file_name).ok_or_else(|| {
        ImportError(format!(
            "{file_name}: unrecognised or unsupported file type"
        ))
    })?;
    match kind {
        SourceKind::Docx => docx::import(bytes, file_name, setup, styles),
        SourceKind::Markdown => markdown::import(bytes, file_name, setup, styles, base_dir),
        SourceKind::Text => text::import(bytes, file_name, setup, styles),
        SourceKind::Odt => odt::import(bytes, file_name, setup, styles),
        SourceKind::Rtf => rtf::import(bytes, file_name, setup, styles),
        SourceKind::Html => html::import(bytes, file_name, setup, styles, base_dir),
        SourceKind::Image => image::import(bytes, file_name, setup, styles),
        SourceKind::Pdf => Err(ImportError("pdf handled by pm-pdfin".into())),
        SourceKind::Doc => Err(ImportError(
            "legacy Word .doc files need conversion: save the file as .docx in Word, \
             or install the optional LibreOffice import component (planned, IMP-30)"
                .into(),
        )),
    }
}
