//! Tagged-PDF structure tree (IMP-15): maps (page, MCID) to the structure role and
//! its position in the logical reading order.
//!
//! Limits: only marked-content references are followed (object references to
//! annotations are ignored); attributes, `/ActualText` and `/Alt` are not read;
//! role-map chains are followed up to 8 steps.

use std::collections::HashMap;

use hayro_syntax::object::dict::keys;
use hayro_syntax::object::{Dict, Name, Object, ObjectIdentifier};
use hayro_syntax::Pdf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagRole {
    Heading(u8),
    Paragraph,
    /// List item content; the value is the list nesting depth (1 = top level).
    ListItem(u8),
    /// List label (bullet or number).
    Label(u8),
    Caption,
    Figure,
    Table,
    Code,
    Note,
    Quote,
    Other,
}

#[derive(Debug, Clone, Copy)]
pub struct Tag {
    pub role: TagRole,
    /// Position in the structure tree's depth-first order.
    pub order: usize,
}

#[derive(Debug, Default)]
pub struct Tags {
    pub map: HashMap<(ObjectIdentifier, i32), Tag>,
}

impl Tags {
    pub fn get(&self, page: Option<ObjectIdentifier>, mcid: i32) -> Option<Tag> {
        self.map.get(&(page?, mcid)).copied()
    }
}

struct Walker<'a> {
    role_map: Option<Dict<'a>>,
    tags: Tags,
    order: usize,
    nodes: usize,
}

/// Read the structure tree, if the document is tagged and has marked content.
pub fn read(pdf: &Pdf) -> Option<Tags> {
    let xref = pdf.xref();
    let catalog = xref.get::<Dict<'_>>(xref.root_id())?;
    let root = catalog.get::<Dict<'_>>(keys::STRUCT_TREE_ROOT)?;
    let mut w = Walker {
        role_map: root.get::<Dict<'_>>(keys::ROLE_MAP),
        tags: Tags::default(),
        order: 0,
        nodes: 0,
    };
    let kids = root.get::<Object<'_>>(b"K")?;
    let mut chain = Vec::new();
    w.kids(&kids, None, &mut chain, 0);
    (!w.tags.map.is_empty()).then_some(w.tags)
}

impl<'a> Walker<'a> {
    fn std_role(&self, name: &[u8]) -> Vec<u8> {
        let mut cur = name.to_vec();
        for _ in 0..8 {
            let next = self
                .role_map
                .as_ref()
                .and_then(|m| m.get::<Name<'_>>(&cur[..]))
                .map(|n| n.as_ref().to_vec());
            match next {
                Some(n) if n != cur => cur = n,
                _ => break,
            }
        }
        cur
    }

    fn kids(
        &mut self,
        k: &Object<'a>,
        page: Option<ObjectIdentifier>,
        chain: &mut Vec<Vec<u8>>,
        depth: usize,
    ) {
        if depth > 100 || self.nodes > 2_000_000 {
            return;
        }
        self.nodes += 1;
        match k {
            Object::Number(n) => {
                let mcid = n.as_i64() as i32;
                if let Some(p) = page {
                    let role = role_of(chain);
                    let order = self.order;
                    self.order += 1;
                    self.tags
                        .map
                        .entry((p, mcid))
                        .or_insert(Tag { role, order });
                }
            }
            Object::Array(a) => {
                for item in a.iter::<Object<'_>>() {
                    self.kids(&item, page, chain, depth + 1);
                }
            }
            Object::Dict(d) => self.element(d, page, chain, depth),
            _ => {}
        }
    }

    fn element(
        &mut self,
        d: &Dict<'a>,
        page: Option<ObjectIdentifier>,
        chain: &mut Vec<Vec<u8>>,
        depth: usize,
    ) {
        let pg = d.get_ref(b"Pg").map(ObjectIdentifier::from).or(page);
        let ty = d.get::<Name<'_>>(keys::TYPE);
        match ty.as_deref() {
            Some(b"MCR") => {
                if let (Some(mcid), Some(p)) = (d.get::<i32>(keys::MCID), pg) {
                    let role = role_of(chain);
                    let order = self.order;
                    self.order += 1;
                    self.tags
                        .map
                        .entry((p, mcid))
                        .or_insert(Tag { role, order });
                }
                return;
            }
            Some(b"OBJR") => return,
            _ => {}
        }
        let s = d
            .get::<Name<'_>>(b"S")
            .map(|n| self.std_role(n.as_ref()))
            .unwrap_or_default();
        chain.push(s);
        if let Some(k) = d.get::<Object<'_>>(b"K") {
            self.kids(&k, pg, chain, depth + 1);
        }
        chain.pop();
    }
}

fn role_of(chain: &[Vec<u8>]) -> TagRole {
    let lists = chain.iter().filter(|r| r.as_slice() == b"L").count() as u8;
    // Innermost meaningful role wins, except that list membership is sticky.
    for r in chain.iter().rev() {
        let role = match r.as_slice() {
            b"H1" | b"Title" => TagRole::Heading(1),
            b"H2" => TagRole::Heading(2),
            b"H3" => TagRole::Heading(3),
            b"H4" => TagRole::Heading(4),
            b"H5" => TagRole::Heading(5),
            b"H6" => TagRole::Heading(6),
            b"H" => TagRole::Heading(1),
            b"Lbl" if lists > 0 => TagRole::Label(lists),
            b"LI" | b"LBody" => TagRole::ListItem(lists.max(1)),
            b"Caption" => TagRole::Caption,
            b"Figure" | b"Formula" => TagRole::Figure,
            b"Table" | b"TR" | b"TD" | b"TH" | b"THead" | b"TBody" | b"TFoot" => TagRole::Table,
            b"Code" => TagRole::Code,
            b"Note" | b"FENote" => TagRole::Note,
            b"BlockQuote" | b"Quote" => TagRole::Quote,
            b"P" => {
                if lists > 0 && chain.iter().any(|x| x.as_slice() == b"LBody") {
                    TagRole::ListItem(lists)
                } else {
                    TagRole::Paragraph
                }
            }
            _ => continue,
        };
        return role;
    }
    TagRole::Other
}
