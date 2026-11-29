//! PDF export of the layout display list (F-06, EXP-01, EXP-02).
//!
//! Fonts are embedded as CID TrueType (Identity-H) with a ToUnicode map so the
//! text stays searchable and copyable. Glyph positions come straight from the
//! shaped runs used on screen, so print matches the canvas exactly.
//!
//! Page boxes: MediaBox = trim + bleed, BleedBox = MediaBox, TrimBox = the page.

use std::collections::{BTreeMap, HashMap};

use pdf_writer::types::{CidFontType, FontFlags, SystemInfo, UnicodeCmap};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use pm_layout::{GlyphRun, LayoutResult};
use pm_text::font::{FontBook, FontId};

#[derive(Debug, Clone, PartialEq)]
pub struct PdfOptions {
    pub title: String,
    /// Include the bleed area in the MediaBox.
    pub include_bleed: bool,
}

impl Default for PdfOptions {
    fn default() -> Self {
        PdfOptions {
            title: "Untitled".into(),
            include_bleed: true,
        }
    }
}

struct Ids(i32);
impl Ids {
    fn next(&mut self) -> Ref {
        self.0 += 1;
        Ref::new(self.0)
    }
}

/// Write `layout` as a PDF and return the bytes.
pub fn export(layout: &LayoutResult, book: &FontBook, opts: &PdfOptions) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let mut ids = Ids(0);
    let catalog = ids.next();
    let tree = ids.next();
    let info = ids.next();

    // Which fonts are used, and the text behind each glyph (for ToUnicode).
    let mut used: BTreeMap<FontId, HashMap<u16, String>> = BTreeMap::new();
    for page in &layout.pages {
        for run in page.runs.iter().chain(page.folio.iter()) {
            let map = used.entry(run.font).or_default();
            let text = &run.shaped.text;
            let gs = &run.shaped.glyphs;
            for (i, g) in gs.iter().enumerate() {
                let start = g.cluster as usize;
                let end = gs[i + 1..]
                    .iter()
                    .map(|n| n.cluster as usize)
                    .find(|&c| c > start)
                    .unwrap_or(text.len());
                if start < end && end <= text.len() {
                    map.entry(g.id)
                        .or_insert_with(|| text[start..end].to_string());
                }
            }
        }
    }

    // Font resources.
    let mut font_refs: HashMap<FontId, (Ref, String)> = HashMap::new();
    for (k, (fid, glyph_text)) in used.iter().enumerate() {
        let font = book.get(*fid);
        let type0 = ids.next();
        let cid = ids.next();
        let descriptor = ids.next();
        let file = ids.next();
        let cmap = ids.next();
        let base = format!(
            "PMAA{}+{}",
            (b'A' + k as u8) as char,
            font.name.replace(' ', "-")
        );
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
        c.subtype(CidFontType::Type2)
            .base_font(Name(base.as_bytes()))
            .system_info(system_info)
            .font_descriptor(descriptor)
            .default_width(0.0)
            .cid_to_gid_map_predefined(Name(b"Identity"));
        c.widths().consecutive(
            0,
            (0..font.num_glyphs()).map(|g| font.glyph_advance(g) as f32 * scale),
        );
        c.finish();

        let (x0, y0, x1, y1) = font.bbox();
        let mut flags = FontFlags::SYMBOLIC;
        if font.is_italic() {
            flags |= FontFlags::ITALIC;
        }
        pdf.font_descriptor(descriptor)
            .name(Name(base.as_bytes()))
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
            .stem_v(80.0)
            .font_file2(file);

        pdf.stream(file, font.data)
            .pair(Name(b"Length1"), font.data.len() as i32);

        let mut um = UnicodeCmap::new(Name(b"Custom"), system_info);
        let mut sorted: Vec<_> = glyph_text.iter().collect();
        sorted.sort_by_key(|(g, _)| **g);
        for (g, t) in sorted {
            um.pair_with_multiple(*g, t.chars());
        }
        pdf.cmap(cmap, &um.finish());

        font_refs.insert(*fid, (type0, format!("F{k}")));
    }

    // Pages.
    let mut page_refs = Vec::with_capacity(layout.pages.len());
    for page in &layout.pages {
        let page_id = ids.next();
        let content_id = ids.next();
        page_refs.push(page_id);

        let [bt, br, bb, bl] = if opts.include_bleed {
            page.bleed
        } else {
            [0.0; 4]
        };
        let media_w = page.width + bl + br;
        let media_h = page.height + bt + bb;
        let trim = Rect::new(
            bl as f32,
            bb as f32,
            (bl + page.width) as f32,
            (bb + page.height) as f32,
        );
        let media = Rect::new(0.0, 0.0, media_w as f32, media_h as f32);

        let mut content = Content::new();
        // Move the origin to the trim box's bottom-left corner.
        content.transform([1.0, 0.0, 0.0, 1.0, bl as f32, bb as f32]);
        content.set_fill_gray(0.0);
        for run in page.runs.iter().chain(page.folio.iter()) {
            write_run(&mut content, run, page.height, book, &font_refs);
        }
        let bytes = content.finish();
        let compressed = deflate(&bytes);

        let mut p = pdf.page(page_id);
        p.parent(tree)
            .media_box(media)
            .bleed_box(media)
            .trim_box(trim)
            .contents(content_id);
        let mut res = p.resources();
        let mut fonts = res.fonts();
        for (r, name) in font_refs.values() {
            fonts.pair(Name(name.as_bytes()), *r);
        }
        fonts.finish();
        res.finish();
        p.finish();
        match compressed {
            Some(c) => {
                pdf.stream(content_id, &c).filter(Filter::FlateDecode);
            }
            None => {
                pdf.stream(content_id, &bytes);
            }
        }
    }

    pdf.catalog(catalog).pages(tree);
    pdf.pages(tree)
        .kids(page_refs.iter().copied())
        .count(page_refs.len() as i32);
    pdf.document_info(info)
        .title(TextStr(&opts.title))
        .producer(TextStr("pm (Phase 0)"));
    pdf.finish()
}

/// Compress a content stream (zlib format, as FlateDecode expects).
fn deflate(bytes: &[u8]) -> Option<Vec<u8>> {
    let c = miniz_oxide::deflate::compress_to_vec_zlib(bytes, 6);
    (c.len() < bytes.len()).then_some(c)
}

fn write_run(
    content: &mut Content,
    run: &GlyphRun,
    page_h: f64,
    book: &FontBook,
    refs: &HashMap<FontId, (Ref, String)>,
) {
    let Some((_, name)) = refs.get(&run.font) else {
        return;
    };
    let font = book.get(run.font);
    let upem = font.units_per_em as f64;
    let size = run.size as f32;
    let baseline = (page_h - run.y) as f32;
    let has_offsets = run
        .shaped
        .glyphs
        .iter()
        .any(|g| g.x_offset != 0 || g.y_offset != 0);

    content.begin_text();
    content.set_font(Name(name.as_bytes()), size);
    if has_offsets {
        // Rare for Latin: place every glyph with its own matrix.
        let mut x = run.x;
        for g in &run.shaped.glyphs {
            let gx = x + g.x_offset as f64 * run.size / upem;
            let gy = baseline as f64 + g.y_offset as f64 * run.size / upem;
            content.set_text_matrix([1.0, 0.0, 0.0, 1.0, gx as f32, gy as f32]);
            content.show(Str(&g.id.to_be_bytes()));
            x += g.x_advance as f64 * run.size / upem;
        }
    } else {
        content.set_text_matrix([1.0, 0.0, 0.0, 1.0, run.x as f32, baseline]);
        let mut tj = content.show_positioned();
        let mut items = tj.items();
        let mut buf: Vec<u8> = Vec::new();
        for g in &run.shaped.glyphs {
            buf.extend_from_slice(&g.id.to_be_bytes());
            let default = font.glyph_advance(g.id) as i32;
            if g.x_advance != default {
                items.show(Str(&buf));
                buf.clear();
                // TJ adjustments are in thousandths of an em; positive moves left.
                let adj = (default - g.x_advance) as f64 * 1000.0 / upem;
                items.adjust(adj as f32);
            }
        }
        if !buf.is_empty() {
            items.show(Str(&buf));
        }
        items.finish();
        tj.finish();
    }
    content.end_text();
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_layout::{layout, FlowOptions, Fonts, LayoutCache};
    use pm_model::doc::{Document, StyleSheet};
    use pm_model::page::{find_preset, PageSetup};
    use pm_model::units::Pt;
    use pm_text::font::load_bundled_serif;

    fn make(preset: &str) -> (Vec<u8>, usize) {
        let mut book = FontBook::default();
        let fonts = Fonts {
            text: load_bundled_serif(&mut book).unwrap(),
        };
        let src =
            "# Hello\n\nThe quick brown fox jumps over the lazy dog. AV Wa To.\n\n".repeat(30);
        let doc = Document::from_simple_markdown(
            PageSetup::for_preset(&find_preset(preset).unwrap()),
            StyleSheet::book(Pt(11.0)),
            &src,
        );
        let mut cache = LayoutCache::default();
        let r = layout(&doc, &book, &fonts, &mut cache, &FlowOptions::default());
        (export(&r, &book, &PdfOptions::default()), r.pages.len())
    }

    #[test]
    fn writes_a_well_formed_pdf() {
        let (bytes, pages) = make("A5");
        assert!(bytes.starts_with(b"%PDF-"));
        assert!(bytes.ends_with(b"%%EOF") || bytes.ends_with(b"%%EOF\n"));
        let s = String::from_utf8_lossy(&bytes);
        assert_eq!(
            s.matches("/Type /Page\n").count() + s.matches("/Type /Page ").count(),
            pages.max(1).min(pages)
        );
        assert!(s.contains("/FontFile2"));
        assert!(s.contains("/ToUnicode"));
    }

    #[test]
    fn page_boxes_are_exact() {
        // 6 × 9 in with 0.125 in bleed: trim 432 × 648 pt, media 450 × 666 pt.
        let (bytes, _) = make("6 × 9 in");
        let s = String::from_utf8_lossy(&bytes);
        assert!(
            s.contains("/TrimBox [9 9 441 657]"),
            "{}",
            &s[..s.len().min(2000)]
        );
        assert!(s.contains("/MediaBox [0 0 450 666]"));
    }

    /// TEST-05: the exported PDF, rasterised by an independent PDF renderer
    /// (hayro), matches our own screen renderer pixel for pixel (within AA noise).
    #[test]
    fn pdf_matches_screen_render() {
        use hayro::hayro_interpret::InterpreterSettings;
        use hayro::hayro_syntax::Pdf as HPdf;
        use hayro::vello_cpu::color::palette::css::WHITE;
        use hayro::{render, PixmapSettings, RenderCache, RenderSettings};

        let mut book = FontBook::default();
        let fonts = Fonts {
            text: load_bundled_serif(&mut book).unwrap(),
        };
        let src = include_str!("../../../assets/samples/welcome.md");
        let doc = Document::from_simple_markdown(
            // Letter is a whole number of points, so both rasterisers agree on the
            // pixel grid exactly (A5 would differ by a sub-pixel rounding shift).
            PageSetup::for_preset(&find_preset("Letter").unwrap()),
            StyleSheet::book(Pt(10.5)),
            src,
        );
        let r = layout(
            &doc,
            &book,
            &fonts,
            &mut LayoutCache::default(),
            &FlowOptions::default(),
        );
        let bytes = export(
            &r,
            &book,
            &PdfOptions {
                title: "t".into(),
                include_bleed: false,
            },
        );

        let pdf = HPdf::new(bytes).expect("hayro parses our PDF");
        let pages = pdf.pages();
        assert_eq!(pages.len(), r.pages.len());
        let scale = 2.0f32;
        let cache = RenderCache::new();
        let theirs = render(
            &pages[0],
            &cache,
            &InterpreterSettings::default(),
            &RenderSettings::default(),
            &PixmapSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: WHITE,
            },
        );
        let ours = pm_render::render_page(
            &r.pages[0],
            &book,
            &mut pm_render::GlyphCache::default(),
            scale,
            pm_render::Ink([0, 0, 0, 255]),
        )
        .unwrap();
        // Sizes may differ by one pixel from rounding (595.28 pt × 2 = 1190.55 px).
        let (wa, ha) = (theirs.width() as usize, theirs.height() as usize);
        let (wb, hb) = (ours.width() as usize, ours.height() as usize);
        assert!(
            wa.abs_diff(wb) <= 1 && ha.abs_diff(hb) <= 1,
            "{wa}x{ha} vs {wb}x{hb}"
        );

        if let Ok(dir) = std::env::var("PM_DUMP") {
            let _ = std::fs::write(format!("{dir}/pdf.png"), theirs.clone().into_png().unwrap());
            let _ = ours.save_png(format!("{dir}/screen.png"));
        }
        let a = theirs.data_as_u8_slice();
        let b = ours.data();
        // Two different anti-aliasing rasterisers never agree pixel for pixel, so
        // compare 4×4 block averages: a misplaced glyph or a wrong font still shows
        // up, edge-coverage noise does not.
        let (w, h) = (wa.min(wb), ha.min(hb));
        let block = |buf: &[u8], stride: usize, bx: usize, by: usize| -> i32 {
            let mut sum = 0i32;
            for y in by * 4..by * 4 + 4 {
                for x in bx * 4..bx * 4 + 4 {
                    sum += buf[(y * stride + x) * 4] as i32;
                }
            }
            sum / 16
        };
        let mut ink_a = 0usize;
        let mut differ = 0usize;
        for by in 0..h / 4 {
            for bx in 0..w / 4 {
                let ga = block(a, wa, bx, by);
                let gb = block(b, wb, bx, by);
                if ga < 230 {
                    ink_a += 1;
                }
                if (ga - gb).abs() > 48 {
                    differ += 1;
                }
            }
        }
        assert!(
            ink_a > 2_000,
            "PDF render shows text ({ink_a} inked blocks)"
        );
        let ratio = differ as f64 / ink_a as f64;
        eprintln!(
            "screen vs PDF: {differ} of {ink_a} inked blocks differ ({:.3}%)",
            ratio * 100.0
        );
        assert!(
            ratio < 0.02,
            "screen and PDF differ on {:.2}% of inked blocks",
            ratio * 100.0
        );
    }
}
