//! Tagged PDF (EXP-27, basic): a structure tree Document → H1–H6 / P / L–LI–
//! LBody / BlockQuote / Caption / Table / Figure (with alt text).
//!
//! The display list carries no block identity per glyph run, so runs and
//! images are matched to the page's block areas by position. Consecutive runs
//! of the same block share one marked-content sequence. Rules and backgrounds
//! are layout artifacts, folios and running heads pagination artifacts, and
//! printer's marks page artifacts.
//!
//! Limits: tables are a single `Table` element (no TR/TD cells yet), lists are
//! flat (no nesting by level), and text that falls outside every block area
//! becomes one `P` per page.

use std::collections::HashMap;

use pdf_writer::types::{ArtifactType, StructRole};
use pdf_writer::{Content, Finish, Name, Pdf, Ref, TextStr};
use pm_layout::{GlyphRun, ImageBox, LayoutResult, PageLayout};
use pm_model::doc::{Block, BlockId, Document, Role};

use crate::Ids;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Block(BlockId),
    /// Text on a page outside every block area.
    Loose(usize),
}

struct Elem {
    role: Role,
    alt: String,
    /// (page index, MCID, is image).
    kids: Vec<(usize, i32, bool)>,
}

pub(crate) struct Tagger {
    on: bool,
    roles: HashMap<BlockId, (Role, String)>,
    elems: Vec<Elem>,
    index: HashMap<Key, usize>,
    /// Per page: MCID → (element, is image).
    pages: Vec<Vec<(usize, bool)>>,
    /// Element of the open run sequence.
    open_run: Option<usize>,
    /// A marked-content sequence is open.
    open: bool,
}

fn role_tag(role: Role) -> &'static [u8] {
    match role {
        Role::Heading(1) => b"H1",
        Role::Heading(2) => b"H2",
        Role::Heading(3) => b"H3",
        Role::Heading(4) => b"H4",
        Role::Heading(5) => b"H5",
        Role::Heading(_) => b"H6",
        Role::ListItem { .. } => b"LBody",
        Role::BlockQuote => b"BlockQuote",
        Role::Caption | Role::Figure => b"Caption",
        Role::Table => b"Table",
        _ => b"P",
    }
}

fn struct_role(role: Role) -> StructRole {
    match role {
        Role::Heading(1) => StructRole::H1,
        Role::Heading(2) => StructRole::H2,
        Role::Heading(3) => StructRole::H3,
        Role::Heading(4) => StructRole::H4,
        Role::Heading(5) => StructRole::H5,
        Role::Heading(_) => StructRole::H6,
        Role::ListItem { .. } => StructRole::LBody,
        Role::BlockQuote => StructRole::BlockQuote,
        Role::Caption => StructRole::Caption,
        Role::Table => StructRole::Table,
        Role::Figure => StructRole::Figure,
        _ => StructRole::P,
    }
}

fn add_block(roles: &mut HashMap<BlockId, (Role, String)>, b: &Block) {
    let alt = match &b.figure {
        Some(f) if !f.alt.is_empty() => f.alt.clone(),
        Some(_) => {
            let t = b.text();
            if t.is_empty() {
                "Figure".into()
            } else {
                t
            }
        }
        None => String::new(),
    };
    roles.insert(b.id, (b.role, alt));
}

impl Tagger {
    pub fn new(on: bool, layout: &LayoutResult, doc: Option<&Document>) -> Tagger {
        let mut roles = HashMap::new();
        if on {
            // Headings known from the outline, for exports without a document.
            for o in &layout.outline {
                roles.insert(o.block, (Role::Heading(o.level.clamp(1, 6)), String::new()));
            }
            if let Some(doc) = doc {
                for b in doc.stories.iter().flat_map(|s| s.blocks.iter()) {
                    add_block(&mut roles, b);
                }
                for b in doc.notes.iter().flat_map(|n| n.blocks.iter()) {
                    add_block(&mut roles, b);
                }
            }
        }
        Tagger {
            on,
            roles,
            elems: Vec::new(),
            index: HashMap::new(),
            pages: Vec::new(),
            open_run: None,
            open: false,
        }
    }

    pub fn start_page(&mut self) {
        if self.on {
            self.pages.push(Vec::new());
        }
        self.open_run = None;
        self.open = false;
    }

    fn page_index(&self) -> usize {
        self.pages.len().saturating_sub(1)
    }

    fn key_at(&self, page: &PageLayout, x: f64, y: f64) -> Key {
        page.blocks
            .iter()
            .find(|b| b.rect.contains(x, y))
            // Hanging bullets and numbers sit left of the block's area.
            .or_else(|| {
                page.blocks
                    .iter()
                    .find(|b| y >= b.rect.y && y <= b.rect.bottom() && x < b.rect.x)
            })
            .map(|b| Key::Block(b.block))
            .unwrap_or(Key::Loose(self.page_index()))
    }

    fn elem(&mut self, key: Key) -> usize {
        if let Some(&i) = self.index.get(&key) {
            return i;
        }
        let (role, alt) = match key {
            Key::Block(id) => self
                .roles
                .get(&id)
                .cloned()
                .unwrap_or((Role::Paragraph, String::new())),
            Key::Loose(_) => (Role::Paragraph, String::new()),
        };
        self.elems.push(Elem {
            role,
            alt,
            kids: Vec::new(),
        });
        self.index.insert(key, self.elems.len() - 1);
        self.elems.len() - 1
    }

    fn begin(&mut self, content: &mut Content, elem: usize, image: bool) {
        let p = self.page_index();
        let mcid = self.pages[p].len() as i32;
        self.pages[p].push((elem, image));
        self.elems[elem].kids.push((p, mcid, image));
        let tag: &[u8] = if image {
            b"Figure"
        } else {
            role_tag(self.elems[elem].role)
        };
        content
            .begin_marked_content_with_properties(Name(tag))
            .properties()
            .identify(mcid);
        self.open = true;
    }

    /// Close the open marked-content sequence, if any.
    pub fn end(&mut self, content: &mut Content) {
        if self.open {
            content.end_marked_content();
            self.open = false;
        }
        self.open_run = None;
    }

    pub fn artifact(&mut self, content: &mut Content) {
        if !self.on {
            return;
        }
        self.end(content);
        content.begin_marked_content(Name(b"Artifact"));
        self.open = true;
    }

    pub fn pagination(&mut self, content: &mut Content) {
        if !self.on {
            return;
        }
        self.end(content);
        content
            .begin_marked_content_with_properties(Name(b"Artifact"))
            .properties()
            .artifact()
            .kind(ArtifactType::Pagination);
        self.open = true;
    }

    pub fn image(&mut self, content: &mut Content, page: &PageLayout, im: &ImageBox) {
        if !self.on {
            return;
        }
        self.end(content);
        let (cx, cy) = (im.rect.x + im.rect.w / 2.0, im.rect.y + im.rect.h / 2.0);
        let key = self.key_at(page, cx, cy);
        let e = self.elem(key);
        if self.elems[e].alt.is_empty() {
            self.elems[e].alt = "Image".into();
        }
        self.elems[e].role = Role::Figure;
        self.begin(content, e, true);
    }

    pub fn run(&mut self, content: &mut Content, page: &PageLayout, run: &GlyphRun) {
        if !self.on {
            return;
        }
        let key = self.key_at(page, run.x + 0.5, run.y - run.size * 0.3);
        let e = self.elem(key);
        if self.open_run == Some(e) {
            return;
        }
        self.end(content);
        self.begin(content, e, false);
        self.open_run = Some(e);
    }

    /// Write the structure tree; returns the StructTreeRoot.
    pub fn write(&self, pdf: &mut Pdf, ids: &mut Ids, page_refs: &[Ref]) -> Option<Ref> {
        if !self.on {
            return None;
        }
        let root = ids.next();
        let document = ids.next();
        let own: Vec<Ref> = self.elems.iter().map(|_| ids.next()).collect();
        let is_item = |i: usize| matches!(self.elems[i].role, Role::ListItem { .. });
        let li: Vec<Option<Ref>> = (0..self.elems.len())
            .map(|i| is_item(i).then(|| ids.next()))
            .collect();
        let caption: Vec<Option<Ref>> = self
            .elems
            .iter()
            .map(|e| (e.role == Role::Figure && e.kids.iter().any(|k| !k.2)).then(|| ids.next()))
            .collect();

        // Top level, with consecutive list items grouped into one L.
        let mut top: Vec<Ref> = Vec::new();
        let mut lists: Vec<(Ref, Vec<usize>)> = Vec::new();
        let mut parent: Vec<Ref> = vec![document; self.elems.len()];
        for i in 0..self.elems.len() {
            if is_item(i) {
                if i == 0 || !is_item(i - 1) {
                    let l = ids.next();
                    top.push(l);
                    lists.push((l, Vec::new()));
                }
                let (l, items) = lists.last_mut().expect("list started");
                items.push(i);
                parent[i] = *l;
            } else {
                top.push(own[i]);
            }
        }

        let mcrs = |pdf_el: &mut pdf_writer::writers::StructElement,
                    kids: &mut dyn Iterator<Item = &(usize, i32, bool)>,
                    extra: Option<Ref>| {
            let mut ch = pdf_el.children();
            for &(p, mcid, _) in kids {
                ch.marked_content_ref()
                    .marked_content_id(mcid)
                    .page(page_refs[p]);
            }
            if let Some(r) = extra {
                ch.struct_element(r);
            }
        };

        for (i, e) in self.elems.iter().enumerate() {
            if let Some(li_ref) = li[i] {
                let mut item = pdf.struct_element(li_ref);
                item.kind(StructRole::LI).parent(parent[i]);
                item.children().struct_element(own[i]);
                item.finish();
            }
            let mut el = pdf.struct_element(own[i]);
            el.kind(struct_role(e.role))
                .parent(li[i].unwrap_or(parent[i]));
            if e.role == Role::Figure {
                el.alt(TextStr(&e.alt));
                mcrs(&mut el, &mut e.kids.iter().filter(|k| k.2), caption[i]);
            } else {
                mcrs(&mut el, &mut e.kids.iter(), None);
            }
            el.finish();
            if let Some(cap) = caption[i] {
                let mut c = pdf.struct_element(cap);
                c.kind(StructRole::Caption).parent(own[i]);
                mcrs(&mut c, &mut e.kids.iter().filter(|k| !k.2), None);
                c.finish();
            }
        }
        for (l, items) in &lists {
            let mut el = pdf.struct_element(*l);
            el.kind(StructRole::L).parent(document);
            let mut ch = el.children();
            for r in items.iter().filter_map(|&i| li[i]) {
                ch.struct_element(r);
            }
            ch.finish();
            el.finish();
        }
        let mut d = pdf.struct_element(document);
        d.kind(StructRole::Document).parent(root);
        let mut ch = d.children();
        for r in &top {
            ch.struct_element(*r);
        }
        ch.finish();
        d.finish();

        // Parent tree: for each page, the element owning each MCID.
        let arrays: Vec<Ref> = self.pages.iter().map(|_| ids.next()).collect();
        for (p, mcs) in self.pages.iter().enumerate() {
            let owners = mcs.iter().map(|&(e, image)| match caption[e] {
                Some(cap) if !image => cap,
                _ => own[e],
            });
            pdf.indirect(arrays[p]).array().items(owners);
        }
        let mut r = pdf
            .indirect(root)
            .start::<pdf_writer::writers::StructTreeRoot>();
        r.child(document);
        let mut tree = r.parent_tree();
        let mut nums = tree.nums();
        for (p, a) in arrays.iter().enumerate() {
            nums.insert(p as i32, *a);
        }
        nums.finish();
        tree.finish();
        r.parent_tree_next_key(self.pages.len() as i32);
        r.finish();
        Some(root)
    }
}
