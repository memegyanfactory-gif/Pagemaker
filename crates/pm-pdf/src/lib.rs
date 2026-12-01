//! PDF export of the layout display list (F-06, F-09, EXP-01, EXP-02, EXP-20,
//! EXP-21, EXP-22, EXP-27).
//!
//! Fonts are embedded as CID fonts (Identity-H), subset to the glyphs used,
//! with a ToUnicode map so the text stays searchable and copyable. Glyph
//! positions come straight from the shaped runs used on screen, so print
//! matches the canvas exactly.
//!
//! Page boxes: MediaBox = trim + bleed (+ slug for printer's marks), BleedBox =
//! trim + bleed, TrimBox = the page. Headings become bookmarks and links stay
//! live (EXP-03, not in PDF/X); images are embedded (JPEG passed through in RGB
//! output, others Flate-compressed with an alpha soft mask).
//!
//! Print output: [`PdfColor::Cmyk`] converts every colour and image to
//! DeviceCMYK through an ICC output profile (see `color.rs`);
//! [`PdfStandard::X4`] adds what PDF/X-4 requires (output intent, version keys,
//! XMP, Trapped, file ID). Conformance is checked structurally in tests only; a
//! real preflight (Acrobat, callas pdfToolbox) is still to do.

mod color;
mod fonts;
mod marks;
mod tags;

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};

use pdf_writer::types::{
    ActionType, AnnotationType, OutputIntentSubtype, PageMode, TabOrder, TrappingStatus,
};
use pdf_writer::{Content, Date, Filter, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use pm_layout::{GlyphRun, LayoutResult, PageLayout, ShapeBox, ShapeKind};
use pm_model::doc::{Asset, AssetId, Document};
use pm_text::font::{FontBook, FontId};

pub use color::{generic_cmyk_icc, GENERIC_CMYK_NAME};

use color::CmykConverter;
use fonts::{Embedded, UsedGlyphs};

/// Colour model of the output (EXP-05, EXP-20).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PdfColor {
    /// Device RGB, as on screen.
    #[default]
    Rgb,
    /// Everything converted to DeviceCMYK through the output profile.
    Cmyk,
}

/// PDF standard the file is written to (F-09, EXP-21).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PdfStandard {
    #[default]
    None,
    /// PDF/X-4 (ISO 15930-7:2010). Implies [`PdfColor::Cmyk`]; drops link
    /// annotations.
    X4,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PdfOptions {
    pub title: String,
    pub author: String,
    /// BCP 47 language tag for the catalog, e.g. "en-US".
    pub language: String,
    /// Include the bleed area in the MediaBox.
    pub include_bleed: bool,
    /// Draw trim (crop) marks outside the bleed (EXP-02).
    pub crop_marks: bool,
    /// Bleed marks at the corners of the bleed box (EXP-22).
    pub bleed_marks: bool,
    /// Registration targets centred on each side, in the slug (EXP-22).
    pub registration_marks: bool,
    /// File name, page number and date in the bottom slug (EXP-22).
    pub page_info: bool,
    /// File name shown by `page_info`; empty = the title.
    pub file_name: String,
    /// 1-based inclusive page range; `None` = all pages (EXP-01).
    pub pages: Option<(usize, usize)>,
    /// Bookmarks from headings (EXP-03).
    pub bookmarks: bool,
    /// Embed only the glyphs used (EXP-01).
    pub subset_fonts: bool,
    pub color: PdfColor,
    pub standard: PdfStandard,
    /// CMYK ICC output profile; `None` = the generated "PM Generic CMYK".
    pub output_profile: Option<Vec<u8>>,
    /// Output condition name for the output intent (used with `output_profile`).
    pub output_condition: String,
    /// Write a structure tree (tagged PDF, EXP-27). Roles come from the
    /// document when exported with [`export_document`].
    pub tagged: bool,
    /// Creation time, seconds since the Unix epoch (UTC). `None` leaves the
    /// dates out of the document information, so the same layout always gives
    /// the same bytes; PDF/X-4 (whose XMP requires dates) and page-info marks
    /// then use the current time. Set it for reproducible PDF/X output.
    pub timestamp: Option<i64>,
}

impl Default for PdfOptions {
    fn default() -> Self {
        PdfOptions {
            title: "Untitled".into(),
            author: String::new(),
            language: String::new(),
            include_bleed: true,
            crop_marks: false,
            bleed_marks: false,
            registration_marks: false,
            page_info: false,
            file_name: String::new(),
            pages: None,
            bookmarks: true,
            subset_fonts: true,
            color: PdfColor::Rgb,
            standard: PdfStandard::None,
            output_profile: None,
            output_condition: String::new(),
            tagged: false,
            timestamp: None,
        }
    }
}

impl PdfOptions {
    /// All printer's marks on or off (crop, bleed, registration, page info).
    pub fn with_printer_marks(mut self, on: bool) -> Self {
        self.crop_marks = on;
        self.bleed_marks = on;
        self.registration_marks = on;
        self.page_info = on;
        self
    }

    fn any_marks(&self) -> bool {
        self.crop_marks || self.bleed_marks || self.registration_marks || self.page_info
    }

    fn cmyk(&self) -> bool {
        self.color == PdfColor::Cmyk || self.standard == PdfStandard::X4
    }
}

/// Pixel data ready for an image XObject.
enum ImageData {
    Jpeg {
        bytes: Vec<u8>,
        w: u32,
        h: u32,
        components: u8,
    },
    Raw {
        rgb: Vec<u8>,
        alpha: Option<Vec<u8>>,
        w: u32,
        h: u32,
    },
}

/// Width, height and component count from a baseline/progressive JPEG header.
fn jpeg_info(b: &[u8]) -> Option<(u32, u32, u8)> {
    if b.len() < 4 || b[0] != 0xFF || b[1] != 0xD8 {
        return None;
    }
    let mut i = 2;
    while i + 9 < b.len() {
        if b[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = b[i + 1];
        if (0xC0..=0xCF).contains(&m) && m != 0xC4 && m != 0xC8 && m != 0xCC {
            let h = u16::from_be_bytes([b[i + 5], b[i + 6]]) as u32;
            let w = u16::from_be_bytes([b[i + 7], b[i + 8]]) as u32;
            return Some((w, h, b[i + 9]));
        }
        if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        i += 2 + len;
    }
    None
}

/// Decode an asset. For CMYK output only grey JPEGs pass through untouched
/// (DeviceGray is allowed in PDF/X); colour JPEGs are decoded for conversion.
fn prepare_image(asset: &Asset, cmyk: bool) -> Option<ImageData> {
    let bytes = asset.bytes.as_slice();
    if let Some((w, h, components)) = jpeg_info(bytes) {
        if components == 1 || (components == 3 && !cmyk) {
            return Some(ImageData::Jpeg {
                bytes: bytes.to_vec(),
                w,
                h,
                components,
            });
        }
    }
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    let mut alpha = Vec::with_capacity((w * h) as usize);
    let mut opaque = true;
    for px in rgba.pixels() {
        rgb.extend_from_slice(&px.0[..3]);
        alpha.push(px.0[3]);
        opaque &= px.0[3] == 255;
    }
    Some(ImageData::Raw {
        rgb,
        alpha: (!opaque).then_some(alpha),
        w,
        h,
    })
}

/// Sets fill colours in RGB or, through the output profile, CMYK.
struct Paint {
    cmyk: Option<CmykConverter>,
}

impl Paint {
    fn fill(&mut self, content: &mut Content, c: [u8; 3]) {
        match &mut self.cmyk {
            Some(cv) => {
                let [c, m, y, k] = cv.flat(c);
                content.set_fill_cmyk(c, m, y, k);
            }
            None => {
                content.set_fill_rgb(
                    c[0] as f32 / 255.0,
                    c[1] as f32 / 255.0,
                    c[2] as f32 / 255.0,
                );
            }
        }
    }

    fn stroke(&mut self, content: &mut Content, c: [u8; 3]) {
        match &mut self.cmyk {
            Some(cv) => {
                let [c, m, y, k] = cv.flat(c);
                content.set_stroke_cmyk(c, m, y, k);
            }
            None => {
                content.set_stroke_rgb(
                    c[0] as f32 / 255.0,
                    c[1] as f32 / 255.0,
                    c[2] as f32 / 255.0,
                );
            }
        }
    }
}

/// Kappa for approximating a quarter circle with one cubic Bezier.
const KAPPA: f64 = 0.552_284_8;

/// Append the path of a page-item shape (top-down page coordinates, page
/// height `ph`) to `content`.
fn shape_path(content: &mut Content, sh: &ShapeBox, ph: f64) {
    let r = sh.rect;
    let (x, w, h) = (r.x, r.w.max(0.0), r.h.max(0.0));
    // Bottom edge in PDF coordinates (y up).
    let y = ph - r.y - h;
    let f = |v: f64| v as f32;
    match sh.kind {
        ShapeKind::Rect { radius } => {
            let rad = radius.min(w / 2.0).min(h / 2.0).max(0.0);
            if rad > 0.0 {
                let k = rad * KAPPA;
                let (x1, y1) = (x + w, y + h);
                content.move_to(f(x + rad), f(y));
                content.line_to(f(x1 - rad), f(y));
                content.cubic_to(
                    f(x1 - rad + k),
                    f(y),
                    f(x1),
                    f(y + rad - k),
                    f(x1),
                    f(y + rad),
                );
                content.line_to(f(x1), f(y1 - rad));
                content.cubic_to(
                    f(x1),
                    f(y1 - rad + k),
                    f(x1 - rad + k),
                    f(y1),
                    f(x1 - rad),
                    f(y1),
                );
                content.line_to(f(x + rad), f(y1));
                content.cubic_to(
                    f(x + rad - k),
                    f(y1),
                    f(x),
                    f(y1 - rad + k),
                    f(x),
                    f(y1 - rad),
                );
                content.line_to(f(x), f(y + rad));
                content.cubic_to(f(x), f(y + rad - k), f(x + rad - k), f(y), f(x + rad), f(y));
                content.close_path();
            } else {
                content.rect(f(x), f(y), f(w), f(h));
            }
        }
        ShapeKind::Ellipse => {
            let (rx, ry) = (w / 2.0, h / 2.0);
            let (cx, cy) = (x + rx, y + ry);
            let (kx, ky) = (rx * KAPPA, ry * KAPPA);
            content.move_to(f(cx + rx), f(cy));
            content.cubic_to(
                f(cx + rx),
                f(cy + ky),
                f(cx + kx),
                f(cy + ry),
                f(cx),
                f(cy + ry),
            );
            content.cubic_to(
                f(cx - kx),
                f(cy + ry),
                f(cx - rx),
                f(cy + ky),
                f(cx - rx),
                f(cy),
            );
            content.cubic_to(
                f(cx - rx),
                f(cy - ky),
                f(cx - kx),
                f(cy - ry),
                f(cx),
                f(cy - ry),
            );
            content.cubic_to(
                f(cx + kx),
                f(cy - ry),
                f(cx + rx),
                f(cy - ky),
                f(cx + rx),
                f(cy),
            );
            content.close_path();
        }
        ShapeKind::Line { rising } => {
            if rising {
                content.move_to(f(x), f(y));
                content.line_to(f(x + w), f(y + h));
            } else {
                content.move_to(f(x), f(y + h));
                content.line_to(f(x + w), f(y));
            }
        }
    }
}

/// Fill and/or stroke a page-item shape.
fn draw_shape(content: &mut Content, paint: &mut Paint, sh: &ShapeBox, ph: f64) {
    let line = matches!(sh.kind, ShapeKind::Line { .. });
    let fill = sh.fill.filter(|_| !line);
    let stroke = sh.stroke.filter(|(_, w)| *w > 0.0);
    if fill.is_none() && stroke.is_none() {
        return;
    }
    content.save_state();
    if let Some(c) = fill {
        paint.fill(content, c);
    }
    if let Some((c, w)) = stroke {
        paint.stroke(content, c);
        content.set_line_width(w as f32);
    }
    shape_path(content, sh, ph);
    match (fill.is_some(), stroke.is_some()) {
        (true, true) => {
            content.fill_nonzero_and_stroke();
        }
        (true, false) => {
            content.fill_nonzero();
        }
        _ => {
            content.stroke();
        }
    }
    content.restore_state();
}

pub(crate) struct Ids(i32);
impl Ids {
    pub(crate) fn next(&mut self) -> Ref {
        self.0 += 1;
        Ref::new(self.0)
    }
}

/// Where the trim box sits in the media box, and the media size.
#[derive(Clone, Copy)]
pub(crate) struct Geometry {
    /// Offset of the trim box's bottom-left corner in the media box.
    pub ox: f64,
    pub oy: f64,
    pub media_w: f64,
    pub media_h: f64,
    /// Bleed used for the page: top, right, bottom, left.
    pub bleed: [f64; 4],
}

fn geometry(page: &PageLayout, opts: &PdfOptions) -> Geometry {
    let bleed = if opts.include_bleed || opts.any_marks() {
        page.bleed
    } else {
        [0.0; 4]
    };
    let [bt, br, bb, bl] = bleed;
    let slug = |b: f64| {
        if opts.any_marks() {
            b + marks::SLUG
        } else {
            b
        }
    };
    let (ox, oy, ex, ey) = (slug(bl), slug(bb), slug(br), slug(bt));
    Geometry {
        ox,
        oy,
        media_w: page.width + ox + ex,
        media_h: page.height + oy + ey,
        bleed,
    }
}

/// Civil date and time (UTC) from Unix seconds.
fn civil(ts: i64) -> (u16, u8, u8, u8, u8, u8) {
    let days = ts.div_euclid(86_400);
    let secs = ts.rem_euclid(86_400);
    // Howard Hinnant's civil-from-days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (
        y.clamp(0, 9999) as u16,
        m as u8,
        d as u8,
        (secs / 3600) as u8,
        (secs / 60 % 60) as u8,
        (secs % 60) as u8,
    )
}

/// Write `layout` as a PDF and return the bytes (no images).
pub fn export(layout: &LayoutResult, book: &FontBook, opts: &PdfOptions) -> Vec<u8> {
    write(layout, book, &[], None, opts)
}

/// Write `layout` as a PDF, embedding images from `assets`.
pub fn export_with(
    layout: &LayoutResult,
    book: &FontBook,
    assets: &[Asset],
    opts: &PdfOptions,
) -> Vec<u8> {
    write(layout, book, assets, None, opts)
}

/// Write `layout` of `doc` as a PDF: images from the document's assets, and,
/// when `opts.tagged`, a structure tree with the blocks' roles and alt text.
pub fn export_document(
    doc: &Document,
    layout: &LayoutResult,
    book: &FontBook,
    opts: &PdfOptions,
) -> Vec<u8> {
    write(layout, book, &doc.assets, Some(doc), opts)
}

fn collect_glyphs(used: &mut UsedGlyphs, run: &GlyphRun) {
    let map = used.entry(run.font).or_default();
    let text = &run.shaped.text;
    let gs = &run.shaped.glyphs;
    for (i, g) in gs.iter().enumerate() {
        let entry = map.entry(g.id).or_default();
        if !entry.is_empty() {
            continue;
        }
        let start = g.cluster as usize;
        let end = gs[i + 1..]
            .iter()
            .map(|n| n.cluster as usize)
            .find(|&c| c > start)
            .unwrap_or(text.len());
        if start < end {
            if let Some(t) = text.get(start..end) {
                *entry = t.to_string();
            }
        }
    }
}

fn write(
    layout: &LayoutResult,
    book: &FontBook,
    assets: &[Asset],
    doc: Option<&Document>,
    opts: &PdfOptions,
) -> Vec<u8> {
    let x4 = opts.standard == PdfStandard::X4;
    let mut pdf = Pdf::new();
    if x4 {
        pdf.set_version(1, 6);
    }
    let mut ids = Ids(0);
    let catalog = ids.next();
    let tree = ids.next();
    let info = ids.next();

    let (first, last) = opts
        .pages
        .map(|(a, b)| (a.max(1) - 1, b.max(a).min(layout.pages.len())))
        .unwrap_or((0, layout.pages.len()));
    let pages =
        &layout.pages[first.min(layout.pages.len())..last.max(first).min(layout.pages.len())];

    // Dates are written only when fixed by the caller, or when required.
    let dated = opts.timestamp.is_some() || x4;
    let timestamp = opts.timestamp.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    });
    let when = civil(timestamp);

    let mut paint = Paint {
        cmyk: opts.cmyk().then(|| {
            CmykConverter::new(opts.output_profile.as_deref())
                .or_else(|_| CmykConverter::new(None))
                .expect("generated CMYK profile is valid")
        }),
    };
    // A custom profile that failed to load falls back to the generated one.
    let custom_profile = paint
        .cmyk
        .as_ref()
        .zip(opts.output_profile.as_ref())
        .is_some_and(|(cv, p)| &cv.icc == p);

    // Page information lines for the slug, shaped in a font the document uses.
    let info_font: Option<FontId> = pages
        .iter()
        .flat_map(|p| p.runs.iter().chain(p.folio.iter()))
        .map(|r| r.font)
        .next()
        .or_else(|| book.iter().map(|(id, _)| id).next());
    let mark_runs: Vec<Option<GlyphRun>> = pages
        .iter()
        .map(|page| {
            let font = info_font.filter(|_| opts.page_info)?;
            let g = geometry(page, opts);
            let name = if opts.file_name.is_empty() {
                &opts.title
            } else {
                &opts.file_name
            };
            let text = format!(
                "{name}    Page {}    {:04}-{:02}-{:02} {:02}:{:02} UTC",
                page.index + 1,
                when.0,
                when.1,
                when.2,
                when.3,
                when.4
            );
            Some(marks::info_run(
                page,
                &g,
                font,
                book.shape(font, &text),
                book,
            ))
        })
        .collect();

    // Which glyphs are used, and the text behind each (for ToUnicode).
    let mut used: UsedGlyphs = BTreeMap::new();
    for (page, extra) in pages.iter().zip(&mark_runs) {
        for run in page.runs.iter().chain(page.folio.iter()).chain(extra) {
            collect_glyphs(&mut used, run);
        }
    }
    let (font_refs, _font_bytes) =
        fonts::write_fonts(&mut pdf, &mut ids, book, &used, opts.subset_fonts);

    // Images, each written once. Value: (ref, name, has soft mask).
    let mut image_refs: HashMap<AssetId, (Ref, String, bool)> = HashMap::new();
    for page in pages {
        for im in &page.images {
            if image_refs.contains_key(&im.asset) {
                continue;
            }
            let Some(data) = assets
                .iter()
                .find(|a| a.id == im.asset)
                .and_then(|a| prepare_image(a, paint.cmyk.is_some()))
            else {
                continue;
            };
            let id = ids.next();
            let name = format!("Im{}", image_refs.len());
            let mut masked = false;
            match data {
                ImageData::Jpeg {
                    bytes,
                    w,
                    h,
                    components,
                } => {
                    let mut x = pdf.image_xobject(id, &bytes);
                    x.width(w as i32).height(h as i32).bits_per_component(8);
                    x.filter(Filter::DctDecode);
                    if components == 1 {
                        x.color_space().device_gray();
                    } else {
                        x.color_space().device_rgb();
                    }
                }
                ImageData::Raw { rgb, alpha, w, h } => {
                    masked = alpha.is_some();
                    let mask = alpha.map(|a| {
                        let mid = ids.next();
                        let data = deflate(&a).unwrap_or(a);
                        let mut m = pdf.image_xobject(mid, &data);
                        m.width(w as i32).height(h as i32).bits_per_component(8);
                        m.filter(Filter::FlateDecode);
                        m.color_space().device_gray();
                        m.finish();
                        mid
                    });
                    let (pixels, cmyk) = match &paint.cmyk {
                        Some(cv) => (cv.pixels(&rgb), true),
                        None => (rgb, false),
                    };
                    let data = miniz_oxide::deflate::compress_to_vec_zlib(&pixels, 6);
                    let mut x = pdf.image_xobject(id, &data);
                    x.width(w as i32).height(h as i32).bits_per_component(8);
                    x.filter(Filter::FlateDecode);
                    if cmyk {
                        x.color_space().device_cmyk();
                    } else {
                        x.color_space().device_rgb();
                    }
                    if let Some(m) = mask {
                        x.s_mask(m);
                    }
                }
            }
            image_refs.insert(im.asset, (id, name, masked));
        }
    }

    // Registration colour for printer's marks: a separation on every plate.
    let all_cs = opts.any_marks().then(|| ids.next());
    if let Some(cs) = all_cs {
        let mut sep = pdf.color_space(cs).separation(Name(b"All"));
        sep.alternate_color_space().device_cmyk();
        sep.tint_exponential()
            .domain([0.0, 1.0])
            .c0([0.0; 4])
            .c1([1.0; 4])
            .n(1.0);
    }

    // Structure (tagged PDF): roles per block.
    let mut tagger = tags::Tagger::new(opts.tagged, layout, doc);

    // Pages.
    let mut page_refs = Vec::with_capacity(pages.len());
    // (page ref, page height, trim origin) for bookmark destinations.
    let mut page_geo = Vec::with_capacity(pages.len());
    for (pi, page) in pages.iter().enumerate() {
        let page_id = ids.next();
        let content_id = ids.next();
        page_refs.push(page_id);
        let g = geometry(page, opts);
        let (ox, oy) = (g.ox, g.oy);
        let [bt, br, bb, bl] = g.bleed;
        let trim = Rect::new(
            ox as f32,
            oy as f32,
            (ox + page.width) as f32,
            (oy + page.height) as f32,
        );
        let bleed = Rect::new(
            (ox - bl) as f32,
            (oy - bb) as f32,
            (ox + page.width + br) as f32,
            (oy + page.height + bt) as f32,
        );
        let media = Rect::new(0.0, 0.0, g.media_w as f32, g.media_h as f32);
        page_geo.push((page_id, page.height, ox, oy));
        tagger.start_page();

        let mut content = Content::new();
        // Move the origin to the trim box's bottom-left corner.
        content.transform([1.0, 0.0, 0.0, 1.0, ox as f32, oy as f32]);
        let ph = page.height;
        // Same order as the screen renderer: shapes, rects, images, text.
        if !page.shapes.is_empty() {
            tagger.artifact(&mut content);
            for sh in &page.shapes {
                draw_shape(&mut content, &mut paint, sh, ph);
            }
            tagger.end(&mut content);
        }
        if !page.rects.is_empty() {
            tagger.artifact(&mut content);
            for r in &page.rects {
                paint.fill(&mut content, r.color);
                content.rect(
                    r.rect.x as f32,
                    (ph - r.rect.y - r.rect.h) as f32,
                    r.rect.w as f32,
                    r.rect.h as f32,
                );
                content.fill_nonzero();
            }
            tagger.end(&mut content);
        }
        let mut transparent = false;
        for im in &page.images {
            if let Some((_, name, masked)) = image_refs.get(&im.asset) {
                transparent |= *masked;
                tagger.image(&mut content, page, im);
                content.save_state();
                let c = im.clip;
                let clipped = c.x > im.rect.x + 0.01
                    || c.y > im.rect.y + 0.01
                    || c.right() < im.rect.right() - 0.01
                    || c.bottom() < im.rect.bottom() - 0.01;
                if clipped {
                    content.rect(
                        c.x as f32,
                        (ph - c.y - c.h) as f32,
                        c.w.max(0.0) as f32,
                        c.h.max(0.0) as f32,
                    );
                    content.clip_nonzero();
                    content.end_path();
                }
                content.transform([
                    im.rect.w as f32,
                    0.0,
                    0.0,
                    im.rect.h as f32,
                    im.rect.x as f32,
                    (ph - im.rect.y - im.rect.h) as f32,
                ]);
                content.x_object(Name(name.as_bytes()));
                content.restore_state();
                tagger.end(&mut content);
            }
        }
        let mut fill: Option<[u8; 3]> = None;
        for run in &page.runs {
            tagger.run(&mut content, page, run);
            if fill != Some(run.color) {
                paint.fill(&mut content, run.color);
                fill = Some(run.color);
            }
            write_run(&mut content, run, page.height, book, &font_refs);
        }
        tagger.end(&mut content);
        if !page.folio.is_empty() {
            tagger.pagination(&mut content);
            for run in &page.folio {
                if fill != Some(run.color) {
                    paint.fill(&mut content, run.color);
                    fill = Some(run.color);
                }
                write_run(&mut content, run, page.height, book, &font_refs);
            }
            tagger.end(&mut content);
        }
        if opts.any_marks() {
            tagger.artifact(&mut content);
            marks::draw(&mut content, page, &g, opts);
            if let Some(run) = &mark_runs[pi] {
                marks::registration_fill(&mut content);
                write_run(&mut content, run, page.height, book, &font_refs);
            }
            tagger.end(&mut content);
        }
        let bytes = content.finish();
        let compressed = deflate(&bytes);

        // Link annotations (left out of PDF/X, which restricts annotations
        // inside the bleed box).
        let mut annots = Vec::new();
        for l in page.links.iter().filter(|_| !x4) {
            let a = ids.next();
            let r = Rect::new(
                (ox + l.rect.x) as f32,
                (oy + ph - l.rect.bottom()) as f32,
                (ox + l.rect.right()) as f32,
                (oy + ph - l.rect.y) as f32,
            );
            let mut an = pdf.annotation(a);
            an.subtype(AnnotationType::Link)
                .rect(r)
                .border(0.0, 0.0, 0.0, None);
            an.action()
                .action_type(ActionType::Uri)
                .uri(Str(l.uri.as_bytes()));
            an.finish();
            annots.push(a);
        }

        let mut p = pdf.page(page_id);
        p.parent(tree)
            .media_box(media)
            .bleed_box(bleed)
            .trim_box(trim)
            .contents(content_id);
        if !annots.is_empty() {
            p.annotations(annots.iter().copied());
        }
        if opts.tagged {
            p.struct_parents(pi as i32)
                .tab_order(TabOrder::StructureOrder);
        }
        if transparent && paint.cmyk.is_some() {
            p.group().transparency().color_space().device_cmyk();
        }
        let mut res = p.resources();
        let mut fonts = res.fonts();
        for f in font_refs.values() {
            fonts.pair(Name(f.name.as_bytes()), f.type0);
        }
        fonts.finish();
        if !image_refs.is_empty() {
            let mut xo = res.x_objects();
            let mut sorted: Vec<_> = image_refs.values().collect();
            sorted.sort_by_key(|(r, _, _)| r.get());
            for (r, name, _) in sorted {
                xo.pair(Name(name.as_bytes()), *r);
            }
            xo.finish();
        }
        if let Some(cs) = all_cs {
            res.color_spaces().pair(Name(b"All"), cs);
        }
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

    // Bookmarks from headings, nested by level (EXP-03).
    let entries: Vec<_> = layout
        .outline
        .iter()
        .filter(|o| o.page >= first && o.page < last)
        .collect();
    let outline_root = (opts.bookmarks && !entries.is_empty()).then(|| ids.next());
    if let Some(root) = outline_root {
        let refs: Vec<Ref> = entries.iter().map(|_| ids.next()).collect();
        // Parent of each entry: the nearest earlier entry with a smaller level.
        let mut parent: Vec<Option<usize>> = Vec::with_capacity(entries.len());
        let mut stack: Vec<usize> = Vec::new();
        for (i, e) in entries.iter().enumerate() {
            while stack.last().is_some_and(|&j| entries[j].level >= e.level) {
                stack.pop();
            }
            parent.push(stack.last().copied());
            stack.push(i);
        }
        let children = |p: Option<usize>| -> Vec<usize> {
            (0..entries.len()).filter(|&i| parent[i] == p).collect()
        };
        let top = children(None);
        for (i, e) in entries.iter().enumerate() {
            let siblings = children(parent[i]);
            let pos = siblings.iter().position(|&s| s == i).unwrap_or(0);
            let kids = children(Some(i));
            let (pref, ph, ox, oy) = page_geo[e.page - first];
            let mut item = pdf.outline_item(refs[i]);
            item.title(TextStr(&e.title))
                .parent(parent[i].map(|p| refs[p]).unwrap_or(root));
            if pos > 0 {
                item.prev(refs[siblings[pos - 1]]);
            }
            if let Some(&n) = siblings.get(pos + 1) {
                item.next(refs[n]);
            }
            if let (Some(&f), Some(&l)) = (kids.first(), kids.last()) {
                item.first(refs[f])
                    .last(refs[l])
                    .count(-(kids.len() as i32));
            }
            item.dest()
                .page(pref)
                .xyz(ox as f32, (oy + ph - e.y) as f32, None);
            item.finish();
        }
        let mut o = pdf.outline(root);
        if let (Some(&f), Some(&l)) = (top.first(), top.last()) {
            o.first(refs[f]).last(refs[l]);
        }
        o.count(top.len() as i32);
    }

    let struct_root = tagger.write(&mut pdf, &mut ids, &page_refs);

    // Output intent (PDF/X) with the CMYK profile.
    let intent = match (&paint.cmyk, x4) {
        (Some(cv), true) => {
            let icc = ids.next();
            let packed = deflate(&cv.icc);
            let mut s = pdf.icc_profile(icc, packed.as_deref().unwrap_or(&cv.icc));
            s.n(4);
            if packed.is_some() {
                s.filter(Filter::FlateDecode);
            }
            s.finish();
            Some(icc)
        }
        _ => None,
    };
    let (condition, condition_id) = if custom_profile {
        let name = if opts.output_condition.is_empty() {
            "Custom CMYK".to_string()
        } else {
            opts.output_condition.clone()
        };
        (name, "Custom")
    } else {
        (GENERIC_CMYK_NAME.to_string(), "PM Generic CMYK")
    };

    // File identifier and XMP metadata (required by PDF/X-4).
    let doc_id = {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        opts.title.hash(&mut h);
        // The time only enters the ID when dates are written, so undated
        // exports stay byte-identical.
        if dated {
            timestamp.hash(&mut h);
        }
        pages.len().hash(&mut h);
        let a = Hasher::finish(&h);
        "pm-file-id".hash(&mut h);
        let b = Hasher::finish(&h);
        let mut id = a.to_be_bytes().to_vec();
        id.extend_from_slice(&b.to_be_bytes());
        id
    };
    let hex: String = doc_id.iter().map(|b| format!("{b:02x}")).collect();
    let uuid = format!(
        "uuid:{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    );
    let metadata = x4.then(|| {
        let dt = xmp_writer::DateTime {
            year: when.0,
            month: Some(when.1),
            day: Some(when.2),
            hour: Some(when.3),
            minute: Some(when.4),
            second: Some(when.5),
            timezone: Some(xmp_writer::Timezone::Utc),
        };
        let mut x = xmp_writer::XmpWriter::new();
        x.title([(None, opts.title.as_str())]);
        if !opts.author.is_empty() {
            x.creator([opts.author.as_str()]);
        }
        if !opts.language.is_empty() {
            x.language([xmp_writer::LangId(opts.language.as_str())]);
        }
        x.format("application/pdf");
        x.create_date(dt);
        x.modify_date(dt);
        x.metadata_date(dt);
        x.creator_tool("pm");
        x.producer("pm");
        x.trapped(false);
        x.document_id(&uuid);
        x.instance_id(&uuid);
        x.version_id("1");
        x.rendition_class(xmp_writer::RenditionClass::Default);
        x.pdfx_version("PDF/X-4");
        let id = ids.next();
        let xml = x.finish(None);
        pdf.metadata(id, xml.as_bytes());
        id
    });

    let mut cat = pdf.catalog(catalog);
    cat.pages(tree);
    if let Some(root) = outline_root {
        cat.outlines(root).page_mode(PageMode::UseOutlines);
    }
    if !opts.language.is_empty() {
        cat.lang(TextStr(&opts.language));
    }
    if let Some(m) = metadata {
        cat.metadata(m);
    }
    if let Some(icc) = intent {
        let mut oi = cat.output_intents();
        oi.push()
            .subtype(OutputIntentSubtype::PDFX)
            .output_condition(TextStr(&condition))
            .output_condition_identifier(TextStr(condition_id))
            .info(TextStr(&condition))
            .dest_output_profile(icc);
        oi.finish();
    }
    if let Some(root) = struct_root {
        cat.pair(Name(b"StructTreeRoot"), root);
        cat.mark_info().marked(true);
        cat.viewer_preferences().display_doc_title(true);
    }
    cat.finish();
    pdf.pages(tree)
        .kids(page_refs.iter().copied())
        .count(page_refs.len() as i32);
    let date = Date::new(when.0)
        .month(when.1)
        .day(when.2)
        .hour(when.3)
        .minute(when.4)
        .second(when.5)
        .utc_offset_hour(0);
    let mut di = pdf.document_info(info);
    di.title(TextStr(&opts.title))
        .producer(TextStr("pm"))
        .creator(TextStr("pm"));
    if dated {
        di.creation_date(date).modified_date(date);
    }
    if !opts.author.is_empty() {
        di.author(TextStr(&opts.author));
    }
    if x4 {
        di.trapped(TrappingStatus::NotTrapped);
        di.pair(Name(b"GTS_PDFXVersion"), TextStr("PDF/X-4"));
    }
    di.finish();
    pdf.set_file_id((doc_id.clone(), doc_id));
    pdf.finish()
}

/// Compress a stream (zlib format, as FlateDecode expects).
pub(crate) fn deflate(bytes: &[u8]) -> Option<Vec<u8>> {
    let c = miniz_oxide::deflate::compress_to_vec_zlib(bytes, 6);
    (c.len() < bytes.len()).then_some(c)
}

fn write_run(
    content: &mut Content,
    run: &GlyphRun,
    page_h: f64,
    book: &FontBook,
    refs: &BTreeMap<FontId, Embedded>,
) {
    let Some(emb) = refs.get(&run.font) else {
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
    content.set_font(Name(emb.name.as_bytes()), size);
    if has_offsets {
        // Rare for Latin: place every glyph with its own matrix.
        let mut x = run.x;
        for g in &run.shaped.glyphs {
            let gx = x + g.x_offset as f64 * run.size / upem;
            let gy = baseline as f64 + g.y_offset as f64 * run.size / upem;
            content.set_text_matrix([1.0, 0.0, 0.0, 1.0, gx as f32, gy as f32]);
            content.show(Str(&emb.cid(g.id).to_be_bytes()));
            x += g.x_advance as f64 * run.size / upem;
        }
    } else {
        content.set_text_matrix([1.0, 0.0, 0.0, 1.0, run.x as f32, baseline]);
        let mut tj = content.show_positioned();
        let mut items = tj.items();
        let mut buf: Vec<u8> = Vec::new();
        for g in &run.shaped.glyphs {
            buf.extend_from_slice(&emb.cid(g.id).to_be_bytes());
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
mod tests;
#[cfg(test)]
mod tests_print;
