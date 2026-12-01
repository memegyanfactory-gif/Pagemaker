//! Content-stream interpreter (IMP-13): turns a page's operators into positioned
//! glyphs with font, effective size, colour and marked-content IDs, plus image
//! placements (IMP-16).
//!
//! Object parsing, decryption, font programs, encodings, `ToUnicode`/predefined
//! CMaps and glyph widths come from the pure-Rust `hayro-syntax`/`hayro-font`
//! crates; the text-state machine (Tm/Td/TD/T*/Tf/TJ/Tj/'/", Tc/Tw/Tz/TL/Ts,
//! cm/q/Q, form XObjects) is ours so that every glyph keeps a link to its font
//! dictionary (name, weight, style) — something a rendering device never sees.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use hayro_font::kurbo::{Affine, Point, Vec2};
use hayro_font::{
    CMapResolverFn, Font, FontCache, FontGlyph, FontQuery, FontResolverFn, StandardFont,
};
use hayro_syntax::content::ops::TypedInstruction;
use hayro_syntax::content::TypedIter;
use hayro_syntax::object::dict::keys;
use hayro_syntax::object::{Array, Dict, Name, Object, ObjectIdentifier, Stream};
use hayro_syntax::page::{Page, Resources};

/// Font facts the layout rules need, read from the font dictionary.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FontInfo {
    /// PostScript name without the subset prefix (`ABCDEF+`).
    pub name: String,
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
}

/// One glyph in page space (points, top-left origin, y down).
#[derive(Debug, Clone)]
pub struct RawGlyph {
    /// Unicode text of the glyph (may be several chars for ligatures); `' '` for spaces.
    pub text: String,
    /// Baseline origin.
    pub x: f32,
    pub y: f32,
    /// Advance along the text direction, in points (always ≥ 0).
    pub adv: f32,
    /// Effective font size (em height after text matrix and CTM).
    pub size: f32,
    /// Unit text direction in page space (1, 0) for normal text.
    pub dir: (f32, f32),
    /// Index into [`PageContent::fonts`].
    pub font: u32,
    pub color: [u8; 3],
    /// Innermost marked-content ID.
    pub mcid: Option<i32>,
    /// Inside `/Artifact` marked content (tagged PDFs mark running heads this way).
    pub artifact: bool,
    /// Text rise (Ts) in points; positive = raised.
    pub rise: f32,
}

/// An image drawn on a page.
#[derive(Debug, Clone)]
pub struct RawImage<'a> {
    /// Bounding box: x, y (top-left), width, height in points.
    pub bbox: [f32; 4],
    pub stream: Option<Stream<'a>>,
    pub inline: bool,
}

#[derive(Debug, Default)]
pub struct PageContent<'a> {
    pub glyphs: Vec<RawGlyph>,
    pub images: Vec<RawImage<'a>>,
    pub fonts: Vec<FontInfo>,
    /// Path segments painted (a rough measure of vector artwork).
    pub path_segments: usize,
    /// Thin filled rectangles and stroked straight lines: x, y (top-left),
    /// width, height in page points (table rules, IMP-34).
    pub rules: Vec<[f32; 4]>,
}

#[derive(Clone)]
struct TextFont<'a> {
    font: Font<'a>,
    info: u32,
    /// Simple (single-byte) font: unknown codes fall back to ASCII.
    simple: bool,
}

#[derive(Clone)]
struct GState<'a> {
    ctm: Affine,
    fill: [u8; 3],
    font: Option<Rc<TextFont<'a>>>,
    size: f64,
    char_space: f64,
    word_space: f64,
    /// Horizontal scaling as a factor (Tz / 100).
    hscale: f64,
    leading: f64,
    rise: f64,
}

/// Shared per-document state: font caches and resolvers.
pub struct Interp<'a> {
    cache: FontCache<'a>,
    font_resolver: FontResolverFn,
    cmap_resolver: CMapResolverFn,
    /// Font dictionaries already analysed, keyed by object ID.
    by_id: HashMap<ObjectIdentifier, Rc<TextFont<'a>>>,
    fallback: Option<Rc<TextFont<'a>>>,
    fonts: Vec<FontInfo>,
}

const MAX_DEPTH: u32 = 12;

impl<'a> Interp<'a> {
    pub fn new() -> Interp<'a> {
        Interp {
            cache: FontCache::new(),
            font_resolver: Arc::new(|query| match query {
                FontQuery::Standard(s) => Some(s.get_font_data()),
                FontQuery::Fallback(f) => Some(f.pick_standard_font().get_font_data()),
            }),
            cmap_resolver: Arc::new(hayro_cmap::load_embedded),
            by_id: HashMap::new(),
            fallback: None,
            fonts: Vec::new(),
        }
    }

    /// Interpret one page.
    pub fn page(&mut self, page: &Page<'a>) -> PageContent<'a> {
        let init = Affine::new(page.initial_transform(true).as_coeffs());
        let mut run = Run {
            out: PageContent::default(),
            mc: Vec::new(),
            visiting: Vec::new(),
        };
        let gs = GState {
            ctm: init,
            fill: [0, 0, 0],
            font: None,
            size: 0.0,
            char_space: 0.0,
            word_space: 0.0,
            hscale: 1.0,
            leading: 0.0,
            rise: 0.0,
        };
        if let Some(data) = page.page_stream() {
            self.interpret(data, page.resources(), gs, &mut run, 0);
        }
        run.out.fonts = self.fonts.clone();
        run.out
    }

    fn font_for(&mut self, dict: &Dict<'a>) -> Option<Rc<TextFont<'a>>> {
        if let Some(id) = dict.obj_id() {
            if let Some(f) = self.by_id.get(&id) {
                return Some(f.clone());
            }
        }
        let font = self
            .cache
            .font(dict, &self.font_resolver, &self.cmap_resolver)?;
        let mut info = font_info(dict);
        // Embedded TrueType/OpenType programs know their own weight and style
        // (OS/2 table), which subset names often hide.
        if let FontGlyph::Outline(g) = font.glyph(font.map_code(0), 0) {
            if let Some(d) = g.font_data() {
                info.bold |= d.weight.is_some_and(|w| w >= 600);
                info.italic |= d.is_italic;
                info.mono |= d.is_monospace;
            }
        }
        let simple = !matches!(
            dict.get::<Name<'_>>(keys::SUBTYPE).as_deref(),
            Some(b"Type0")
        );
        let idx = self.intern(info);
        let tf = Rc::new(TextFont {
            font,
            info: idx,
            simple,
        });
        if let Some(id) = dict.obj_id() {
            self.by_id.insert(id, tf.clone());
        }
        Some(tf)
    }

    fn fallback_font(&mut self) -> Option<Rc<TextFont<'a>>> {
        if self.fallback.is_none() {
            let font = self
                .cache
                .standard_font(StandardFont::Helvetica, &self.font_resolver)?;
            let idx = self.intern(FontInfo {
                name: "Helvetica".into(),
                ..FontInfo::default()
            });
            self.fallback = Some(Rc::new(TextFont {
                font,
                info: idx,
                simple: true,
            }));
        }
        self.fallback.clone()
    }

    fn intern(&mut self, info: FontInfo) -> u32 {
        if let Some(i) = self.fonts.iter().position(|f| *f == info) {
            return i as u32;
        }
        self.fonts.push(info);
        (self.fonts.len() - 1) as u32
    }

    fn interpret(
        &mut self,
        data: &[u8],
        res: &Resources<'a>,
        mut gs: GState<'a>,
        run: &mut Run<'a>,
        depth: u32,
    ) {
        let mut stack: Vec<GState<'a>> = Vec::new();
        let mut tm = Affine::IDENTITY;
        let mut tlm = Affine::IDENTITY;
        // Current path, for rule detection: rectangles and straight segments
        // in page space, plus the line width.
        let mut path_rects: Vec<[f32; 4]> = Vec::new();
        let mut path_segs: Vec<(Point, Point)> = Vec::new();
        let mut path_pt: Option<Point> = None;
        let mut line_w = 1.0f64;
        let mut ops = TypedIter::new(data);
        let mc_base = run.mc.len();
        while let Some(op) = ops.next() {
            match op {
                TypedInstruction::SaveState(_) => {
                    if stack.len() < 256 {
                        stack.push(gs.clone());
                    }
                }
                TypedInstruction::RestoreState(_) => {
                    if let Some(s) = stack.pop() {
                        gs = s;
                    }
                }
                TypedInstruction::Transform(t) => {
                    let m = Affine::new([
                        t.0.as_f64(),
                        t.1.as_f64(),
                        t.2.as_f64(),
                        t.3.as_f64(),
                        t.4.as_f64(),
                        t.5.as_f64(),
                    ]);
                    gs.ctm *= m;
                }
                TypedInstruction::NonStrokeColorDeviceGray(g) => gs.fill = gray(g.0.as_f32()),
                TypedInstruction::NonStrokeColorDeviceRgb(c) => {
                    gs.fill = rgb(c.0.as_f32(), c.1.as_f32(), c.2.as_f32())
                }
                TypedInstruction::NonStrokeColorCmyk(c) => {
                    gs.fill = cmyk(c.0.as_f32(), c.1.as_f32(), c.2.as_f32(), c.3.as_f32())
                }
                TypedInstruction::NonStrokeColor(c) => {
                    let v: Vec<f32> = c.0.iter().map(|n| n.as_f32()).collect();
                    gs.fill = comps(&v).unwrap_or(gs.fill);
                }
                TypedInstruction::NonStrokeColorNamed(c) => {
                    let v: Vec<f32> = c.0.iter().map(|n| n.as_f32()).collect();
                    gs.fill = comps(&v).unwrap_or(gs.fill);
                }
                TypedInstruction::ColorSpaceNonStroke(_) => gs.fill = [0, 0, 0],
                TypedInstruction::RectPath(r) => {
                    run.out.path_segments += 1;
                    let m = gs.ctm
                        * Affine::new([
                            r.2.as_f64(),
                            0.0,
                            0.0,
                            r.3.as_f64(),
                            r.0.as_f64(),
                            r.1.as_f64(),
                        ]);
                    path_rects.push(unit_square_bbox(m));
                }
                TypedInstruction::MoveTo(p) => {
                    run.out.path_segments += 1;
                    path_pt = Some(gs.ctm * Point::new(p.0.as_f64(), p.1.as_f64()));
                }
                TypedInstruction::LineTo(p) => {
                    run.out.path_segments += 1;
                    let q = gs.ctm * Point::new(p.0.as_f64(), p.1.as_f64());
                    if let Some(a) = path_pt {
                        path_segs.push((a, q));
                    }
                    path_pt = Some(q);
                }
                TypedInstruction::LineWidth(w) => line_w = w.0.as_f64(),
                TypedInstruction::CubicTo(_)
                | TypedInstruction::CubicStartTo(_)
                | TypedInstruction::CubicEndTo(_) => {
                    run.out.path_segments += 1;
                    // Curves are not rules.
                    path_segs.clear();
                    path_rects.clear();
                }
                TypedInstruction::FillPathNonZero(_)
                | TypedInstruction::FillPathNonZeroCompatibility(_)
                | TypedInstruction::FillPathEvenOdd(_) => {
                    for r in path_rects.drain(..) {
                        if (r[3] <= 2.5 && r[2] >= 20.0) || (r[2] <= 2.5 && r[3] >= 20.0) {
                            run.out.rules.push(r);
                        }
                    }
                    path_segs.clear();
                    path_pt = None;
                }
                TypedInstruction::StrokePath(_) | TypedInstruction::CloseAndStrokePath(_) => {
                    let scale = (gs.ctm.as_coeffs()[0].abs()).max(1e-6);
                    let t = (line_w * scale).max(0.1) as f32;
                    for (a, b) in path_segs.drain(..) {
                        let (dx, dy) = ((b.x - a.x).abs(), (b.y - a.y).abs());
                        if dy < 0.5 && dx >= 20.0 {
                            let x = a.x.min(b.x) as f32;
                            run.out.rules.push([x, a.y as f32 - t / 2.0, dx as f32, t]);
                        }
                    }
                    path_rects.clear();
                    path_pt = None;
                }
                TypedInstruction::EndPath(_)
                | TypedInstruction::FillAndStrokeNonZero(_)
                | TypedInstruction::CloseFillAndStrokeNonZero(_) => {
                    path_rects.clear();
                    path_segs.clear();
                    path_pt = None;
                }
                TypedInstruction::BeginText(_) => {
                    tm = Affine::IDENTITY;
                    tlm = Affine::IDENTITY;
                }
                TypedInstruction::SetTextMatrix(m) => {
                    tm = Affine::new([
                        m.0.as_f64(),
                        m.1.as_f64(),
                        m.2.as_f64(),
                        m.3.as_f64(),
                        m.4.as_f64(),
                        m.5.as_f64(),
                    ]);
                    tlm = tm;
                }
                TypedInstruction::NextLine(n) => {
                    tlm *= Affine::translate((n.0.as_f64(), n.1.as_f64()));
                    tm = tlm;
                }
                TypedInstruction::NextLineAndSetLeading(n) => {
                    gs.leading = -n.1.as_f64();
                    tlm *= Affine::translate((n.0.as_f64(), n.1.as_f64()));
                    tm = tlm;
                }
                TypedInstruction::NextLineUsingLeading(_) => {
                    tlm *= Affine::translate((0.0, -gs.leading));
                    tm = tlm;
                }
                TypedInstruction::TextFont(t) => {
                    gs.size = t.1.as_f64();
                    gs.font = res
                        .get_font(t.0)
                        .and_then(|d| self.font_for(&d))
                        .or_else(|| self.fallback_font());
                }
                TypedInstruction::CharacterSpacing(c) => gs.char_space = c.0.as_f64(),
                TypedInstruction::WordSpacing(w) => gs.word_space = w.0.as_f64(),
                TypedInstruction::HorizontalScaling(h) => gs.hscale = h.0.as_f64() / 100.0,
                TypedInstruction::TextLeading(l) => gs.leading = l.0.as_f64(),
                TypedInstruction::TextRise(r) => gs.rise = r.0.as_f64(),
                TypedInstruction::ShowText(s) => {
                    self.show(&mut gs, &mut tm, s.0.as_bytes(), run);
                }
                TypedInstruction::NextLineAndShowText(s) => {
                    tlm *= Affine::translate((0.0, -gs.leading));
                    tm = tlm;
                    self.show(&mut gs, &mut tm, s.0.as_bytes(), run);
                }
                TypedInstruction::ShowTextWithParameters(s) => {
                    gs.word_space = s.0.as_f64();
                    gs.char_space = s.1.as_f64();
                    tlm *= Affine::translate((0.0, -gs.leading));
                    tm = tlm;
                    self.show(&mut gs, &mut tm, s.2.as_bytes(), run);
                }
                TypedInstruction::ShowTexts(arr) => {
                    for obj in arr.0.iter::<Object<'_>>() {
                        match obj {
                            Object::Number(n) => {
                                let adj = -n.as_f64() / 1000.0 * gs.size * gs.hscale;
                                tm *= Affine::translate((adj, 0.0));
                            }
                            Object::String(s) => self.show(&mut gs, &mut tm, s.as_bytes(), run),
                            _ => {}
                        }
                    }
                }
                TypedInstruction::BeginMarkedContentWithProperties(bdc) => {
                    let props = match bdc.1 {
                        Object::Name(n) => res.properties.get::<Dict<'_>>(n),
                        Object::Dict(d) => Some(d.clone()),
                        _ => None,
                    };
                    let mcid = props.as_ref().and_then(|p| p.get::<i32>(b"MCID"));
                    let artifact = bdc.0.as_ref() == b"Artifact";
                    run.mc.push((mcid, artifact));
                }
                TypedInstruction::BeginMarkedContent(bmc) => {
                    run.mc.push((None, bmc.0.as_ref() == b"Artifact"));
                }
                TypedInstruction::EndMarkedContent(_) => {
                    if run.mc.len() > mc_base {
                        run.mc.pop();
                    }
                }
                TypedInstruction::XObject(x) => {
                    if let Some(stream) = res.get_x_object(x.0) {
                        self.xobject(stream, res, &gs, run, depth);
                    }
                }
                TypedInstruction::InlineImage(_) => {
                    run.out.images.push(RawImage {
                        bbox: unit_square_bbox(gs.ctm),
                        stream: None,
                        inline: true,
                    });
                }
                _ => {}
            }
        }
        run.mc.truncate(mc_base);
    }

    fn xobject(
        &mut self,
        stream: Stream<'a>,
        res: &Resources<'a>,
        gs: &GState<'a>,
        run: &mut Run<'a>,
        depth: u32,
    ) {
        let dict = stream.dict().clone();
        match dict.get::<Name<'_>>(keys::SUBTYPE).as_deref() {
            Some(b"Image") => {
                run.out.images.push(RawImage {
                    bbox: unit_square_bbox(gs.ctm),
                    stream: Some(stream),
                    inline: false,
                });
            }
            Some(b"Form") => {
                if depth >= MAX_DEPTH {
                    return;
                }
                let id = stream.obj_id();
                if run.visiting.contains(&id) {
                    return;
                }
                let Ok(data) = stream.decoded_data() else {
                    return;
                };
                let matrix = dict
                    .get::<[f64; 6]>(keys::MATRIX)
                    .unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
                let form_res = dict.get::<Dict<'a>>(keys::RESOURCES).map(Resources::new);
                let mut inner = gs.clone();
                inner.ctm *= Affine::new(matrix);
                run.visiting.push(id);
                self.interpret(
                    &data,
                    form_res.as_ref().unwrap_or(res),
                    inner,
                    run,
                    depth + 1,
                );
                run.visiting.pop();
            }
            _ => {}
        }
    }

    /// Show a string: emit one glyph per character code and advance the text matrix.
    fn show(&mut self, gs: &mut GState<'a>, tm: &mut Affine, bytes: &[u8], run: &mut Run<'a>) {
        if gs.font.is_none() {
            gs.font = self.fallback_font();
        }
        let Some(tf) = gs.font.clone() else {
            return;
        };
        let font = &tf.font;
        let horizontal = font.is_horizontal();
        let (mcid, artifact) = run.marked();
        let mut i = 0;
        while i < bytes.len() {
            let (code, n) = font.read_code(bytes, i);
            let n = n.max(1);
            i += n;
            let adv = font.code_advance(code);
            let trm =
                gs.ctm * *tm * Affine::new([gs.size * gs.hscale, 0.0, 0.0, gs.size, 0.0, gs.rise]);
            let disp = font.origin_displacement(code) / 1000.0;
            let origin = trm * Point::new(disp.x, disp.y);
            let c = trm.as_coeffs();
            let up = Vec2::new(c[2], c[3]);
            let along = if horizontal {
                Vec2::new(c[0], c[1]) * (adv.x / 1000.0)
            } else {
                up * (adv.y / 1000.0)
            };
            let size = up.hypot();
            let mut dir = Vec2::new(c[0], c[1]);
            if dir.hypot() < 1e-9 {
                dir = Vec2::new(1.0, 0.0);
            }
            let dir = dir / dir.hypot();
            let text = glyph_text(font, code, n, tf.simple);
            if !text.is_empty() && size.is_finite() && origin.x.is_finite() && origin.y.is_finite()
            {
                run.out.glyphs.push(RawGlyph {
                    text,
                    x: origin.x as f32,
                    y: origin.y as f32,
                    adv: along.hypot() as f32,
                    size: size as f32,
                    dir: (dir.x as f32, dir.y as f32),
                    font: tf.info,
                    color: gs.fill,
                    mcid,
                    artifact,
                    rise: (gs.rise * (size / gs.size.abs().max(1e-9))) as f32,
                });
            }
            // Advance (PDF 32000 §9.4.4).
            let word = if code == 32 && n == 1 {
                gs.word_space
            } else {
                0.0
            };
            if horizontal {
                let tx = (adv.x / 1000.0 * gs.size + gs.char_space + word) * gs.hscale;
                *tm *= Affine::translate((tx, 0.0));
            } else {
                let ty = adv.y / 1000.0 * gs.size + gs.char_space + word;
                *tm *= Affine::translate((0.0, ty));
            }
        }
    }
}

struct Run<'a> {
    out: PageContent<'a>,
    /// Marked-content stack: (MCID, is artifact).
    mc: Vec<(Option<i32>, bool)>,
    /// Form XObjects being interpreted (cycle guard).
    visiting: Vec<ObjectIdentifier>,
}

impl Run<'_> {
    fn marked(&self) -> (Option<i32>, bool) {
        let mcid = self.mc.iter().rev().find_map(|(m, _)| *m);
        let artifact = self.mc.iter().any(|(_, a)| *a);
        (mcid, artifact)
    }
}

fn glyph_text(font: &Font<'_>, code: u32, n: usize, simple: bool) -> String {
    let gid = font.map_code(code);
    let uni = match font.glyph(gid, code) {
        FontGlyph::Outline(g) => g.as_unicode(),
        FontGlyph::Type3(g) => g.as_unicode(),
    };
    let s = match uni {
        Some(hayro_cmap::BfString::Char(c)) => c.to_string(),
        Some(hayro_cmap::BfString::String(s)) => s,
        None => {
            if simple && n == 1 && (0x20..0x7f).contains(&code) {
                char::from(code as u8).to_string()
            } else {
                "\u{FFFD}".to_string()
            }
        }
    };
    // Normalise whitespace and drop control characters.
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if ch.is_whitespace() {
            out.push(' ');
        } else if !ch.is_control() && ch != '\u{FEFF}' {
            out.push(ch);
        }
    }
    if out.chars().all(|c| c == ' ') && !out.is_empty() {
        return " ".into();
    }
    out
}

fn unit_square_bbox(m: Affine) -> [f32; 4] {
    let pts = [
        m * Point::new(0.0, 0.0),
        m * Point::new(1.0, 0.0),
        m * Point::new(0.0, 1.0),
        m * Point::new(1.0, 1.0),
    ];
    let x0 = pts.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
    let x1 = pts.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
    let y0 = pts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
    let y1 = pts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
    [x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32]
}

fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn gray(g: f32) -> [u8; 3] {
    let v = to_u8(g);
    [v, v, v]
}

fn rgb(r: f32, g: f32, b: f32) -> [u8; 3] {
    [to_u8(r), to_u8(g), to_u8(b)]
}

fn cmyk(c: f32, m: f32, y: f32, k: f32) -> [u8; 3] {
    rgb(
        (1.0 - c) * (1.0 - k),
        (1.0 - m) * (1.0 - k),
        (1.0 - y) * (1.0 - k),
    )
}

fn comps(v: &[f32]) -> Option<[u8; 3]> {
    match v.len() {
        1 => Some(gray(v[0])),
        3 => Some(rgb(v[0], v[1], v[2])),
        4 => Some(cmyk(v[0], v[1], v[2], v[3])),
        _ => None,
    }
}

/// Name, weight, slant and pitch of a font, from its dictionary and descriptor.
pub fn font_info(dict: &Dict<'_>) -> FontInfo {
    let base = dict
        .get::<Name<'_>>(keys::BASE_FONT)
        .map(|n| String::from_utf8_lossy(n.as_ref()).into_owned())
        .unwrap_or_default();
    let name = match base.split_once('+') {
        Some((prefix, rest))
            if (1..=8).contains(&prefix.len())
                && prefix.bytes().all(|b| b.is_ascii_uppercase()) =>
        {
            rest.to_string()
        }
        _ => base,
    };
    let descriptor = dict.get::<Dict<'_>>(keys::FONT_DESC).or_else(|| {
        dict.get::<Array<'_>>(keys::DESCENDANT_FONTS)
            .and_then(|a| a.iter::<Dict<'_>>().next())
            .and_then(|d| d.get::<Dict<'_>>(keys::FONT_DESC))
    });
    let flags = descriptor
        .as_ref()
        .and_then(|d| d.get::<u32>(keys::FLAGS))
        .unwrap_or(0);
    let weight = descriptor
        .as_ref()
        .and_then(|d| d.get::<f32>(b"FontWeight"))
        .unwrap_or(0.0);
    let angle = descriptor
        .as_ref()
        .and_then(|d| d.get::<f32>(b"ItalicAngle"))
        .unwrap_or(0.0);
    let lower = name.to_ascii_lowercase();
    let style_part = lower
        .rsplit_once(['-', ','])
        .map(|(_, s)| s.to_string())
        .unwrap_or_default();
    // A numeric weight in the name ("Inter-600", "source-serif-4-700-normal").
    let name_weight = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter_map(|t| t.parse::<u32>().ok())
        .find(|w| (100..=900).contains(w) && w % 100 == 0)
        .unwrap_or(0);
    let bold = [
        "bold",
        "black",
        "heavy",
        "semibold",
        "demi",
        "extrabold",
        "ultrabold",
    ]
    .iter()
    .any(|w| lower.contains(w))
        || weight >= 600.0
        || name_weight >= 600
        || flags & (1 << 18) != 0
        || style_part == "bd"
        || style_part == "b";
    let italic = lower.contains("italic")
        || lower.contains("oblique")
        || lower.contains("slanted")
        || style_part.ends_with("it")
        || style_part == "i"
        || flags & (1 << 6) != 0
        || angle.abs() > 0.5;
    let mono = flags & 1 != 0
        || [
            "mono",
            "courier",
            "consol",
            "menlo",
            "sourcecode",
            "codepro",
            "firacode",
            "typewriter",
            "fixed",
        ]
        .iter()
        .any(|w| lower.contains(w))
        || lower.starts_with("cmtt")
        || lower.starts_with("sfmono");
    FontInfo {
        name,
        bold,
        italic,
        mono,
    }
}
