//! Emitters: one ground-truth [`Document`](pm_model::doc::Document) → source
//! files in every format the importers read.

pub mod docx;
pub mod markdown;
pub mod pdf;
pub mod text;
