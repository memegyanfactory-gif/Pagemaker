//! Fonts and shaping.
//!
//! Fonts are loaded once and live for the whole process (their bytes are leaked
//! into `'static`), which lets a `rustybuzz::Face` be stored without re-parsing.
//! Shaped words are cached by (font, text) so re-layout never re-shapes unchanged
//! text (LAY-10).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use rustybuzz::{Face, UnicodeBuffer};

/// Index of a font inside a [`FontBook`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontId(pub u16);

/// One shaped glyph, in font units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    pub id: u16,
    pub x_advance: i32,
    pub x_offset: i32,
    pub y_offset: i32,
    /// Byte offset of the source text this glyph came from.
    pub cluster: u32,
}

/// Result of shaping a piece of text with one font.
#[derive(Debug, Clone, PartialEq)]
pub struct Shaped {
    pub text: String,
    pub glyphs: Vec<Glyph>,
    /// Sum of advances, in font units.
    pub advance: i32,
}

/// Receives glyph outline commands (font units, y up).
pub trait OutlineSink {
    fn move_to(&mut self, x: f32, y: f32);
    fn line_to(&mut self, x: f32, y: f32);
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32);
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32);
    fn close(&mut self);
}

pub struct Font {
    pub name: String,
    pub data: &'static [u8],
    face: Face<'static>,
    pub units_per_em: u16,
    pub ascender: i16,
    pub descender: i16,
    pub cap_height: i16,
    pub x_height: i16,
}

impl std::fmt::Debug for Font {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Font").field("name", &self.name).finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontError(pub String);

impl std::fmt::Display for FontError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "font error: {}", self.0)
    }
}
impl std::error::Error for FontError {}

impl Font {
    /// Load a font from bytes. The bytes are kept for the life of the process.
    pub fn from_bytes(name: impl Into<String>, bytes: Vec<u8>) -> Result<Font, FontError> {
        let data: &'static [u8] = Box::leak(bytes.into_boxed_slice());
        let name = name.into();
        let face =
            Face::from_slice(data, 0).ok_or_else(|| FontError(format!("cannot parse {name}")))?;
        let upem = face.units_per_em() as u16;
        let ascender = face.ascender();
        let descender = face.descender();
        let cap_height = face.capital_height().unwrap_or((upem as f32 * 0.7) as i16);
        let x_height = face.x_height().unwrap_or((upem as f32 * 0.5) as i16);
        Ok(Font {
            name,
            data,
            face,
            units_per_em: upem,
            ascender,
            descender,
            cap_height,
            x_height,
        })
    }

    /// Shape `text` left-to-right with default OpenType features (kerning, ligatures).
    pub fn shape(&self, text: &str) -> Shaped {
        let mut buf = UnicodeBuffer::new();
        buf.push_str(text);
        let out = rustybuzz::shape(&self.face, &[], buf);
        let glyphs: Vec<Glyph> = out
            .glyph_infos()
            .iter()
            .zip(out.glyph_positions())
            .map(|(i, p)| Glyph {
                id: i.glyph_id as u16,
                x_advance: p.x_advance,
                x_offset: p.x_offset,
                y_offset: p.y_offset,
                cluster: i.cluster,
            })
            .collect();
        let advance = glyphs.iter().map(|g| g.x_advance).sum();
        Shaped {
            text: text.to_string(),
            glyphs,
            advance,
        }
    }

    /// Convert font units to points at a given size.
    pub fn to_pt(&self, units: i32, size: f64) -> f64 {
        units as f64 * size / self.units_per_em as f64
    }

    pub fn num_glyphs(&self) -> u16 {
        self.face.number_of_glyphs()
    }

    /// Default horizontal advance of a glyph, in font units.
    pub fn glyph_advance(&self, glyph: u16) -> u16 {
        self.face
            .glyph_hor_advance(rustybuzz::ttf_parser::GlyphId(glyph))
            .unwrap_or(0)
    }

    /// Font bounding box (x_min, y_min, x_max, y_max) in font units.
    pub fn bbox(&self) -> (i16, i16, i16, i16) {
        let r = self.face.global_bounding_box();
        (r.x_min, r.y_min, r.x_max, r.y_max)
    }

    pub fn italic_angle(&self) -> f32 {
        self.face.italic_angle()
    }

    pub fn is_italic(&self) -> bool {
        self.face.is_italic()
    }

    /// Outline of a glyph as path commands in font units (y up).
    pub fn outline(&self, glyph: u16, sink: &mut dyn OutlineSink) -> bool {
        struct Adapter<'a>(&'a mut dyn OutlineSink);
        impl rustybuzz::ttf_parser::OutlineBuilder for Adapter<'_> {
            fn move_to(&mut self, x: f32, y: f32) {
                self.0.move_to(x, y);
            }
            fn line_to(&mut self, x: f32, y: f32) {
                self.0.line_to(x, y);
            }
            fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
                self.0.quad_to(x1, y1, x, y);
            }
            fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
                self.0.curve_to(x1, y1, x2, y2, x, y);
            }
            fn close(&mut self) {
                self.0.close();
            }
        }
        self.face
            .outline_glyph(rustybuzz::ttf_parser::GlyphId(glyph), &mut Adapter(sink))
            .is_some()
    }
}

/// All fonts used by a document plus a shared shaping cache.
#[derive(Default)]
pub struct FontBook {
    fonts: Vec<Font>,
    cache: Mutex<HashMap<(FontId, String), Arc<Shaped>>>,
}

impl std::fmt::Debug for FontBook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.fonts.iter().map(|x| &x.name))
            .finish()
    }
}

impl FontBook {
    pub fn add(&mut self, font: Font) -> FontId {
        self.fonts.push(font);
        FontId((self.fonts.len() - 1) as u16)
    }

    pub fn get(&self, id: FontId) -> &Font {
        &self.fonts[id.0 as usize]
    }

    pub fn iter(&self) -> impl Iterator<Item = (FontId, &Font)> {
        self.fonts
            .iter()
            .enumerate()
            .map(|(i, f)| (FontId(i as u16), f))
    }

    /// Shape with caching. Safe to call from several threads.
    pub fn shape(&self, id: FontId, text: &str) -> Arc<Shaped> {
        let key = (id, text.to_string());
        if let Some(s) = self.cache.lock().expect("cache lock").get(&key) {
            return s.clone();
        }
        let shaped = Arc::new(self.get(id).shape(text));
        self.cache
            .lock()
            .expect("cache lock")
            .insert(key, shaped.clone());
        shaped
    }

    pub fn cache_len(&self) -> usize {
        self.cache.lock().expect("cache lock").len()
    }
}

/// The fonts used by the Phase 0 spikes: regular, italic and bold of one family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Family {
    pub regular: FontId,
    pub italic: FontId,
    pub bold: FontId,
}

impl Family {
    pub fn pick(&self, italic: bool, bold: bool) -> FontId {
        match (italic, bold) {
            (_, true) => self.bold,
            (true, false) => self.italic,
            _ => self.regular,
        }
    }
}

fn load_asset(file: &str) -> Result<Font, FontError> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/fonts")
        .join(file);
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        // Installed builds keep fonts next to the executable.
        Err(_) => std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.join("fonts").join(file)))
            .and_then(|p| std::fs::read(p).ok())
            .ok_or_else(|| FontError(format!("{}: not found", path.display())))?,
    };
    Font::from_bytes(file.trim_end_matches(".ttf"), bytes)
}

fn load_family(
    book: &mut FontBook,
    regular: &str,
    italic: &str,
    bold: &str,
) -> Result<Family, FontError> {
    Ok(Family {
        regular: book.add(load_asset(regular)?),
        italic: book.add(load_asset(italic)?),
        bold: book.add(load_asset(bold)?),
    })
}

/// Load the bundled Source Serif 4 family from `assets/fonts` in the repository.
pub fn load_bundled_serif(book: &mut FontBook) -> Result<Family, FontError> {
    load_family(
        book,
        "source-serif-4-400-normal.ttf",
        "source-serif-4-400-italic.ttf",
        "source-serif-4-600-normal.ttf",
    )
}

/// The three bundled families: serif (body), sans (headings, reports), mono (code).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Faces {
    pub serif: Family,
    pub sans: Family,
    pub mono: Family,
}

/// Load every bundled family (TYPO-01: open-licence default set).
pub fn load_bundled(book: &mut FontBook) -> Result<Faces, FontError> {
    Ok(Faces {
        serif: load_bundled_serif(book)?,
        sans: load_family(
            book,
            "inter-400-normal.ttf",
            "inter-400-italic.ttf",
            "inter-600-normal.ttf",
        )?,
        mono: load_family(
            book,
            "jetbrains-mono-400-normal.ttf",
            "jetbrains-mono-400-italic.ttf",
            "jetbrains-mono-700-normal.ttf",
        )?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> (FontBook, Family) {
        let mut b = FontBook::default();
        let f = load_bundled_serif(&mut b).unwrap();
        (b, f)
    }

    #[test]
    fn shapes_and_caches() {
        let (b, f) = book();
        let a = b.shape(f.regular, "Hello");
        let again = b.shape(f.regular, "Hello");
        assert!(Arc::ptr_eq(&a, &again));
        assert_eq!(b.cache_len(), 1);
        assert_eq!(a.glyphs.len(), 5);
        assert!(a.advance > 0);
    }

    #[test]
    fn kerning_is_applied() {
        // "AV" is a classic kerning pair; shaped together it is narrower than apart.
        let (b, f) = book();
        let pair = b.shape(f.regular, "AV").advance;
        let apart = b.shape(f.regular, "A").advance + b.shape(f.regular, "V").advance;
        assert!(pair < apart, "pair {pair} apart {apart}");
    }

    #[test]
    fn metrics_look_sane() {
        let (b, f) = book();
        let font = b.get(f.regular);
        assert!(font.ascender > 0 && font.descender < 0);
        assert!(font.cap_height > font.x_height);
        assert!((font.to_pt(font.units_per_em as i32, 12.0) - 12.0).abs() < 1e-9);
    }
}
