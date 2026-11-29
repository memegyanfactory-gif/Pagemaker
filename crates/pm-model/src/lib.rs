//! Document model shared by every crate: units, page setup and the semantic
//! story tree (see `docs/architecture.md`).

pub mod doc;
pub mod page;
pub mod units;

pub use units::{parse_length, Pt, Unit};
