//! Frame-and-thread layout (F-05, LAY-03 … LAY-05, LAY-10, LAY-11).
//!
//! The semantic story is poured through text frames generated from the master
//! (one frame per column per page), adding pages until the story ends — the
//! PageMaker "autoflow". The result is a display list per page that both the
//! screen renderer and the PDF writer consume (decision E3).
//!
//! Composed paragraphs are cached by (block content, style, width), so changing
//! the page size only re-composes paragraphs whose column width changed, and
//! re-paginating is cheap.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use pm_model::doc::{Align as DocAlign, Block, Document, ParagraphStyle, Role};
use pm_model::page::PageSetup;
use pm_model::units::Pt;
use pm_text::font::{Family, FontBook, FontId, Shaped};
use pm_text::paragraph::{compose, Align, Line, ParagraphSpec, TextRun};

/// Axis-aligned rectangle in points; origin at the page's top-left trim corner, y down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
}

/// A run of glyphs to draw. `y` is the baseline.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphRun {
    pub x: f64,
    pub y: f64,
    pub font: FontId,
    pub size: f64,
    pub shaped: Arc<Shaped>,
}

/// A text frame produced by the flow, threaded in story order.
#[derive(Debug, Clone, PartialEq)]
pub struct TextFrame {
    pub rect: Rect,
    /// Position of this frame in its story's thread (0 = first).
    pub thread_index: usize,
    /// True if this is the last frame and text did not fit (cannot happen with
    /// autoflow unless the page limit is hit).
    pub overset: bool,
    pub is_last: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageLayout {
    pub index: usize,
    pub width: f64,
    pub height: f64,
    pub margins: Rect,
    pub bleed: [f64; 4],
    pub frames: Vec<TextFrame>,
    pub runs: Vec<GlyphRun>,
    /// Folio (page number) runs, drawn from the master.
    pub folio: Vec<GlyphRun>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LayoutResult {
    pub pages: Vec<PageLayout>,
    /// Lines that did not fit (only when `max_pages` is reached).
    pub overset_lines: usize,
}

/// Fonts available to layout.
#[derive(Debug, Clone, Copy)]
pub struct Fonts {
    pub text: Family,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlowOptions {
    pub max_pages: usize,
    pub folios: bool,
}

impl Default for FlowOptions {
    fn default() -> Self {
        FlowOptions {
            max_pages: 5000,
            folios: true,
        }
    }
}

/// Composed-paragraph cache (LAY-10).
#[derive(Default)]
pub struct LayoutCache {
    paragraphs: HashMap<u64, Arc<Vec<Line>>>,
    pub hits: usize,
    pub misses: usize,
}

impl LayoutCache {
    pub fn len(&self) -> usize {
        self.paragraphs.len()
    }
    pub fn is_empty(&self) -> bool {
        self.paragraphs.is_empty()
    }
}

fn align_of(a: DocAlign) -> Align {
    match a {
        DocAlign::Left => Align::Left,
        DocAlign::Justify => Align::Justify,
        DocAlign::Center => Align::Center,
        DocAlign::Right => Align::Right,
    }
}

/// `follows_paragraph`: the previous block was body text. Following typographic
/// convention, the first paragraph after a heading, list or quote is not indented.
fn spec_for(
    block: &Block,
    style: &ParagraphStyle,
    fonts: &Fonts,
    ordinal: Option<usize>,
    follows_paragraph: bool,
) -> ParagraphSpec {
    let runs = block
        .runs
        .iter()
        .map(|r| TextRun {
            text: r.text.clone(),
            font: fonts.text.pick(
                r.emphasis.italic || style.italic,
                r.emphasis.bold || style.bold,
            ),
        })
        .collect();
    let first_line_indent = if block.role == Role::Paragraph && !follows_paragraph {
        0.0
    } else {
        style.first_line_indent.0
    };
    let marker = match block.role {
        Role::ListItem { ordered: false, .. } => Some("•".to_string()),
        Role::ListItem { ordered: true, .. } => ordinal.map(|n| format!("{n}.")),
        _ => None,
    }
    .map(|text| TextRun {
        text,
        font: fonts.text.regular,
    });
    ParagraphSpec {
        runs,
        size: style.font_size.0,
        align: align_of(style.align),
        first_line_indent,
        left_indent: style.left_indent.0,
        hyphenate: style.hyphenate,
        marker,
    }
}

fn cache_key(spec: &ParagraphSpec, width: f64) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for r in &spec.runs {
        r.text.hash(&mut h);
        r.font.hash(&mut h);
    }
    spec.size.to_bits().hash(&mut h);
    (spec.align as u8).hash(&mut h);
    spec.first_line_indent.to_bits().hash(&mut h);
    spec.left_indent.to_bits().hash(&mut h);
    spec.hyphenate.hash(&mut h);
    spec.marker.as_ref().map(|m| (&m.text, m.font)).hash(&mut h);
    width.to_bits().hash(&mut h);
    h.finish()
}

/// Column rectangles for a page, from the document's page setup (the master).
pub fn columns_for_page(setup: &PageSetup, index: usize) -> Vec<Rect> {
    let m = setup.page_margins(index);
    let x0 = m.left.0;
    let y0 = m.top.0;
    let w = (setup.size.width - m.left - m.right).0.max(1.0);
    let h = (setup.size.height - m.top - m.bottom).0.max(1.0);
    let n = setup.columns.max(1) as f64;
    let g = setup.gutter.0;
    let cw = ((w - g * (n - 1.0)) / n).max(1.0);
    (0..setup.columns.max(1))
        .map(|c| Rect {
            x: x0 + c as f64 * (cw + g),
            y: y0,
            w: cw,
            h,
        })
        .collect()
}

struct Cursor {
    page: usize,
    col: usize,
    /// Distance used from the top of the current column.
    used: f64,
    /// True until the first line is placed in the current column.
    fresh: bool,
    thread: usize,
}

/// Lay out the first story of `doc` with autoflow.
pub fn layout(
    doc: &Document,
    book: &FontBook,
    fonts: &Fonts,
    cache: &mut LayoutCache,
    opts: &FlowOptions,
) -> LayoutResult {
    let setup = &doc.setup;
    let mut pages: Vec<PageLayout> = Vec::new();
    let mut overset_lines = 0usize;

    let new_page = |pages: &mut Vec<PageLayout>| {
        let index = pages.len();
        let m = setup.page_margins(index);
        let b = setup.page_bleed(index);
        let cols = columns_for_page(setup, index);
        let frames = cols
            .iter()
            .map(|r| TextFrame {
                rect: *r,
                thread_index: 0,
                overset: false,
                is_last: false,
            })
            .collect();
        pages.push(PageLayout {
            index,
            width: setup.size.width.0,
            height: setup.size.height.0,
            margins: Rect {
                x: m.left.0,
                y: m.top.0,
                w: (setup.size.width - m.left - m.right).0,
                h: (setup.size.height - m.top - m.bottom).0,
            },
            bleed: [b.top.0, b.right.0, b.bottom.0, b.left.0],
            frames,
            runs: Vec::new(),
            folio: Vec::new(),
        });
    };
    new_page(&mut pages);

    let regular = book.get(fonts.text.regular);
    let ascent_ratio = regular.ascender as f64 / regular.units_per_em as f64;

    let Some(story) = doc.stories.first() else {
        return LayoutResult {
            pages,
            overset_lines: 0,
        };
    };

    let mut cur = Cursor {
        page: 0,
        col: 0,
        used: 0.0,
        fresh: true,
        thread: 0,
    };
    let mut ordinal = 0usize;
    let mut last_filled: Option<(usize, usize)> = None;

    // Compose (or fetch) every block at the column width of the page it starts on.
    let compose_block = |cache: &mut LayoutCache,
                         block: &Block,
                         style: &ParagraphStyle,
                         ord: Option<usize>,
                         follows: bool,
                         width: f64| {
        let spec = spec_for(block, style, fonts, ord, follows);
        let key = cache_key(&spec, width);
        if let Some(l) = cache.paragraphs.get(&key) {
            cache.hits += 1;
            return l.clone();
        }
        cache.misses += 1;
        let lines = Arc::new(compose(book, &spec, &|_| width));
        cache.paragraphs.insert(key, lines.clone());
        lines
    };

    let blocks = &story.blocks;
    let mut bi = 0;
    'blocks: while bi < blocks.len() {
        let block = &blocks[bi];
        let style = doc.styles.for_role(block.role);
        ordinal = match block.role {
            Role::ListItem { ordered: true, .. } => ordinal + 1,
            _ => 0,
        };
        let ord = matches!(block.role, Role::ListItem { ordered: true, .. }).then_some(ordinal);

        let col_rect = |pages: &Vec<PageLayout>, c: &Cursor| pages[c.page].frames[c.col].rect;
        let width = col_rect(&pages, &cur).w;
        let follows = bi > 0 && blocks[bi - 1].role == Role::Paragraph;
        let lines = compose_block(cache, block, style, ord, follows, width);
        let leading = style.leading.0;
        let first_baseline = style.font_size.0 * ascent_ratio;

        // Space before is dropped at the top of a column. A list gets a little
        // air above and below the group as a whole.
        let is_list = |r: Role| matches!(r, Role::ListItem { .. });
        let mut before = if cur.fresh { 0.0 } else { style.space_before.0 };
        if is_list(block.role) && bi > 0 && !is_list(blocks[bi - 1].role) && !cur.fresh {
            before += style.leading.0 * 0.35;
        }
        let list_after =
            is_list(block.role) && blocks.get(bi + 1).is_some_and(|n| !is_list(n.role));

        // Keep-with-next: require this block plus the next block's first lines.
        let keep_lines = lines.len();
        let mut keep_extra = 0.0;
        if style.keep_with_next && bi + 1 < blocks.len() {
            let nb = &blocks[bi + 1];
            let ns = doc.styles.for_role(nb.role);
            let nlines = compose_block(cache, nb, ns, None, block.role == Role::Paragraph, width);
            let take = (ns.orphans as usize).min(nlines.len());
            keep_extra = style.space_after.0 + ns.space_before.0 + take as f64 * ns.leading.0;
        }

        let mut li = 0usize;
        let mut first_in_block = true;
        while li < lines.len() {
            let rect = col_rect(&pages, &cur);
            let space_before = if first_in_block && !cur.fresh {
                before
            } else {
                0.0
            };
            let avail = rect.h - cur.used - space_before;
            let fit = if avail <= 0.0 {
                0
            } else {
                ((avail - first_baseline + leading).max(0.0) / leading).floor() as usize
            };
            let remaining = lines.len() - li;
            let mut n = fit.min(remaining);

            // Keep-with-next and widow/orphan rules (LAY-05).
            if first_in_block && n == remaining && style.keep_with_next && !cur.fresh {
                let needed = space_before
                    + first_baseline
                    + (keep_lines as f64 - 1.0) * leading
                    + keep_extra;
                if needed > rect.h - cur.used {
                    n = 0;
                }
            }
            if n < remaining {
                let orphans = style.orphans as usize;
                let widows = style.widows as usize;
                if n < orphans.min(remaining) {
                    n = 0;
                } else if remaining - n < widows && remaining > widows {
                    n = remaining - widows;
                    if n < orphans {
                        n = 0;
                    }
                }
            }
            if n == 0 && cur.fresh {
                // Not even one line fits in an empty column: place one anyway to
                // guarantee progress (the frame is simply too small).
                n = 1;
            }

            if n > 0 {
                let top = rect.y + cur.used + space_before;
                for (k, line) in lines[li..li + n].iter().enumerate() {
                    let baseline = top + first_baseline + k as f64 * leading;
                    for f in &line.fragments {
                        pages[cur.page].runs.push(GlyphRun {
                            x: rect.x + f.x,
                            y: baseline,
                            font: f.font,
                            size: f.size,
                            shaped: f.shaped.clone(),
                        });
                    }
                }
                pages[cur.page].frames[cur.col].thread_index = cur.thread;
                last_filled = Some((cur.page, cur.col));
                cur.used += space_before
                    + first_baseline
                    + (n as f64 - 1.0) * leading
                    + (leading - first_baseline).max(0.0);
                cur.fresh = false;
                li += n;
                first_in_block = false;
            }
            if li < lines.len() || n == 0 {
                // Advance to the next frame in the thread.
                cur.col += 1;
                cur.used = 0.0;
                cur.fresh = true;
                cur.thread += 1;
                if cur.col >= pages[cur.page].frames.len() {
                    if pages.len() >= opts.max_pages {
                        overset_lines += lines.len() - li;
                        for b in &blocks[bi + 1..] {
                            let s = doc.styles.for_role(b.role);
                            overset_lines += compose_block(cache, b, s, None, true, width).len();
                        }
                        let p = cur.page;
                        if let Some(f) = pages[p].frames.last_mut() {
                            f.overset = true;
                        }
                        break 'blocks;
                    }
                    new_page(&mut pages);
                    cur.page += 1;
                    cur.col = 0;
                }
                if li >= lines.len() {
                    break;
                }
            }
        }
        if !cur.fresh {
            cur.used += style.space_after.0;
            if list_after {
                cur.used += style.leading.0 * 0.35;
            }
        }
        bi += 1;
    }

    // Remove empty trailing pages created by a final column advance.
    while pages.len() > 1 && pages.last().is_some_and(|p| p.runs.is_empty()) {
        pages.pop();
    }
    if let Some((p, c)) = last_filled {
        if let Some(f) = pages.get_mut(p).and_then(|pg| pg.frames.get_mut(c)) {
            f.is_last = true;
        }
    }

    if opts.folios {
        add_folios(&mut pages, setup, book, fonts);
    }
    LayoutResult {
        pages,
        overset_lines,
    }
}

/// Page numbers centred in the bottom margin (master-page item, STY-04).
fn add_folios(pages: &mut [PageLayout], setup: &PageSetup, book: &FontBook, fonts: &Fonts) {
    let size = 9.0;
    let font = fonts.text.regular;
    for p in pages.iter_mut() {
        let text = (p.index + 1).to_string();
        let shaped = book.shape(font, &text);
        let w = book.get(font).to_pt(shaped.advance, size);
        let bottom_margin = setup.page_margins(p.index).bottom.0;
        let y = p.height - bottom_margin / 2.0 + size * 0.35;
        p.folio.push(GlyphRun {
            x: (p.width - w) / 2.0,
            y,
            font,
            size,
            shaped,
        });
    }
}

/// Convenience: points from millimetres, for callers building setups.
pub fn mm(v: f64) -> Pt {
    Pt::from_mm(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_model::doc::StyleSheet;
    use pm_model::page::{find_preset, Insets, PageSetup};
    use pm_text::font::load_bundled_serif;

    pub(crate) fn sample_text(chapters: usize) -> String {
        let mut s = String::new();
        for c in 1..=chapters {
            s.push_str(&format!("# Chapter {c}\n\n"));
            for p in 0..12 {
                s.push_str(&format!(
                    "Paragraph {p} of chapter {c}. A page layout program places text and \
                     pictures on pages the way a paste-up artist once did on a drafting table. \
                     Text flows from frame to frame, and when the page size changes, every \
                     paragraph is composed again so that the spacing stays even and the lines \
                     remain comfortable to read. Hyphenation and justification work together \
                     to avoid rivers of white space running down the column.\n\n"
                ));
                if p == 5 {
                    s.push_str(
                        "## A section heading\n\n- First point in a list\n- Second point, \
                        which is a little longer so that it wraps onto another line in a narrow \
                        column\n1. Numbered step one\n2. Numbered step two\n\n",
                    );
                }
            }
        }
        s
    }

    fn setup(name: &str) -> PageSetup {
        let mut s = PageSetup::for_preset(&find_preset(name).unwrap());
        s.margins = Insets::uniform(mm(15.0));
        s
    }

    fn run(doc: &Document) -> (LayoutResult, FontBook, LayoutCache) {
        let mut book = FontBook::default();
        let fam = load_bundled_serif(&mut book).unwrap();
        let mut cache = LayoutCache::default();
        let r = layout(
            doc,
            &book,
            &Fonts { text: fam },
            &mut cache,
            &FlowOptions::default(),
        );
        (r, book, cache)
    }

    fn text_of(r: &LayoutResult) -> String {
        r.pages
            .iter()
            .flat_map(|p| p.runs.iter())
            .map(|g| g.shaped.text.as_str())
            .collect::<Vec<_>>()
            .join("")
    }

    fn squash(s: &str) -> String {
        s.chars()
            .filter(|c| !c.is_whitespace() && *c != '-' && *c != '#')
            .collect()
    }

    #[test]
    fn story_flows_across_pages_without_loss() {
        let src = sample_text(3);
        let doc = Document::from_simple_markdown(setup("A5"), StyleSheet::book(Pt(10.0)), &src);
        let (r, _, _) = run(&doc);
        assert!(r.pages.len() > 3, "pages {}", r.pages.len());
        assert_eq!(r.overset_lines, 0);
        // Every word appears, in order (markers like "•" and "1." are extra).
        let out = squash(&text_of(&r))
            .replace('•', "")
            .replace("1.", "")
            .replace("2.", "");
        let mut expected = String::new();
        for b in &doc.stories[0].blocks {
            expected.push_str(&b.text());
        }
        assert_eq!(out, squash(&expected).replace("1.", "").replace("2.", ""));
    }

    #[test]
    fn text_stays_inside_columns() {
        let src = sample_text(2);
        let mut s = setup("A4");
        s.columns = 2;
        let doc = Document::from_simple_markdown(s, StyleSheet::book(Pt(9.0)), &src);
        let (r, book, _) = run(&doc);
        for p in &r.pages {
            for g in &p.runs {
                let right = g.x + book.get(g.font).to_pt(g.shaped.advance, g.size);
                let inside = p.frames.iter().any(|f| {
                    g.x >= f.rect.x - 0.01
                        && right <= f.rect.x + f.rect.w + 0.01
                        && g.y <= f.rect.bottom() + 0.01
                });
                assert!(
                    inside,
                    "run {:?} at ({}, {}) outside frames on page {}",
                    g.shaped.text, g.x, g.y, p.index
                );
            }
        }
    }

    #[test]
    fn headings_are_never_stranded_at_column_bottom() {
        let src = sample_text(6);
        let doc = Document::from_simple_markdown(setup("A6"), StyleSheet::book(Pt(9.0)), &src);
        let (r, book, _) = run(&doc);
        let bold = Fonts {
            text: load_bundled_serif(&mut FontBook::default()).unwrap(),
        }
        .text
        .bold;
        let _ = book;
        for p in &r.pages {
            for f in &p.frames {
                let in_frame: Vec<&GlyphRun> = p
                    .runs
                    .iter()
                    .filter(|g| g.x >= f.rect.x && g.x < f.rect.x + f.rect.w)
                    .collect();
                if let Some(last_y) = in_frame.iter().map(|g| g.y).reduce(f64::max) {
                    let last_line_bold = in_frame
                        .iter()
                        .filter(|g| g.y == last_y)
                        .all(|g| g.font == bold);
                    assert!(
                        !last_line_bold,
                        "heading stranded at bottom of page {}",
                        p.index
                    );
                }
            }
        }
    }

    #[test]
    fn changing_page_size_reflows_and_reuses_cache() {
        let src = sample_text(4);
        let mut doc = Document::from_simple_markdown(setup("A4"), StyleSheet::book(Pt(10.0)), &src);
        let mut book = FontBook::default();
        let fonts = Fonts {
            text: load_bundled_serif(&mut book).unwrap(),
        };
        let mut cache = LayoutCache::default();
        let a4 = layout(&doc, &book, &fonts, &mut cache, &FlowOptions::default());
        doc.setup = setup("A6");
        let a6 = layout(&doc, &book, &fonts, &mut cache, &FlowOptions::default());
        assert!(a6.pages.len() > a4.pages.len() * 2);
        // Back to A4: everything comes from the cache.
        doc.setup = setup("A4");
        let before = cache.misses;
        let again = layout(&doc, &book, &fonts, &mut cache, &FlowOptions::default());
        assert_eq!(cache.misses, before);
        assert_eq!(again, a4);
    }

    #[test]
    fn page_limit_reports_overset() {
        let src = sample_text(3);
        let doc = Document::from_simple_markdown(setup("A6"), StyleSheet::book(Pt(10.0)), &src);
        let mut book = FontBook::default();
        let fonts = Fonts {
            text: load_bundled_serif(&mut book).unwrap(),
        };
        let mut cache = LayoutCache::default();
        let r = layout(
            &doc,
            &book,
            &fonts,
            &mut cache,
            &FlowOptions {
                max_pages: 2,
                folios: false,
            },
        );
        assert_eq!(r.pages.len(), 2);
        assert!(r.overset_lines > 0);
        assert!(r.pages[1].frames.last().unwrap().overset);
    }

    #[test]
    fn every_page_has_a_folio() {
        let doc = Document::from_simple_markdown(
            setup("A5"),
            StyleSheet::book(Pt(10.0)),
            &sample_text(2),
        );
        let (r, _, _) = run(&doc);
        for (i, p) in r.pages.iter().enumerate() {
            assert_eq!(p.folio[0].shaped.text, (i + 1).to_string());
        }
    }

    #[test]
    fn empty_document_has_one_page() {
        let doc = Document::new(setup("A4"), StyleSheet::book(Pt(10.0)));
        let (r, _, _) = run(&doc);
        assert_eq!(r.pages.len(), 1);
    }
}
