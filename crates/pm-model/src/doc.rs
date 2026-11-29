//! Semantic layer of the document model (architecture §2.1).
//!
//! A document holds *stories*; a story is an ordered list of *blocks* with stable
//! IDs. Layout never mutates this tree: frames, lines and pages are derived from it.

use crate::page::PageSetup;
use crate::units::Pt;

/// Stable identifier for a block. Never reused within a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(pub u64);

/// Stable identifier for a story.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StoryId(pub u64);

/// Semantic role of a block. Styles are chosen from the role (STY-03).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    Heading(u8),
    Paragraph,
    ListItem { level: u8, ordered: bool },
    BlockQuote,
    Caption,
}

/// Inline formatting flags on a run of text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Emphasis {
    pub italic: bool,
    pub bold: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub text: String,
    pub emphasis: Emphasis,
}

impl Run {
    pub fn plain(text: impl Into<String>) -> Run {
        Run {
            text: text.into(),
            emphasis: Emphasis::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub id: BlockId,
    pub role: Role,
    pub runs: Vec<Run>,
}

impl Block {
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Story {
    pub id: StoryId,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Justify,
    Center,
    Right,
}

/// Paragraph style. In Phase 0 a style is resolved per role; named, user-editable
/// style sheets arrive with STY-01.
#[derive(Debug, Clone, PartialEq)]
pub struct ParagraphStyle {
    pub font_size: Pt,
    pub leading: Pt,
    pub space_before: Pt,
    pub space_after: Pt,
    pub first_line_indent: Pt,
    pub left_indent: Pt,
    pub align: Align,
    pub hyphenate: bool,
    pub keep_with_next: bool,
    pub bold: bool,
    pub italic: bool,
    /// Minimum lines kept together at the bottom (orphans) / top (widows) of a frame.
    pub orphans: u8,
    pub widows: u8,
}

/// Role → style mapping for a document (STY-03).
#[derive(Debug, Clone, PartialEq)]
pub struct StyleSheet {
    pub body: ParagraphStyle,
    pub headings: [ParagraphStyle; 3],
    pub list_item: ParagraphStyle,
    pub quote: ParagraphStyle,
    pub caption: ParagraphStyle,
}

impl StyleSheet {
    /// A book-like default scaled to a base body size.
    pub fn book(base: Pt) -> StyleSheet {
        let b = base.0;
        let body = ParagraphStyle {
            font_size: base,
            leading: Pt((b * 1.35 * 4.0).round() / 4.0),
            space_before: Pt::ZERO,
            space_after: Pt::ZERO,
            first_line_indent: Pt(b * 1.5),
            left_indent: Pt::ZERO,
            align: Align::Justify,
            hyphenate: true,
            keep_with_next: false,
            bold: false,
            italic: false,
            orphans: 2,
            widows: 2,
        };
        let heading = |scale: f64, before: f64, after: f64| ParagraphStyle {
            font_size: Pt(b * scale),
            leading: Pt(b * scale * 1.2),
            space_before: Pt(b * before),
            space_after: Pt(b * after),
            first_line_indent: Pt::ZERO,
            align: Align::Left,
            hyphenate: false,
            keep_with_next: true,
            bold: true,
            ..body.clone()
        };
        StyleSheet {
            headings: [
                heading(2.0, 2.0, 1.0),
                heading(1.4, 1.6, 0.6),
                heading(1.15, 1.2, 0.4),
            ],
            list_item: ParagraphStyle {
                first_line_indent: Pt::ZERO,
                left_indent: Pt(b * 1.5),
                align: Align::Left,
                ..body.clone()
            },
            quote: ParagraphStyle {
                first_line_indent: Pt::ZERO,
                left_indent: Pt(b * 2.0),
                space_before: Pt(b * 0.5),
                space_after: Pt(b * 0.5),
                italic: true,
                ..body.clone()
            },
            caption: ParagraphStyle {
                font_size: Pt(b * 0.85),
                leading: Pt(b * 0.85 * 1.3),
                first_line_indent: Pt::ZERO,
                align: Align::Left,
                ..body.clone()
            },
            body,
        }
    }

    pub fn for_role(&self, role: Role) -> &ParagraphStyle {
        match role {
            Role::Heading(l) => &self.headings[(l.clamp(1, 3) - 1) as usize],
            Role::Paragraph => &self.body,
            Role::ListItem { .. } => &self.list_item,
            Role::BlockQuote => &self.quote,
            Role::Caption => &self.caption,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub setup: PageSetup,
    pub styles: StyleSheet,
    pub stories: Vec<Story>,
    next_id: u64,
}

impl Document {
    pub fn new(setup: PageSetup, styles: StyleSheet) -> Document {
        Document {
            setup,
            styles,
            stories: Vec::new(),
            next_id: 1,
        }
    }

    fn fresh(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn add_story(&mut self) -> StoryId {
        let id = StoryId(self.fresh());
        self.stories.push(Story {
            id,
            blocks: Vec::new(),
        });
        id
    }

    pub fn push_block(&mut self, story: StoryId, role: Role, runs: Vec<Run>) -> BlockId {
        let id = BlockId(self.fresh());
        let s = self
            .stories
            .iter_mut()
            .find(|s| s.id == story)
            .expect("story exists");
        s.blocks.push(Block { id, role, runs });
        id
    }

    /// Build a single-story document from lightweight Markdown-ish text:
    /// `# ` / `## ` / `### ` headings, `- ` bullets, `1. ` numbered items, `> ` quotes,
    /// blank-line-separated paragraphs. (Stand-in until the real importers, IMP-11.)
    pub fn from_simple_markdown(setup: PageSetup, styles: StyleSheet, src: &str) -> Document {
        let mut d = Document::new(setup, styles);
        let story = d.add_story();
        let mut para = String::new();
        let flush = |d: &mut Document, para: &mut String| {
            if !para.trim().is_empty() {
                d.push_block(
                    story,
                    Role::Paragraph,
                    vec![Run::plain(para.trim().to_string())],
                );
            }
            para.clear();
        };
        for line in src.lines() {
            let t = line.trim();
            if t.is_empty() {
                flush(&mut d, &mut para);
                continue;
            }
            let hashes = t.chars().take_while(|&c| c == '#').count();
            let numbered = t
                .split_once(". ")
                .filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
            let (role, text) = if (1..=3).contains(&hashes) && t[hashes..].starts_with(' ') {
                (Some(Role::Heading(hashes as u8)), t[hashes + 1..].trim())
            } else if let Some(rest) = t.strip_prefix("- ") {
                (
                    Some(Role::ListItem {
                        level: 1,
                        ordered: false,
                    }),
                    rest,
                )
            } else if let Some((_, rest)) = numbered {
                (
                    Some(Role::ListItem {
                        level: 1,
                        ordered: true,
                    }),
                    rest,
                )
            } else if let Some(rest) = t.strip_prefix("> ") {
                (Some(Role::BlockQuote), rest)
            } else {
                (None, t)
            };
            match role {
                Some(r) => {
                    flush(&mut d, &mut para);
                    d.push_block(story, r, vec![Run::plain(text.to_string())]);
                }
                None => {
                    if !para.is_empty() {
                        para.push(' ');
                    }
                    para.push_str(text);
                }
            }
        }
        flush(&mut d, &mut para);
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::{find_preset, PageSetup};

    fn setup() -> PageSetup {
        PageSetup::for_preset(&find_preset("A5").unwrap())
    }

    #[test]
    fn ids_are_unique_and_stable() {
        let mut d = Document::new(setup(), StyleSheet::book(Pt(10.0)));
        let s = d.add_story();
        let a = d.push_block(s, Role::Paragraph, vec![Run::plain("a")]);
        let b = d.push_block(s, Role::Paragraph, vec![Run::plain("b")]);
        assert_ne!(a, b);
        assert_ne!(a.0, s.0);
    }

    #[test]
    fn simple_markdown_roles() {
        let src = "# Title\n\nFirst line\ncontinues here.\n\n## Part\n- one\n- two\n1. first\n> quoted\n\nLast.";
        let d = Document::from_simple_markdown(setup(), StyleSheet::book(Pt(10.0)), src);
        let roles: Vec<Role> = d.stories[0].blocks.iter().map(|b| b.role).collect();
        assert_eq!(
            roles,
            vec![
                Role::Heading(1),
                Role::Paragraph,
                Role::Heading(2),
                Role::ListItem {
                    level: 1,
                    ordered: false
                },
                Role::ListItem {
                    level: 1,
                    ordered: false
                },
                Role::ListItem {
                    level: 1,
                    ordered: true
                },
                Role::BlockQuote,
                Role::Paragraph,
            ]
        );
        assert_eq!(d.stories[0].blocks[1].text(), "First line continues here.");
    }

    #[test]
    fn style_lookup_clamps_heading_levels() {
        let s = StyleSheet::book(Pt(10.0));
        assert_eq!(s.for_role(Role::Heading(6)), &s.headings[2]);
        assert!(s.for_role(Role::Heading(1)).font_size > s.body.font_size);
    }
}
