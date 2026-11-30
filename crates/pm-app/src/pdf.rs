//! PDF import entry point (pure-Rust `pm-pdfin`).

use pm_model::doc::StyleSheet;
use pm_model::import::{ImportError, Imported};
use pm_model::page::PageSetup;

pub fn import(
    bytes: &[u8],
    name: &str,
    setup: PageSetup,
    styles: StyleSheet,
) -> Result<Imported, ImportError> {
    pm_pdfin::import_pdf(bytes, name, setup, styles)
}
