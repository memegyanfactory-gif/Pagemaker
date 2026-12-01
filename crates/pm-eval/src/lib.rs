//! Evaluation harness for the import pipeline (TEST-01, TEST-02, TEST-06,
//! TEST-07, TEST-08).
//!
//! We may not ship third-party documents, so the corpus is *generated*: a
//! seeded generator ([`truth`]) builds semantic documents with known structure
//! — headings 1–4, paragraphs with emphasis, nested bulleted and numbered
//! lists, tables with header rows, footnotes, figures with captions, code and
//! quotes — and [`emit`] writes each one as styled DOCX, hand-formatted DOCX,
//! Markdown, plain text and PDF (laid out by `pm-layout` at several page sizes
//! and column counts, exported by `pm-pdf`, with folios and running heads).
//!
//! [`metrics`] compares what an importer produced with the ground truth;
//! [`eval`] runs the corpus and prints the per-format table that
//! `docs/eval.md` records (`cargo run -p pm-eval --release --example report`).
//! [`matrix`] lays every document out at eight page sizes and checks the
//! result; [`fuzz`] mutates sources and feeds them back to the importers.

pub mod corpus;
pub mod emit;
pub mod eval;
pub mod fuzz;
pub mod lexicon;
pub mod manuscript;
pub mod matrix;
pub mod metrics;
pub mod perf;
pub mod rng;
pub mod truth;
