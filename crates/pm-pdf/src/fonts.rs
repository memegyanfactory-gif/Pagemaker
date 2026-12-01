//! Font embedding with subsetting (EXP-01).
//!
//! Each font becomes a Type0 font over a CIDFont with Identity-H encoding.
//! When subsetting (the default) only the glyphs that appear in the document
//! are kept, renumbered densely by `subsetter`; the content streams, the `/W`
//! widths array and the ToUnicode CMap all use the new glyph IDs as CIDs, with
//! `CIDToGIDMap /Identity`. If subsetting fails the whole font is embedded and
//! CIDs are the original glyph IDs.

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};

use pdf_writer::types::{CidFontType, FontFlags, SystemInfo, UnicodeCmap};
use pdf_writer::{Filter, Finish, Name, Pdf, Rect, Ref, Str};
use pm_text::font::{FontBook, FontId};
use subsetter::GlyphRemapper;

use crate::{deflate, Ids};

/// Glyphs used per font, with the text each glyph stands for (may be empty,
/// e.g. the second glyph of a decomposed cluster).
pub(crate) type UsedGlyphs = BTreeMap<FontId, BTreeMap<u16, String>>;

/// An embedded font: its resource and the glyph-ID → CID mapping.
pub(crate) struct Embedded {
    pub type0: Ref,
    pub name: String,
    /// Original glyph ID → CID. Empty = identity (whole font embedded).
    map: HashMap<u16, u16>,
}

impl Embedded {
    pub fn cid(&self, gid: u16) -> u16 {
        if self.map.is_empty() {
            gid
        } else {
            self.map.get(&gid).copied().unwrap_or(0)
        }
    }
}

/// True if the sfnt table directory lists `tag`.
fn has_table(data: &[u8], tag: &[u8; 4]) -> bool {
    if data.len() < 12 {
        return false;
    }
    let n = u16::from_be_bytes([data[4], data[5]]) as usize;
    (0..n).any(|i| data.get(12 + i * 16..12 + i * 16 + 4) == Some(&tag[..]))
}

/// Six-uppercase-letter subset tag, derived from the font and glyph set so it
/// differs between subsets of the same font (ISO 32000-1 §9.6.4).
fn subset_tag(name: &str, glyphs: &[u16]) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut h);
    glyphs.hash(&mut h);
    let mut v = Hasher::finish(&h);
    (0..6)
        .map(|_| {
            let c = (b'A' + (v % 26) as u8) as char;
            v /= 26;
            c
        })
        .collect()
}

/// Write every used font; returns the resources and the total embedded font
/// program size (uncompressed), for reporting.
pub(crate) fn write_fonts(
    pdf: &mut Pdf,
    ids: &mut Ids,
    book: &FontBook,
    used: &UsedGlyphs,
    subset: bool,
) -> (BTreeMap<FontId, Embedded>, usize) {
    let mut out = BTreeMap::new();
    let mut total = 0;
    for (k, (fid, glyph_text)) in used.iter().enumerate() {
        let font = book.get(*fid);
        let glyphs: Vec<u16> = glyph_text.keys().copied().collect();
        let remapper = GlyphRemapper::new_from_glyphs_sorted(&glyphs);
        let cff = has_table(font.data, b"CFF ");
        let sub = if subset {
            subsetter::subset(font.data, 0, &remapper).ok()
        } else {
            None
        };
        // (CID → original GID) in CID order, and the font program.
        let (order, program): (Vec<u16>, std::borrow::Cow<[u8]>) = match &sub {
            Some(data) => (remapper.remapped_gids().collect(), data.as_slice().into()),
            None => ((0..font.num_glyphs()).collect(), font.data.into()),
        };
        let map: HashMap<u16, u16> = if sub.is_some() {
            glyphs
                .iter()
                .filter_map(|&g| remapper.get(g).map(|n| (g, n)))
                .collect()
        } else {
            HashMap::new()
        };
        total += program.len();

        let type0 = ids.next();
        let cid = ids.next();
        let descriptor = ids.next();
        let file = ids.next();
        let cmap = ids.next();
        let ps_name: String = font
            .name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        let base = if sub.is_some() {
            format!("{}+{ps_name}", subset_tag(&font.name, &glyphs))
        } else {
            ps_name
        };
        let scale = 1000.0 / font.units_per_em as f32;
        let system_info = SystemInfo {
            registry: Str(b"Adobe"),
            ordering: Str(b"Identity"),
            supplement: 0,
        };

        pdf.type0_font(type0)
            .base_font(Name(base.as_bytes()))
            .encoding_predefined(Name(b"Identity-H"))
            .descendant_font(cid)
            .to_unicode(cmap);

        let mut c = pdf.cid_font(cid);
        c.subtype(if cff {
            CidFontType::Type0
        } else {
            CidFontType::Type2
        })
        .base_font(Name(base.as_bytes()))
        .system_info(system_info)
        .font_descriptor(descriptor)
        .default_width(0.0);
        if !cff {
            c.cid_to_gid_map_predefined(Name(b"Identity"));
        }
        c.widths().consecutive(
            0,
            order.iter().map(|&g| font.glyph_advance(g) as f32 * scale),
        );
        c.finish();

        let (x0, y0, x1, y1) = font.bbox();
        let mut flags = FontFlags::SYMBOLIC;
        if font.is_italic() {
            flags |= FontFlags::ITALIC;
        }
        let mut d = pdf.font_descriptor(descriptor);
        d.name(Name(base.as_bytes()))
            .flags(flags)
            .bbox(Rect::new(
                x0 as f32 * scale,
                y0 as f32 * scale,
                x1 as f32 * scale,
                y1 as f32 * scale,
            ))
            .italic_angle(font.italic_angle())
            .ascent(font.ascender as f32 * scale)
            .descent(font.descender as f32 * scale)
            .cap_height(font.cap_height as f32 * scale)
            .stem_v(80.0);
        if cff {
            d.font_file3(file);
        } else {
            d.font_file2(file);
        }
        d.finish();

        let packed = deflate(&program);
        let mut s = pdf.stream(file, packed.as_deref().unwrap_or(&program));
        if packed.is_some() {
            s.filter(Filter::FlateDecode);
        }
        if cff {
            s.pair(Name(b"Subtype"), Name(b"OpenType"));
        } else {
            s.pair(Name(b"Length1"), program.len() as i32);
        }
        s.finish();

        let mut um = UnicodeCmap::new(Name(b"Custom"), system_info);
        let mut pairs: Vec<(u16, &String)> = glyph_text
            .iter()
            .filter(|(_, t)| !t.is_empty())
            .map(|(g, t)| {
                let cid = if map.is_empty() {
                    *g
                } else {
                    map.get(g).copied().unwrap_or(0)
                };
                (cid, t)
            })
            .collect();
        pairs.sort_by_key(|(c, _)| *c);
        for (c, t) in pairs {
            um.pair_with_multiple(c, t.chars());
        }
        let cmap_bytes = um.finish();
        pdf.cmap(cmap, &cmap_bytes);

        out.insert(
            *fid,
            Embedded {
                type0,
                name: format!("F{k}"),
                map,
            },
        );
    }
    (out, total)
}
