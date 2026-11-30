//! Text: fonts and shaping, hyphenation, smart punctuation and the paragraph composer.
pub mod compose;
pub mod font;
pub mod lang;
pub mod paragraph;
pub mod smart;

pub use smart::smart_punctuation;
