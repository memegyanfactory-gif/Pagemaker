//! Types shared by every importer (IMP-02, IMP-28) and the AI semantic pass.

use serde::{Deserialize, Serialize};

use crate::doc::{BlockId, Document};

/// Detected source format (IMP-02: by content, not extension).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceKind {
    Docx,
    Pdf,
    Markdown,
    Text,
    Rtf,
    Odt,
    Doc,
    Html,
    Image,
}

/// A block whose role the importer is unsure about, for the semantic pass and
/// the import review panel (IMP-10, IMP-25).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Flag {
    pub block: BlockId,
    /// Why it was flagged, e.g. "bold one-line paragraph looks like a heading".
    pub reason: String,
}

/// What an import produced (IMP-28).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ImportReport {
    pub headings: usize,
    pub paragraphs: usize,
    pub list_items: usize,
    pub tables: usize,
    pub figures: usize,
    pub notes: usize,
    /// Pages of the source that have no text layer and need OCR (IMP-20).
    pub image_only_pages: Vec<u32>,
    /// Human-readable warnings (missing fonts, low-res images, unsupported content).
    pub warnings: Vec<String>,
    /// Blocks the rules were unsure about.
    pub flags: Vec<Flag>,
}

impl ImportReport {
    /// Recount the block statistics from a document.
    pub fn count(&mut self, doc: &Document) {
        use crate::doc::Role;
        self.headings = 0;
        self.paragraphs = 0;
        self.list_items = 0;
        self.tables = 0;
        self.figures = 0;
        for b in doc.stories.iter().flat_map(|s| s.blocks.iter()) {
            match b.role {
                Role::Heading(_) => self.headings += 1,
                Role::Paragraph | Role::BlockQuote | Role::Code | Role::Caption => {
                    self.paragraphs += 1
                }
                Role::ListItem { .. } => self.list_items += 1,
                Role::Table => self.tables += 1,
                Role::Figure => self.figures += 1,
                Role::PageBreak | Role::SceneBreak => {}
            }
        }
        self.notes = doc.notes.len();
    }

    /// One-line summary for the status bar.
    pub fn summary(&self) -> String {
        let mut parts = vec![
            format!("{} headings", self.headings),
            format!("{} paragraphs", self.paragraphs),
        ];
        for (n, what) in [
            (self.list_items, "list items"),
            (self.tables, "tables"),
            (self.figures, "images"),
            (self.notes, "notes"),
        ] {
            if n > 0 {
                parts.push(format!("{n} {what}"));
            }
        }
        parts.join(" · ")
    }
}

/// Result of importing one file.
#[derive(Debug, Clone)]
pub struct Imported {
    pub doc: Document,
    pub kind: SourceKind,
    pub report: ImportReport,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportError(pub String);

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ImportError {}
