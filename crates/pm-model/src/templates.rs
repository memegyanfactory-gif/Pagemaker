//! Built-in design templates (STY-05) and layout presets by page size (LAY-13).
//!
//! A template is a style sheet plus page-setup choices (margins, columns) that
//! are *computed from the page size*, so the same template looks right on a
//! 4 × 6 in pocket book and on A4. The base text size is chosen so a line holds
//! roughly 60–70 characters, the comfortable measure for continuous reading.

use crate::doc::{Align, Family, ParagraphStyle, StyleSheet};
use crate::page::{Insets, PageSetup};
use crate::units::Pt;

/// Names of the built-in templates, in menu order.
pub const TEMPLATES: [&str; 4] = ["Book", "Report", "Newsletter", "Academic"];

/// One-line description for the template picker.
pub fn describe(name: &str) -> &'static str {
    match name {
        "Book" => "Justified serif text, indented paragraphs, facing pages",
        "Report" => "Sans headings, open spacing, block paragraphs",
        "Newsletter" => "Columns, compact type, bold sans headlines",
        "Academic" => "One column, generous margins, footnote-friendly",
        _ => "",
    }
}

/// Average character width as a fraction of the font size (Source Serif text).
const CHAR_EM: f64 = 0.47;

/// Body size for a measure (column width) so that a line holds about `chars`
/// characters, rounded to half points and clamped to readable sizes.
pub fn body_size_for(measure: Pt, chars: f64) -> Pt {
    let size = measure.0 / (chars * CHAR_EM);
    Pt(((size * 2.0).round() / 2.0).clamp(7.0, 13.0))
}

fn column_width(setup: &PageSetup) -> Pt {
    let m = setup.margins;
    let w = setup.size.width - m.left - m.right;
    let n = setup.columns.max(1) as f64;
    Pt(((w.0 - setup.gutter.0 * (n - 1.0)) / n).max(1.0))
}

/// Page setup for a template at the setup's current page size.
pub fn setup_for(name: &str, base: &PageSetup) -> PageSetup {
    let mut s = base.clone();
    let w = s.size.width.0;
    let h = s.size.height.0;
    let min = Pt::from_mm(9.0).0;
    let clamp = |v: f64| Pt(v.max(min));
    match name {
        "Report" => {
            s.facing_pages = false;
            s.columns = 1;
            let side = clamp(w * 0.12);
            s.margins = Insets {
                top: clamp(h * 0.09),
                bottom: clamp(h * 0.10),
                left: side,
                right: side,
            };
        }
        "Newsletter" => {
            s.facing_pages = false;
            s.columns = if w >= Pt::from_mm(250.0).0 {
                4
            } else if w >= Pt::from_mm(160.0).0 {
                3
            } else if w >= Pt::from_mm(110.0).0 {
                2
            } else {
                1
            };
            s.gutter = Pt::from_mm(5.0);
            let m = clamp(w * 0.06);
            s.margins = Insets::uniform(m);
        }
        "Academic" => {
            s.facing_pages = false;
            s.columns = 1;
            let side = clamp(w * 0.15);
            s.margins = Insets {
                top: clamp(h * 0.10),
                bottom: clamp(h * 0.11),
                left: side,
                right: side,
            };
        }
        _ => {
            // Book: classic proportions, wider at the foot and the spine.
            s.facing_pages = true;
            s.columns = 1;
            s.margins = Insets {
                top: clamp(h * 0.085),
                bottom: clamp(h * 0.10),
                left: clamp(w * 0.125),
                right: clamp(w * 0.10),
            };
        }
    }
    s
}

/// Style sheet for a template at a base body size.
pub fn stylesheet(name: &str, base: Pt) -> StyleSheet {
    let b = base.0;
    let mut s = StyleSheet::book(base);
    s.template = name.to_string();
    match name {
        "Report" => {
            let block = ParagraphStyle {
                first_line_indent: Pt::ZERO,
                align: Align::Left,
                space_after: Pt(b * 0.7),
                leading: Pt((b * 1.45 * 4.0).round() / 4.0),
                ..s.body.clone()
            };
            s.body = block.clone();
            for (i, h) in s.headings.iter_mut().enumerate() {
                h.family = Family::Sans;
                h.bold = i < 4;
                h.italic = false;
                h.color = [0x11, 0x11, 0x11];
                h.space_before = Pt(b * [2.2, 1.6, 1.2, 1.0, 0.8, 0.8][i]);
                h.font_size = Pt(b * [2.1, 1.5, 1.2, 1.0, 1.0, 0.95][i]);
                h.leading = Pt(h.font_size.0 * 1.25);
            }
            s.list_item.leading = block.leading;
            s.list_item.space_after = Pt(b * 0.2);
            s.caption.family = Family::Sans;
            s.caption.italic = false;
            s.table_cell.family = Family::Sans;
            s.quote.leading = block.leading;
        }
        "Newsletter" => {
            s.body.first_line_indent = Pt(b * 1.0);
            s.body.leading = Pt((b * 1.3 * 4.0).round() / 4.0);
            for (i, h) in s.headings.iter_mut().enumerate() {
                h.family = Family::Sans;
                h.bold = true;
                h.italic = false;
                h.font_size = Pt(b * [2.4, 1.6, 1.25, 1.05, 1.0, 0.95][i]);
                h.leading = Pt(h.font_size.0 * 1.12);
                h.space_before = Pt(b * [1.6, 1.4, 1.0, 0.8, 0.8, 0.6][i]);
                h.space_after = Pt(b * 0.4);
            }
            s.caption.family = Family::Sans;
            s.table_cell.family = Family::Sans;
        }
        "Academic" => {
            s.body.first_line_indent = Pt(b * 2.0);
            s.body.leading = Pt((b * 1.5 * 4.0).round() / 4.0);
            for (i, h) in s.headings.iter_mut().enumerate() {
                h.font_size = Pt(b * [1.6, 1.3, 1.1, 1.0, 1.0, 1.0][i]);
                h.leading = Pt(h.font_size.0 * 1.25);
                h.align = if i == 0 { Align::Center } else { Align::Left };
                h.italic = i >= 3;
                h.bold = i < 3;
            }
            s.footnote.font_size = Pt(b * 0.82);
            s.footnote.leading = Pt(b * 0.82 * 1.3);
            s.footnote.align = Align::Justify;
        }
        _ => {}
    }
    s
}

/// Scale every size in a style sheet (body size control): font sizes, leading,
/// spacing and indents grow or shrink together, so custom edits survive.
pub fn scaled(sheet: &StyleSheet, factor: f64) -> StyleSheet {
    let mut s = sheet.clone();
    let f = |p: &mut ParagraphStyle| {
        p.font_size = Pt(p.font_size.0 * factor);
        p.leading = Pt(p.leading.0 * factor);
        p.space_before = Pt(p.space_before.0 * factor);
        p.space_after = Pt(p.space_after.0 * factor);
        p.first_line_indent = Pt(p.first_line_indent.0 * factor);
        p.left_indent = Pt(p.left_indent.0 * factor);
        p.right_indent = Pt(p.right_indent.0 * factor);
    };
    f(&mut s.body);
    s.headings.iter_mut().for_each(f);
    for p in [
        &mut s.list_item,
        &mut s.quote,
        &mut s.caption,
        &mut s.code,
        &mut s.footnote,
        &mut s.table_cell,
    ] {
        f(p);
    }
    for n in &mut s.custom {
        f(&mut n.style);
    }
    s
}

/// Apply a template to a document's setup and styles at its current page size:
/// margins and columns from the template, base size from the resulting measure.
pub fn apply(name: &str, setup: &PageSetup) -> (PageSetup, StyleSheet) {
    let s = setup_for(name, setup);
    let chars = match name {
        "Newsletter" => 45.0,
        "Report" => 75.0,
        "Academic" => 72.0,
        _ => 64.0,
    };
    let base = body_size_for(column_width(&s), chars);
    (s, stylesheet(name, base))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::find_preset;

    fn setup(name: &str) -> PageSetup {
        PageSetup::for_preset(&find_preset(name).unwrap())
    }

    #[test]
    fn base_size_tracks_page_size() {
        let (_, small) = apply("Book", &setup("A6"));
        let (_, mid) = apply("Book", &setup("A5"));
        let (_, big) = apply("Book", &setup("A4"));
        assert!(small.body.font_size < mid.body.font_size);
        assert!(mid.body.font_size <= big.body.font_size);
        assert!(
            (9.5..=11.5).contains(&mid.body.font_size.0),
            "{:?}",
            mid.body.font_size
        );
    }

    #[test]
    fn newsletter_gets_columns_on_wide_pages() {
        let (s, _) = apply("Newsletter", &setup("A4"));
        assert_eq!(s.columns, 3);
        let (s, _) = apply("Newsletter", &setup("A6"));
        assert_eq!(s.columns, 1);
    }

    #[test]
    fn every_template_is_named_and_described() {
        for t in TEMPLATES {
            let (_, st) = apply(t, &setup("Letter"));
            assert_eq!(st.template, t);
            assert!(!describe(t).is_empty());
        }
    }
}
