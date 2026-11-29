//! `styles.xml` and `numbering.xml`: style inheritance (IMP-03, IMP-04) and list
//! definitions (IMP-05).

use std::collections::{HashMap, HashSet};

use crate::common::Res;
use crate::xml::{Ev, Tag, Xml};

/// Superscript / subscript.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Vert {
    Baseline,
    Super,
    Sub,
}

/// Character formatting; `None` = inherit.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct RunProps {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    pub small_caps: Option<bool>,
    pub vert: Option<Vert>,
    pub font: Option<String>,
    /// Half-points.
    pub size: Option<u32>,
    /// `w:rStyle` (direct formatting only).
    pub style: Option<String>,
}

impl RunProps {
    /// Overlay `o` on top of `self`.
    pub fn over(&mut self, o: &RunProps) {
        macro_rules! take {
            ($($f:ident),*) => {$(
                if o.$f.is_some() {
                    self.$f = o.$f.clone();
                }
            )*};
        }
        take!(bold, italic, underline, strike, small_caps, vert, font, size, style);
    }
}

/// Paragraph properties we use; `None` = inherit.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ParaProps {
    pub style: Option<String>,
    /// 0-based outline level; 9 = body text.
    pub outline: Option<u8>,
    pub num_id: Option<u32>,
    pub ilvl: Option<u8>,
    pub page_break_before: Option<bool>,
    /// Left indent in twips.
    pub ind_left: Option<i64>,
}

impl ParaProps {
    pub fn over(&mut self, o: &ParaProps) {
        macro_rules! take {
            ($($f:ident),*) => {$(
                if o.$f.is_some() {
                    self.$f = o.$f.clone();
                }
            )*};
        }
        take!(style, outline, num_id, ilvl, page_break_before, ind_left);
    }
}

/// OOXML on/off value: present without `w:val`, or `w:val` not false.
pub(crate) fn on(t: &Tag) -> bool {
    !matches!(
        t.attr("w:val").map(str::to_ascii_lowercase).as_deref(),
        Some("0" | "false" | "off" | "none")
    )
}

/// Apply one element found inside `w:rPr`.
pub(crate) fn apply_rpr(t: &Tag, rp: &mut RunProps) {
    match t.name.as_str() {
        "w:b" => rp.bold = Some(on(t)),
        "w:i" => rp.italic = Some(on(t)),
        "w:u" => rp.underline = Some(on(t)),
        "w:strike" | "w:dstrike" => {
            let v = on(t);
            if v || t.name == "w:strike" {
                rp.strike = Some(v);
            }
        }
        "w:smallCaps" => rp.small_caps = Some(on(t)),
        "w:vertAlign" => {
            rp.vert = Some(match t.attr("w:val") {
                Some("superscript") => Vert::Super,
                Some("subscript") => Vert::Sub,
                _ => Vert::Baseline,
            })
        }
        "w:rFonts" => {
            if let Some(f) = t
                .attr("w:ascii")
                .or_else(|| t.attr("w:hAnsi"))
                .or_else(|| t.attr("w:cs"))
            {
                rp.font = Some(f.to_string());
            }
        }
        "w:sz" => {
            if let Some(v) = t.int("w:val").filter(|v| *v > 0 && *v < 10_000) {
                rp.size = Some(v as u32);
            }
        }
        "w:rStyle" => rp.style = t.attr("w:val").map(str::to_string),
        _ => {}
    }
}

/// Apply one element found inside `w:pPr`.
pub(crate) fn apply_ppr(t: &Tag, pp: &mut ParaProps) {
    match t.name.as_str() {
        "w:pStyle" => pp.style = t.attr("w:val").map(str::to_string),
        "w:outlineLvl" => {
            pp.outline = t.int("w:val").map(|v| v.clamp(0, 9) as u8);
        }
        "w:numId" => pp.num_id = t.int("w:val").map(|v| v.max(0) as u32),
        "w:ilvl" => pp.ilvl = t.int("w:val").map(|v| v.clamp(0, 8) as u8),
        "w:pageBreakBefore" => pp.page_break_before = Some(on(t)),
        "w:ind" => {
            if let Some(v) = t.int("w:left").or_else(|| t.int("w:start")) {
                pp.ind_left = Some(v);
            }
        }
        _ => {}
    }
}

/// Elements whose subtree holds *previous* formatting (tracked changes) or
/// otherwise must not be read as current properties.
pub(crate) fn is_change_record(name: &str) -> bool {
    matches!(
        name,
        "w:pPrChange"
            | "w:rPrChange"
            | "w:tblPrChange"
            | "w:trPrChange"
            | "w:tcPrChange"
            | "w:sectPrChange"
            | "w:tblGridChange"
            | "w:numberingChange"
            | "mc:Fallback"
    )
}

/// Read the rest of a `w:rPr` element.
pub(crate) fn read_rpr(x: &mut Xml, rp: &mut RunProps) -> Res<()> {
    loop {
        match x.next()? {
            Ev::Start(t) if is_change_record(&t.name) => x.skip()?,
            Ev::Start(t) => apply_rpr(&t, rp),
            Ev::End(n) if n == "w:rPr" => return Ok(()),
            Ev::Eof => return Err(crate::common::fail("unexpected end of XML in w:rPr")),
            _ => {}
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct StyleDef {
    pub name: String,
    pub kind: String,
    pub based_on: Option<String>,
    pub ppr: ParaProps,
    pub rpr: RunProps,
    pub default: bool,
}

/// Resolved paragraph style: properties after walking the `basedOn` chain.
#[derive(Debug, Clone, Default)]
pub(crate) struct Resolved {
    pub name: String,
    pub ppr: ParaProps,
    pub rpr: RunProps,
}

#[derive(Debug, Default)]
pub(crate) struct Styles {
    pub defs: HashMap<String, StyleDef>,
    pub doc_rpr: RunProps,
    pub default_para: Option<String>,
    resolved: HashMap<String, Resolved>,
}

impl Styles {
    pub fn parse(src: &str) -> Res<Styles> {
        let mut s = Styles::default();
        let mut x = Xml::new(src);
        let mut cur: Option<(String, StyleDef)> = None;
        let (mut in_ppr, mut in_rpr, mut in_defaults) = (false, false, false);
        loop {
            match x.next()? {
                Ev::Eof => break,
                Ev::Start(t) => match t.name.as_str() {
                    n if is_change_record(n) => x.skip()?,
                    "w:tblStylePr" | "w:latentStyles" | "w:tblPr" | "w:trPr" | "w:tcPr" => {
                        x.skip()?
                    }
                    "w:docDefaults" => in_defaults = true,
                    "w:style" => {
                        let id = t.attr("w:styleId").unwrap_or_default().to_string();
                        let def = StyleDef {
                            kind: t.attr("w:type").unwrap_or("paragraph").to_string(),
                            default: t.attr("w:default").is_some_and(|v| v == "1" || v == "true"),
                            ..StyleDef::default()
                        };
                        cur = Some((id, def));
                    }
                    "w:name" => {
                        if let Some((_, d)) = &mut cur {
                            d.name = t.attr("w:val").unwrap_or_default().to_string();
                        }
                    }
                    "w:basedOn" => {
                        if let Some((_, d)) = &mut cur {
                            d.based_on = t.attr("w:val").map(str::to_string);
                        }
                    }
                    "w:pPr" => in_ppr = true,
                    "w:rPr" => in_rpr = true,
                    _ => {
                        if in_rpr {
                            if let Some((_, d)) = &mut cur {
                                apply_rpr(&t, &mut d.rpr);
                            } else if in_defaults {
                                apply_rpr(&t, &mut s.doc_rpr);
                            }
                        } else if in_ppr {
                            if let Some((_, d)) = &mut cur {
                                apply_ppr(&t, &mut d.ppr);
                            }
                        }
                    }
                },
                Ev::End(n) => match n.as_str() {
                    "w:docDefaults" => in_defaults = false,
                    "w:pPr" => in_ppr = false,
                    "w:rPr" => in_rpr = false,
                    "w:style" => {
                        if let Some((id, d)) = cur.take() {
                            if d.default && d.kind == "paragraph" {
                                s.default_para = Some(id.clone());
                            }
                            s.defs.entry(id).or_insert(d);
                        }
                    }
                    _ => {}
                },
                Ev::Text(_) => {}
            }
        }
        // Resolve every style's inheritance chain once.
        let ids: Vec<String> = s.defs.keys().cloned().collect();
        for id in ids {
            let r = s.resolve_chain(&id);
            s.resolved.insert(id, r);
        }
        Ok(s)
    }

    fn resolve_chain(&self, id: &str) -> Resolved {
        let mut chain = Vec::new();
        let mut seen = HashSet::new();
        let mut cur = Some(id.to_string());
        while let Some(c) = cur {
            if !seen.insert(c.clone()) || chain.len() > 32 {
                break;
            }
            let Some(d) = self.defs.get(&c) else { break };
            chain.push(d);
            cur = d.based_on.clone();
        }
        let mut r = Resolved {
            name: self
                .defs
                .get(id)
                .map(|d| d.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| id.to_string()),
            ..Resolved::default()
        };
        for d in chain.iter().rev() {
            r.ppr.over(&d.ppr);
            r.rpr.over(&d.rpr);
        }
        r.ppr.style = None;
        r.rpr.style = None;
        r
    }

    /// A paragraph or character style after inheritance.
    pub fn get(&self, id: &str) -> Option<&Resolved> {
        self.resolved.get(id)
    }

    /// The paragraph style to use for an explicit `w:pStyle` (or the default style).
    pub fn para(&self, id: Option<&str>) -> Option<(&str, &Resolved)> {
        let id = id
            .filter(|i| self.resolved.contains_key(*i))
            .or(self.default_para.as_deref())?;
        self.resolved
            .get_key_value(id)
            .map(|(k, v)| (k.as_str(), v))
    }
}

/// Built-in heading level from a style name or ID ("heading 2", "Heading2", "Title").
pub(crate) fn heading_level_from_name(name: &str, id: &str) -> Option<u8> {
    for n in [name, id] {
        let l = n.to_ascii_lowercase().replace([' ', '_', '-'], "");
        if l == "title" {
            return Some(1);
        }
        if l == "subtitle" {
            return Some(2);
        }
        if let Some(rest) = l.strip_prefix("heading") {
            if let Ok(v) = rest.parse::<u8>() {
                return Some(v.clamp(1, 6));
            }
        }
    }
    None
}

// ---------------------------------------------------------------- numbering (IMP-05)

#[derive(Debug, Clone, Default)]
pub(crate) struct Level {
    pub fmt: String,
    pub start: u32,
}

#[derive(Debug, Clone, Default)]
struct AbstractNum {
    levels: HashMap<u8, Level>,
    num_style_link: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct Num {
    abs: String,
    start_overrides: HashMap<u8, u32>,
    level_overrides: HashMap<u8, Level>,
}

/// What a numbered paragraph shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ListInfo {
    pub level: u8,
    pub ordered: bool,
    /// `numFmt` "none": numbering without a visible marker.
    pub no_marker: bool,
    pub value: u32,
}

#[derive(Debug, Default)]
pub(crate) struct Numbering {
    abstracts: HashMap<String, AbstractNum>,
    nums: HashMap<u32, Num>,
    counters: HashMap<String, [Option<u32>; 9]>,
    overridden: HashSet<(u32, u8)>,
}

impl Numbering {
    pub fn parse(src: &str) -> Res<Numbering> {
        let mut n = Numbering::default();
        let mut x = Xml::new(src);
        let mut abs: Option<(String, AbstractNum)> = None;
        let mut num: Option<(u32, Num)> = None;
        let mut lvl: Option<(u8, Level)> = None;
        let mut override_lvl: Option<u8> = None;
        loop {
            match x.next()? {
                Ev::Eof => break,
                Ev::Start(t) => match t.name.as_str() {
                    nm if is_change_record(nm) => x.skip()?,
                    "w:pPr" | "w:rPr" => x.skip()?,
                    "w:abstractNum" => {
                        let id = t.attr("w:abstractNumId").unwrap_or_default().to_string();
                        abs = Some((id, AbstractNum::default()));
                    }
                    "w:num" => {
                        let id = t.int("w:numId").unwrap_or(-1).max(0) as u32;
                        num = Some((id, Num::default()));
                    }
                    "w:abstractNumId" => {
                        if let Some((_, nm)) = &mut num {
                            nm.abs = t.attr("w:val").unwrap_or_default().to_string();
                        }
                    }
                    "w:lvlOverride" => {
                        override_lvl = t.int("w:ilvl").map(|v| v.clamp(0, 8) as u8);
                    }
                    "w:startOverride" => {
                        if let (Some((_, nm)), Some(l)) = (&mut num, override_lvl) {
                            let v = t.int("w:val").unwrap_or(1).clamp(0, 1_000_000) as u32;
                            nm.start_overrides.insert(l, v);
                        }
                    }
                    "w:lvl" => {
                        let il = t.int("w:ilvl").unwrap_or(0).clamp(0, 8) as u8;
                        lvl = Some((
                            il,
                            Level {
                                fmt: "decimal".into(),
                                start: 1,
                            },
                        ));
                    }
                    "w:numFmt" => {
                        if let Some((_, l)) = &mut lvl {
                            l.fmt = t.attr("w:val").unwrap_or("decimal").to_string();
                        }
                    }
                    "w:start" => {
                        if let Some((_, l)) = &mut lvl {
                            l.start = t.int("w:val").unwrap_or(1).clamp(0, 1_000_000) as u32;
                        }
                    }
                    "w:numStyleLink" => {
                        if let Some((_, a)) = &mut abs {
                            a.num_style_link = t.attr("w:val").map(str::to_string);
                        }
                    }
                    _ => {}
                },
                Ev::End(nm) => match nm.as_str() {
                    "w:lvl" => {
                        if let Some((il, l)) = lvl.take() {
                            if let Some((_, nmb)) = &mut num {
                                if override_lvl.is_some() {
                                    nmb.level_overrides.insert(il, l);
                                }
                            } else if let Some((_, a)) = &mut abs {
                                a.levels.insert(il, l);
                            }
                        }
                    }
                    "w:lvlOverride" => override_lvl = None,
                    "w:abstractNum" => {
                        if let Some((id, a)) = abs.take() {
                            n.abstracts.insert(id, a);
                        }
                    }
                    "w:num" => {
                        if let Some((id, nmb)) = num.take() {
                            n.nums.insert(id, nmb);
                        }
                    }
                    _ => {}
                },
                Ev::Text(_) => {}
            }
        }
        Ok(n)
    }

    /// The abstract definition behind a num, following `numStyleLink`.
    fn abstract_for(&self, num_id: u32, styles: &Styles) -> Option<(String, &AbstractNum)> {
        let mut id = self.nums.get(&num_id)?.abs.clone();
        for _ in 0..8 {
            let a = self.abstracts.get(&id)?;
            match &a.num_style_link {
                Some(link) if a.levels.is_empty() => {
                    let linked = styles.get(link)?.ppr.num_id?;
                    id = self.nums.get(&linked)?.abs.clone();
                }
                _ => return Some((id, a)),
            }
        }
        None
    }

    /// Advance the counters for a numbered paragraph and say what it shows.
    pub fn next(&mut self, num_id: u32, ilvl: u8, styles: &Styles) -> Option<ListInfo> {
        if num_id == 0 {
            return None;
        }
        let ilvl = ilvl.min(8);
        let (abs_id, a) = self.abstract_for(num_id, styles)?;
        let num = self.nums.get(&num_id)?;
        let level = num
            .level_overrides
            .get(&ilvl)
            .or_else(|| a.levels.get(&ilvl))
            .cloned()
            .unwrap_or(Level {
                fmt: "bullet".into(),
                start: 1,
            });
        let start_override = num.start_overrides.get(&ilvl).copied();
        let counters = self.counters.entry(abs_id).or_insert([None; 9]);
        let li = ilvl as usize;
        let mut start = level.start;
        if let Some(s) = start_override {
            start = s;
            if self.overridden.insert((num_id, ilvl)) {
                counters[li] = None;
            }
        }
        let value = counters[li].map_or(start, |v| v + 1);
        counters[li] = Some(value);
        for c in counters.iter_mut().skip(li + 1) {
            *c = None;
        }
        let fmt = level.fmt.as_str();
        Some(ListInfo {
            level: ilvl + 1,
            ordered: fmt != "bullet" && fmt != "none",
            no_marker: fmt == "none",
            value,
        })
    }
}
