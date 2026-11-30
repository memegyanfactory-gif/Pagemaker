//! PDF import entry point (wired to `pm-pdfin`).

use pm_model::doc::StyleSheet;
use pm_model::import::{ImportError, Imported};
use pm_model::page::PageSetup;

pub fn import(
    _bytes: &[u8],
    _name: &str,
    _setup: PageSetup,
    _styles: StyleSheet,
) -> Result<Imported, ImportError> {
    Err(ImportError(
        "PDF import is still being finished in this build".into(),
    ))
}
