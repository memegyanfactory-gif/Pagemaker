//! Document model shared by every crate: units, page setup and the semantic
//! story tree (see `docs/architecture.md`).

pub mod doc;
pub mod edit;
pub mod import;
pub mod items;
pub mod manuscript;
pub mod page;
pub mod stylepack;
pub mod templates;
pub mod units;

pub use units::{parse_length, Pt, Unit};
