//! Ground-truth documents (TEST-01): a seeded generator that builds a semantic
//! [`Document`] with known structure. Every emitter (DOCX, Markdown, text, PDF)
//! writes *this* document, so the importer's output can be compared with it.

use pm_model::doc::{
    Block, BlockId, Document, Emphasis, Figure, NoteKind, Role, Run, StyleSheet, Table, TableCell,
    TableRow,
};
use pm_model::page::PageSetup;

use crate::lexicon::{self, IDENTS};
use crate::rng::Rng;

/// Which structures a generated document may contain. Formats that cannot
/// express something (plain text has no tables) switch it off, so the ground
/// truth only holds what the source file can really say.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Features {
    /// Deepest heading level (1–4).
    pub max_level: u8,
    pub lists: bool,
    /// Nested list items (levels 2 and 3).
    pub nested: bool,
    pub tables: bool,
    pub footnotes: bool,
    pub figures: bool,
    pub code: bool,
    pub quotes: bool,
    /// Italic and bold words inside paragraphs.
    pub emphasis: bool,
}

impl Features {
    pub fn all() -> Features {
        Features {
            max_level: 4,
            lists: true,
            nested: true,
            tables: true,
            footnotes: true,
            figures: true,
            code: true,
            quotes: true,
            emphasis: true,
        }
    }

    /// What a plain-text file can carry: headings 1–3, paragraphs, lists.
    pub fn plain_text() -> Features {
        Features {
            max_level: 3,
            tables: false,
            footnotes: false,
            figures: false,
            code: false,
            quotes: false,
            emphasis: false,
            ..Features::all()
        }
    }
}

/// Parameters of one generated document.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    pub seed: u64,
    /// Number of level-1 headings.
    pub chapters: usize,
    /// Level-2 sections per chapter (min, max).
    pub sections: (usize, usize),
    /// Paragraphs per section (min, max).
    pub paragraphs: (usize, usize),
    pub features: Features,
}

impl Spec {
    pub fn new(seed: u64, features: Features) -> Spec {
        Spec {
            seed,
            chapters: 2,
            sections: (2, 3),
            paragraphs: (2, 3),
            features,
        }
    }
}

/// A small RGB PNG (a gradient whose colours depend on `n`).
pub fn figure_png(n: u64, w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().expect("png header");
        let mut data = Vec::with_capacity((w * h * 3) as usize);
        let k = (n % 7) as u32 * 30;
        for y in 0..h {
            for x in 0..w {
                data.push(((x * 255 / w.max(1) + k) % 256) as u8);
                data.push(((y * 255 / h.max(1)) % 256) as u8);
                data.push(((x + y + k) % 256) as u8);
            }
        }
        wr.write_image_data(&data).expect("png data");
    }
    out
}

struct Gen<'a> {
    r: Rng,
    f: Features,
    spec: &'a Spec,
    doc: Document,
    story: pm_model::doc::StoryId,
    figures: usize,
}

impl Gen<'_> {
    fn push(&mut self, role: Role, runs: Vec<Run>) {
        self.doc.push_block(self.story, role, runs);
    }

    /// A body paragraph, with optional emphasis and a footnote reference.
    fn paragraph(&mut self) {
        let n = self.r.range(2, 5);
        let mut runs: Vec<Run> = Vec::new();
        let note_at = (self.f.footnotes && self.r.chance(0.3)).then(|| self.r.below(n));
        for i in 0..n {
            let s = lexicon::sentence(&mut self.r);
            let lead = if i == 0 { "" } else { " " };
            if self.f.emphasis && self.r.chance(0.15) {
                // Emphasise two or three words in the middle of the sentence.
                let words: Vec<&str> = s.split(' ').collect();
                if words.len() > 6 {
                    let a = self.r.range(1, words.len() - 4);
                    let b = a + self.r.range(1, 2);
                    let em = if self.r.chance(0.6) {
                        Emphasis {
                            italic: true,
                            ..Emphasis::default()
                        }
                    } else {
                        Emphasis {
                            bold: true,
                            ..Emphasis::default()
                        }
                    };
                    // Keep punctuation out of the emphasised words.
                    let mid: Vec<&str> = words[a..b].to_vec();
                    if mid.iter().all(|w| w.chars().all(|c| c.is_alphabetic())) {
                        runs.push(Run::plain(format!("{lead}{} ", words[..a].join(" "))));
                        runs.push(Run::styled(mid.join(" "), em));
                        runs.push(Run::plain(format!(" {}", words[b..].join(" "))));
                    } else {
                        runs.push(Run::plain(format!("{lead}{s}")));
                    }
                } else {
                    runs.push(Run::plain(format!("{lead}{s}")));
                }
            } else {
                runs.push(Run::plain(format!("{lead}{s}")));
            }
            if note_at == Some(i) {
                let k = self.r.range(1, 2);
                let text = lexicon::sentences(&mut self.r, k);
                let nb = Block::new(BlockId(0), Role::Paragraph, vec![Run::plain(text)]);
                let id = self.doc.add_note(NoteKind::Footnote, vec![nb]);
                runs.push(Run::note_ref(id));
            }
        }
        // Merge adjacent plain runs.
        let mut merged: Vec<Run> = Vec::new();
        for r in runs {
            match merged.last_mut() {
                Some(last)
                    if last.note.is_none()
                        && r.note.is_none()
                        && last.emphasis == r.emphasis
                        && last.emphasis == Emphasis::default() =>
                {
                    last.text.push_str(&r.text)
                }
                _ => merged.push(r),
            }
        }
        self.push(Role::Paragraph, merged);
    }

    fn list(&mut self) {
        let ordered = self.r.chance(0.5);
        let n = self.r.range(3, 5);
        for _ in 0..n {
            self.item(1, ordered);
            if self.f.nested && self.r.chance(0.3) {
                for _ in 0..self.r.range(1, 2) {
                    self.item(2, ordered);
                    if self.r.chance(0.2) {
                        self.item(3, ordered);
                    }
                }
            }
        }
    }

    fn item(&mut self, level: u8, ordered: bool) {
        let text = if self.r.chance(0.5) {
            lexicon::phrase(&mut self.r, 5)
        } else {
            lexicon::sentence(&mut self.r)
        };
        self.push(Role::ListItem { level, ordered }, vec![Run::plain(text)]);
    }

    fn table(&mut self) {
        let cols = self.r.range(2, 4);
        let rows = self.r.range(3, 5);
        let mut t = Table::default();
        for ri in 0..rows {
            let mut cells = Vec::new();
            for ci in 0..cols {
                let text = if ri == 0 {
                    lexicon::phrase(&mut self.r, 2)
                } else if ci > 0 && self.r.chance(0.4) {
                    format!("{}.{}", self.r.range(1, 99), self.r.below(10))
                } else {
                    lexicon::phrase(&mut self.r, 3)
                };
                cells.push(TableCell::text(text));
            }
            t.rows.push(TableRow {
                cells,
                header: ri == 0,
            });
        }
        let mut b = Block::new(BlockId(0), Role::Table, Vec::new());
        b.table = Some(Box::new(t));
        self.doc.push(self.story, b);
    }

    fn figure(&mut self) {
        self.figures += 1;
        let n = self.figures;
        let seed = self.spec.seed.wrapping_mul(31).wrapping_add(n as u64);
        let (w, h) = (160 + (seed % 5) as u32 * 20, 100 + (seed % 3) as u32 * 20);
        let asset = self.doc.add_asset(
            format!("fig{n}.png"),
            "image/png",
            figure_png(seed, w, h),
            w,
            h,
        );
        let caption = format!(
            "Figure {n}. {}",
            lexicon::sentence(&mut self.r).trim_end_matches(['.', '?', '!'])
        );
        let mut b = Block::new(BlockId(0), Role::Figure, vec![Run::plain(caption)]);
        b.figure = Some(Figure {
            asset,
            alt: String::new(),
            width: 0.6,
        });
        self.doc.push(self.story, b);
    }

    fn code(&mut self) {
        let n = self.r.range(3, 6);
        let mut lines = Vec::new();
        for i in 0..n {
            let a = *self.r.pick(IDENTS);
            let b = *self.r.pick(IDENTS);
            let c = *self.r.pick(IDENTS);
            let indent = if i == 0 || i == n - 1 { "" } else { "    " };
            let line = match (i, self.r.below(3)) {
                (0, _) => format!("fn {a}_{b}({c}: f64) {{"),
                (i, _) if i == n - 1 => "}".to_string(),
                (_, 0) => format!("{indent}let {a} = {b} * {c};"),
                (_, 1) => format!("{indent}{a}.push({b});"),
                _ => format!("{indent}{a} += {c};"),
            };
            lines.push(line);
        }
        self.push(Role::Code, vec![Run::plain(lines.join("\n"))]);
    }

    fn quote(&mut self) {
        let k = self.r.range(1, 3);
        let text = lexicon::sentences(&mut self.r, k);
        self.push(Role::BlockQuote, vec![Run::plain(text)]);
    }

    /// One non-paragraph element, chosen from the enabled features.
    fn element(&mut self) {
        let mut choices: Vec<u8> = Vec::new();
        if self.f.lists {
            choices.extend([0, 0, 0]);
        }
        if self.f.tables {
            choices.push(1);
        }
        if self.f.figures {
            choices.push(2);
        }
        if self.f.code {
            choices.push(3);
        }
        if self.f.quotes {
            choices.push(4);
        }
        if choices.is_empty() {
            return;
        }
        match *self.r.pick(&choices) {
            0 => self.list(),
            1 => self.table(),
            2 => self.figure(),
            3 => self.code(),
            _ => self.quote(),
        }
        // Every element is followed by a paragraph, so that two lists (or a
        // list and a table) are never adjacent and their boundaries are clear.
        self.paragraph();
    }

    fn heading(&mut self, level: u8) {
        let t = lexicon::heading(&mut self.r);
        self.push(Role::Heading(level), vec![Run::plain(t)]);
    }

    fn body(&mut self, min_paras: usize, max_paras: usize) {
        let n = self.r.range(min_paras, max_paras);
        for i in 0..n {
            self.paragraph();
            if i + 1 < n && self.r.chance(0.45) {
                self.element();
            }
        }
    }
}

/// Generate a ground-truth document. `setup` and `styles` are what the PDF
/// emitter lays it out with; the other emitters ignore them.
pub fn generate(spec: &Spec, setup: PageSetup, styles: StyleSheet) -> Document {
    let mut doc = Document::new(setup, styles);
    let story = doc.add_story();
    let mut r = Rng::new(spec.seed);
    doc.meta.title = lexicon::heading(&mut r);
    doc.meta.author = "Evaluation Corpus".into();
    let mut g = Gen {
        r,
        f: spec.features,
        spec,
        doc,
        story,
        figures: 0,
    };
    let (pmin, pmax) = spec.paragraphs;
    for _ in 0..spec.chapters {
        g.heading(1);
        g.body(1, 2);
        let secs = g.r.range(spec.sections.0, spec.sections.1);
        for _ in 0..secs {
            g.heading(2);
            g.body(pmin, pmax);
            g.element();
            if g.f.max_level >= 3 && g.r.chance(0.6) {
                g.heading(3);
                g.body(1, pmax);
                if g.f.max_level >= 4 && g.r.chance(0.5) {
                    g.heading(4);
                    g.body(1, 2);
                    g.element();
                }
            }
        }
    }
    let mut doc = g.doc;
    doc.assign_ids();
    doc
}
