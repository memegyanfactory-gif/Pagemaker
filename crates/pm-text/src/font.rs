//! Fonts and shaping.
//!
//! Fonts are loaded once and live for the whole process (their bytes are leaked
//! into `'static`), which lets a `rustybuzz::Face` be stored without re-parsing.
//! Shaped words are cached by (font, options, text) so re-layout never re-shapes
//! unchanged text (LAY-10).
//!
//! Shaping uses rustybuzz with HarfBuzz's default features, so kerning (`kern`),
//! standard and contextual ligatures (`liga`, `clig`) and contextual alternates
//! (`calt`) are on (TYPO-07). [`Features`] adds small caps and old-style figures;
//! [`ShapeOpts::tracking`] adds letter spacing to the advances (TYPO-02), so line
//! breaking, the screen and the PDF all see the same widths.
//!
//! Installed fonts are found with `fontdb` ([`FontDatabase`]) and loaded into the
//! book on demand under their family name ([`FontBook::load_family`], TYPO-01).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use rustybuzz::{Face, UnicodeBuffer};

/// Index of a font inside a [`FontBook`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontId(pub u16);

/// Optional OpenType features on top of the defaults (TYPO-07).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub struct Features(pub u8);

impl Features {
    pub const NONE: Features = Features(0);
    /// `smcp`: lowercase letters as small capitals.
    pub const SMALL_CAPS: Features = Features(1);
    /// `onum`: old-style (lowercase) figures.
    pub const OLDSTYLE_FIGURES: Features = Features(2);

    pub fn contains(self, other: Features) -> bool {
        self.0 & other.0 == other.0 && other.0 != 0
    }

    pub fn with(self, other: Features) -> Features {
        Features(self.0 | other.0)
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Shaping options beyond the font and text.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ShapeOpts {
    /// Letter spacing in thousandths of an em, added after every cluster.
    pub tracking: f64,
    pub features: Features,
}

impl ShapeOpts {
    pub const PLAIN: ShapeOpts = ShapeOpts {
        tracking: 0.0,
        features: Features::NONE,
    };
}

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
    /// GSUB feature tags present in the font (e.g. `smcp`, `onum`).
    gsub_features: Vec<[u8; 4]>,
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
        Font::from_bytes_index(name, bytes, 0)
    }

    /// Load face `index` of a font file. Faces of a collection (`.ttc`) are copied
    /// out into a stand-alone font first, so `data` is always a single sfnt that
    /// can be embedded in a PDF as is.
    pub fn from_bytes_index(
        name: impl Into<String>,
        bytes: Vec<u8>,
        index: u32,
    ) -> Result<Font, FontError> {
        let name = name.into();
        let bytes = if bytes.starts_with(b"ttcf") {
            extract_face(&bytes, index)
                .ok_or_else(|| FontError(format!("{name}: no face {index} in collection")))?
        } else {
            bytes
        };
        let data: &'static [u8] = Box::leak(bytes.into_boxed_slice());
        let face =
            Face::from_slice(data, 0).ok_or_else(|| FontError(format!("cannot parse {name}")))?;
        let upem = face.units_per_em() as u16;
        let ascender = face.ascender();
        let descender = face.descender();
        let cap_height = face.capital_height().unwrap_or((upem as f32 * 0.7) as i16);
        let x_height = face.x_height().unwrap_or((upem as f32 * 0.5) as i16);
        let mut gsub_features: Vec<[u8; 4]> = face
            .tables()
            .gsub
            .map(|g| g.features.into_iter().map(|f| f.tag.to_bytes()).collect())
            .unwrap_or_default();
        gsub_features.sort_unstable();
        gsub_features.dedup();
        Ok(Font {
            name,
            data,
            face,
            units_per_em: upem,
            ascender,
            descender,
            cap_height,
            x_height,
            gsub_features,
        })
    }

    /// Whether the font maps a character to a glyph.
    pub fn has_char(&self, c: char) -> bool {
        self.face.glyph_index(c).is_some()
    }

    /// Whether the font's GSUB table has a feature, e.g. `b"smcp"`.
    pub fn has_feature(&self, tag: &[u8; 4]) -> bool {
        self.gsub_features.binary_search(tag).is_ok()
    }

    /// True for PostScript-flavoured (CFF) outlines. PDF embedding of these needs
    /// `FontFile3`/`OpenType` instead of `FontFile2`.
    pub fn is_cff(&self) -> bool {
        self.data.starts_with(b"OTTO")
    }

    /// Shape `text` left-to-right with default OpenType features (kerning, ligatures).
    pub fn shape(&self, text: &str) -> Shaped {
        self.shape_with(text, &ShapeOpts::PLAIN)
    }

    /// Shape with extra features and tracking.
    pub fn shape_with(&self, text: &str, opts: &ShapeOpts) -> Shaped {
        let mut buf = UnicodeBuffer::new();
        buf.push_str(text);
        let tag = rustybuzz::ttf_parser::Tag::from_bytes;
        let mut feats = Vec::new();
        if opts.features.contains(Features::SMALL_CAPS) {
            feats.push(rustybuzz::Feature::new(tag(b"smcp"), 1, ..));
        }
        if opts.features.contains(Features::OLDSTYLE_FIGURES) {
            feats.push(rustybuzz::Feature::new(tag(b"onum"), 1, ..));
        }
        let track = self.tracking_units(opts.tracking);
        if track != 0 {
            // As in CSS letter-spacing: optional ligatures would leave uneven gaps.
            feats.push(rustybuzz::Feature::new(tag(b"liga"), 0, ..));
            feats.push(rustybuzz::Feature::new(tag(b"clig"), 0, ..));
        }
        let out = rustybuzz::shape(&self.face, &feats, buf);
        let mut glyphs: Vec<Glyph> = out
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
        if track != 0 {
            // Add the spacing once per cluster (after its last glyph), so marks
            // stay on their base letter.
            for i in 0..glyphs.len() {
                let last = glyphs
                    .get(i + 1)
                    .is_none_or(|n| n.cluster != glyphs[i].cluster);
                if last {
                    glyphs[i].x_advance += track;
                }
            }
        }
        let advance = glyphs.iter().map(|g| g.x_advance).sum();
        Shaped {
            text: text.to_string(),
            glyphs,
            advance,
        }
    }

    /// Tracking (thousandths of an em) in font units.
    pub fn tracking_units(&self, tracking: f64) -> i32 {
        (tracking * self.units_per_em as f64 / 1000.0).round() as i32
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

/// Shaping cache key: (font, tracking in font units, features, text).
type ShapeKey = (FontId, i32, Features, String);

/// All fonts used by a document plus a shared shaping cache.
#[derive(Default)]
pub struct FontBook {
    fonts: Vec<Font>,
    cache: Mutex<HashMap<ShapeKey, Arc<Shaped>>>,
    /// Families registered by name (lower-case key) → (display name, family).
    named: HashMap<String, (String, Family)>,
    /// Faces already loaded from a database: (source key, face index) → font.
    loaded: HashMap<(String, u32), FontId>,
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
        self.shape_with(id, text, &ShapeOpts::PLAIN)
    }

    /// Shape with features and tracking, with caching.
    pub fn shape_with(&self, id: FontId, text: &str, opts: &ShapeOpts) -> Arc<Shaped> {
        let font = self.get(id);
        let key = (
            id,
            font.tracking_units(opts.tracking),
            opts.features,
            text.to_string(),
        );
        if let Some(s) = self.cache.lock().expect("cache lock").get(&key) {
            return s.clone();
        }
        let shaped = Arc::new(font.shape_with(text, opts));
        self.cache
            .lock()
            .expect("cache lock")
            .insert(key, shaped.clone());
        shaped
    }

    pub fn cache_len(&self) -> usize {
        self.cache.lock().expect("cache lock").len()
    }

    /// Make a family available under `name` (case-insensitive), e.g. a bundled
    /// family under its real name or a family loaded from a project folder.
    pub fn register_family(&mut self, name: &str, family: Family) {
        self.named.insert(
            name.trim().to_lowercase(),
            (name.trim().to_string(), family),
        );
    }

    /// A family registered or loaded under `name` (case-insensitive).
    pub fn family(&self, name: &str) -> Option<Family> {
        self.named.get(&name.trim().to_lowercase()).map(|(_, f)| *f)
    }

    /// Names of every family registered in this book, sorted.
    pub fn family_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.named.values().map(|(n, _)| n.clone()).collect();
        v.sort_by_key(|n| n.to_lowercase());
        v
    }

    /// Family names of all installed fonts (TYPO-01), sorted, for a font picker.
    /// The first call scans the system font folders (can take a few hundred ms;
    /// call it off the UI thread).
    pub fn system_families() -> Vec<String> {
        FontDatabase::system().families()
    }

    /// Load an installed family into the book (once) and register it under
    /// `name`. Missing styles fall back: italic → regular, bold → regular.
    /// `None` when no installed family has that name.
    pub fn load_family(&mut self, name: &str) -> Option<Family> {
        if let Some(f) = self.family(name) {
            return Some(f);
        }
        self.load_family_from(FontDatabase::system(), name)
    }

    /// Like [`FontBook::load_family`] but from a given database (tests, project fonts).
    pub fn load_family_from(&mut self, db: &FontDatabase, name: &str) -> Option<Family> {
        if let Some(f) = self.family(name) {
            return Some(f);
        }
        let faces = db.faces_of(name);
        if faces.is_empty() {
            return None;
        }
        let pick = |italic: bool, weight: u16, min_weight: u16| {
            faces
                .iter()
                .filter(|f| (f.style != fontdb::Style::Normal) == italic)
                .filter(|f| f.weight.0 >= min_weight)
                .min_by_key(|f| {
                    (
                        f.stretch != fontdb::Stretch::Normal,
                        (f.weight.0 as i32 - weight as i32).abs(),
                        // Prefer the heavier of two equally distant weights for bold.
                        u16::MAX - f.weight.0,
                    )
                })
                .copied()
        };
        let regular_face = pick(false, 400, 0).or_else(|| pick(true, 400, 0))?;
        let regular = self.load_face(db, regular_face)?;
        let italic = pick(true, 400, 0)
            .and_then(|f| self.load_face(db, f))
            .unwrap_or(regular);
        let bold = pick(false, 700, 600)
            .and_then(|f| self.load_face(db, f))
            .unwrap_or(regular);
        let family = Family {
            regular,
            italic,
            bold,
        };
        // Register under the font's own spelling of the name.
        let canonical = regular_face
            .families
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name.trim()))
            .map(|(n, _)| n.clone())
            .unwrap_or_else(|| name.trim().to_string());
        self.register_family(&canonical, family);
        Some(family)
    }

    fn load_face(&mut self, db: &FontDatabase, face: &fontdb::FaceInfo) -> Option<FontId> {
        let key = match &face.source {
            fontdb::Source::File(p) => p.to_string_lossy().into_owned(),
            _ => format!("mem:{}", face.post_script_name),
        };
        if let Some(id) = self.loaded.get(&(key.clone(), face.index)) {
            return Some(*id);
        }
        let bytes = db.db.with_face_data(face.id, |data, _| data.to_vec())?;
        let name = if face.post_script_name.is_empty() {
            face.families
                .first()
                .map(|f| f.0.clone())
                .unwrap_or_default()
        } else {
            face.post_script_name.clone()
        };
        let font = Font::from_bytes_index(name, bytes, face.index).ok()?;
        let id = self.add(font);
        self.loaded.insert((key, face.index), id);
        Some(id)
    }
}

/// An index of font files (no font data kept in memory): the installed fonts
/// ([`FontDatabase::system`]) or a given set of files and folders.
pub struct FontDatabase {
    db: fontdb::Database,
}

impl std::fmt::Debug for FontDatabase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FontDatabase({} faces)", self.db.len())
    }
}

impl Default for FontDatabase {
    fn default() -> Self {
        FontDatabase::new()
    }
}

impl FontDatabase {
    /// An empty database.
    pub fn new() -> FontDatabase {
        FontDatabase {
            db: fontdb::Database::new(),
        }
    }

    /// The installed fonts, scanned once per process.
    pub fn system() -> &'static FontDatabase {
        static SYSTEM: OnceLock<FontDatabase> = OnceLock::new();
        SYSTEM.get_or_init(|| {
            let mut db = fontdb::Database::new();
            db.load_system_fonts();
            FontDatabase { db }
        })
    }

    /// Add one font file (`.ttf`, `.otf`, `.ttc`).
    pub fn load_file(&mut self, path: impl AsRef<std::path::Path>) -> Result<(), FontError> {
        self.db
            .load_font_file(path.as_ref())
            .map_err(|e| FontError(format!("{}: {e}", path.as_ref().display())))
    }

    /// Add every font in a folder, recursively (e.g. a project's `fonts` folder).
    pub fn load_dir(&mut self, dir: impl AsRef<std::path::Path>) {
        self.db.load_fonts_dir(dir);
    }

    /// Number of faces indexed.
    pub fn len(&self) -> usize {
        self.db.len()
    }

    pub fn is_empty(&self) -> bool {
        self.db.is_empty()
    }

    /// Family names (first, normally English, name of each face), sorted and unique.
    pub fn families(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .db
            .faces()
            .filter_map(|f| f.families.first().map(|n| n.0.clone()))
            .filter(|n| !n.is_empty() && !n.starts_with('.'))
            .collect();
        v.sort_by_key(|n| n.to_lowercase());
        v.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        v
    }

    /// Styles available for a family, as (weight, italic) pairs, sorted.
    pub fn styles(&self, name: &str) -> Vec<(u16, bool)> {
        let mut v: Vec<(u16, bool)> = self
            .faces_of(name)
            .iter()
            .map(|f| (f.weight.0, f.style != fontdb::Style::Normal))
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    fn faces_of(&self, name: &str) -> Vec<&fontdb::FaceInfo> {
        let name = name.trim();
        self.db
            .faces()
            .filter(|f| f.families.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)))
            .collect()
    }
}

/// Copy face `index` of a TrueType/OpenType collection into a stand-alone font.
fn extract_face(data: &[u8], index: u32) -> Option<Vec<u8>> {
    let u32_at = |o: usize| -> Option<u32> {
        Some(u32::from_be_bytes(data.get(o..o + 4)?.try_into().ok()?))
    };
    let u16_at = |o: usize| -> Option<u16> {
        Some(u16::from_be_bytes(data.get(o..o + 2)?.try_into().ok()?))
    };
    let num_fonts = u32_at(8)?;
    if index >= num_fonts {
        return None;
    }
    let dir = u32_at(12 + 4 * index as usize)? as usize;
    let num_tables = u16_at(dir + 4)? as usize;
    let header_len = 12 + 16 * num_tables;
    let mut out = Vec::with_capacity(header_len);
    out.extend_from_slice(data.get(dir..dir + 12)?);
    let mut tables = Vec::with_capacity(num_tables);
    let mut offset = header_len;
    for t in 0..num_tables {
        let rec = dir + 12 + 16 * t;
        let tag = data.get(rec..rec + 4)?;
        let checksum = u32_at(rec + 4)?;
        let src = u32_at(rec + 8)? as usize;
        let len = u32_at(rec + 12)? as usize;
        let body = data.get(src..src + len)?;
        out.extend_from_slice(tag);
        out.extend_from_slice(&checksum.to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(len as u32).to_be_bytes());
        tables.push(body);
        offset += len.div_ceil(4) * 4;
    }
    for body in tables {
        out.extend_from_slice(body);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    Some(out)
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

/// The repository's bundled font folder (development builds).
pub fn bundled_fonts_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts")
}

fn load_asset(file: &str) -> Result<Font, FontError> {
    let path = bundled_fonts_dir().join(file);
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

/// Names the bundled families are registered under in the book.
pub const BUNDLED_SERIF: &str = "Source Serif 4";
pub const BUNDLED_SANS: &str = "Inter";
pub const BUNDLED_MONO: &str = "JetBrains Mono";

/// Load every bundled family (TYPO-01: open-licence default set). They are also
/// registered by name ([`BUNDLED_SERIF`], …) so styles can name them.
pub fn load_bundled(book: &mut FontBook) -> Result<Faces, FontError> {
    let faces = load_bundled_faces(book)?;
    book.register_family(BUNDLED_SERIF, faces.serif);
    book.register_family(BUNDLED_SANS, faces.sans);
    book.register_family(BUNDLED_MONO, faces.mono);
    Ok(faces)
}

fn load_bundled_faces(book: &mut FontBook) -> Result<Faces, FontError> {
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
    fn tracking_widens_every_cluster() {
        let (b, f) = book();
        let plain = b.shape(f.regular, "Tracking");
        let opts = ShapeOpts {
            tracking: 100.0,
            ..ShapeOpts::PLAIN
        };
        let wide = b.shape_with(f.regular, "Tracking", &opts);
        let upem = b.get(f.regular).units_per_em as i32;
        assert_eq!(wide.glyphs.len(), plain.glyphs.len());
        let per = upem / 10;
        assert_eq!(
            wide.advance - plain.advance,
            per * plain.glyphs.len() as i32
        );
        // Cached separately from the plain shaping.
        assert_eq!(b.cache_len(), 2);
        // Negative tracking tightens.
        let tight = b.shape_with(
            f.regular,
            "Tracking",
            &ShapeOpts {
                tracking: -20.0,
                ..ShapeOpts::PLAIN
            },
        );
        assert!(tight.advance < plain.advance);
    }

    #[test]
    fn default_features_are_on() {
        let (b, f) = book();
        let font = b.get(f.regular);
        for tag in [b"kern", b"liga"] {
            let gpos_or_gsub = font.has_feature(tag)
                || font
                    .face
                    .tables()
                    .gpos
                    .is_some_and(|g| g.features.into_iter().any(|x| x.tag.to_bytes() == *tag));
            assert!(gpos_or_gsub, "{}", String::from_utf8_lossy(tag));
        }
        // Standard ligature: "fi" becomes one glyph unless tracking is applied.
        assert_eq!(b.shape(f.regular, "fi").glyphs.len(), 1);
        let tracked = b.shape_with(
            f.regular,
            "fi",
            &ShapeOpts {
                tracking: 50.0,
                ..ShapeOpts::PLAIN
            },
        );
        assert_eq!(tracked.glyphs.len(), 2);
    }

    #[test]
    fn small_caps_and_oldstyle_features() {
        let (b, f) = book();
        let font = b.get(f.regular);
        let sc = ShapeOpts {
            features: Features::SMALL_CAPS,
            ..ShapeOpts::PLAIN
        };
        let on = ShapeOpts {
            features: Features::OLDSTYLE_FIGURES,
            ..ShapeOpts::PLAIN
        };
        if font.has_feature(b"smcp") {
            assert_ne!(
                b.shape(f.regular, "abc").glyphs[0].id,
                b.shape_with(f.regular, "abc", &sc).glyphs[0].id
            );
        }
        if font.has_feature(b"onum") {
            assert_ne!(
                b.shape(f.regular, "1984").glyphs[0].id,
                b.shape_with(f.regular, "1984", &on).glyphs[0].id
            );
        }
        assert!(Features::SMALL_CAPS
            .with(Features::OLDSTYLE_FIGURES)
            .contains(Features::OLDSTYLE_FIGURES));
        assert!(!Features::NONE.contains(Features::NONE));
    }

    #[test]
    fn families_by_name_from_a_database() {
        // Deterministic: a database of the bundled files, never the machine's fonts.
        let mut db = FontDatabase::new();
        for f in [
            "inter-400-normal.ttf",
            "inter-400-italic.ttf",
            "inter-600-normal.ttf",
            "inter-700-normal.ttf",
            "inter-500-normal.ttf",
            "jetbrains-mono-400-normal.ttf",
        ] {
            db.load_file(bundled_fonts_dir().join(f)).unwrap();
        }
        assert_eq!(db.families(), vec!["Inter", "JetBrains Mono"]);
        assert!(db.styles("inter").contains(&(400, true)));

        let mut b = FontBook::default();
        let inter = b.load_family_from(&db, "inter").unwrap();
        assert_ne!(inter.regular, inter.italic);
        assert_ne!(inter.regular, inter.bold);
        assert!(b.get(inter.italic).is_italic());
        // Bold is the 700 face, not 500 or 600.
        let bold_name = b.get(inter.bold).name.clone();
        assert!(
            bold_name.contains("Bold") && !bold_name.contains("Semi"),
            "{bold_name}"
        );
        // Loading again reuses the registration; loads nothing new.
        let n = b.iter().count();
        assert_eq!(b.load_family_from(&db, "Inter"), Some(inter));
        assert_eq!(b.iter().count(), n);
        assert_eq!(b.family("INTER"), Some(inter));

        // Only a regular face: italic and bold fall back to it.
        let mono = b.load_family_from(&db, "JetBrains Mono").unwrap();
        assert_eq!(mono.italic, mono.regular);
        assert_eq!(mono.bold, mono.regular);

        assert_eq!(b.load_family_from(&db, "No Such Font"), None);
        assert_eq!(b.family_names(), vec!["Inter", "JetBrains Mono"]);
    }

    /// Machine-dependent smoke test: `cargo test -p pm-text -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn system_fonts_smoke() {
        let t = std::time::Instant::now();
        let names = FontBook::system_families();
        eprintln!("{} families in {:?}", names.len(), t.elapsed());
        let mut b = FontBook::default();
        let mut loaded = 0;
        let mut with_smcp = 0;
        for n in names.iter().take(60) {
            if let Some(f) = b.load_family(n) {
                assert!(b.shape(f.regular, "Hamburgefonstiv").advance > 0, "{n}");
                loaded += 1;
                if b.get(f.regular).has_feature(b"smcp") {
                    let sc = ShapeOpts {
                        features: Features::SMALL_CAPS,
                        ..ShapeOpts::PLAIN
                    };
                    let a = b.shape(f.regular, "abc");
                    let s = b.shape_with(f.regular, "abc", &sc);
                    assert_ne!(a.glyphs[0].id, s.glyphs[0].id, "{n}: smcp had no effect");
                    with_smcp += 1;
                }
            }
        }
        eprintln!(
            "loaded {loaded} families ({with_smcp} with smcp), {} faces",
            b.iter().count()
        );
        assert!(loaded > 0);
    }

    #[test]
    fn bundled_families_are_registered_by_name() {
        let mut b = FontBook::default();
        let faces = load_bundled(&mut b).unwrap();
        assert_eq!(b.family("source serif 4"), Some(faces.serif));
        assert_eq!(b.family(BUNDLED_SANS), Some(faces.sans));
        assert_eq!(b.family(BUNDLED_MONO), Some(faces.mono));
    }

    #[test]
    fn collection_faces_are_extracted() {
        // Build a two-face collection from two bundled fonts and read face 1 back.
        let a = std::fs::read(bundled_fonts_dir().join("inter-400-normal.ttf")).unwrap();
        let c = std::fs::read(bundled_fonts_dir().join("jetbrains-mono-400-normal.ttf")).unwrap();
        let ttc = make_collection(&[&a, &c]);
        let f0 = Font::from_bytes_index("a", ttc.clone(), 0).unwrap();
        let f1 = Font::from_bytes_index("c", ttc.clone(), 1).unwrap();
        assert!(f0.data.starts_with(&[0, 1, 0, 0]));
        assert_eq!(
            f0.num_glyphs(),
            Font::from_bytes("a", a).unwrap().num_glyphs()
        );
        let mono = Font::from_bytes("c", c).unwrap();
        assert_eq!(f1.num_glyphs(), mono.num_glyphs());
        assert_eq!(f1.shape("Hello").advance, mono.shape("Hello").advance);
        assert!(Font::from_bytes_index("x", ttc, 2).is_err());
    }

    /// Minimal TTC writer for the test: header + each font's tables copied as is.
    fn make_collection(fonts: &[&[u8]]) -> Vec<u8> {
        let rd32 = |d: &[u8], o: usize| u32::from_be_bytes(d[o..o + 4].try_into().unwrap());
        let rd16 = |d: &[u8], o: usize| u16::from_be_bytes(d[o..o + 2].try_into().unwrap());
        let mut out = Vec::new();
        out.extend_from_slice(b"ttcf");
        out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        out.extend_from_slice(&(fonts.len() as u32).to_be_bytes());
        let dirs_at = out.len();
        out.resize(dirs_at + 4 * fonts.len(), 0);
        for (k, f) in fonts.iter().enumerate() {
            let n = rd16(f, 4) as usize;
            let dir = out.len();
            out[dirs_at + 4 * k..dirs_at + 4 * k + 4].copy_from_slice(&(dir as u32).to_be_bytes());
            out.extend_from_slice(&f[..12]);
            let recs = out.len();
            out.resize(recs + 16 * n, 0);
            for t in 0..n {
                let r = 12 + 16 * t;
                let (off, len) = (rd32(f, r + 8) as usize, rd32(f, r + 12) as usize);
                let at = out.len();
                out.extend_from_slice(&f[off..off + len]);
                while out.len() % 4 != 0 {
                    out.push(0);
                }
                let o = recs + 16 * t;
                out[o..o + 8].copy_from_slice(&f[r..r + 8]);
                out[o + 8..o + 12].copy_from_slice(&(at as u32).to_be_bytes());
                out[o + 12..o + 16].copy_from_slice(&(len as u32).to_be_bytes());
            }
        }
        out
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
