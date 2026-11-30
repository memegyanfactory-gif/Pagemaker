//! Built-in design templates (STY-05) used by `apply_template` and layout
//! suggestions: a style sheet plus page-setup tweaks, all derived from
//! [`StyleSheet::book`].

use pm_model::doc::{Align, Family, ParagraphStyle, StyleSheet};
use pm_model::page::PageSetup;
use pm_model::units::Pt;

pub const TEMPLATES: [&str; 4] = ["Book", "Report", "Newsletter", "Academic"];

/// Canonical template name for user input ("report" → "Report").
pub fn canonical(name: &str) -> Option<&'static str> {
    TEMPLATES
        .into_iter()
        .find(|t| t.eq_ignore_ascii_case(name.trim()))
}

/// Style sheet for a template at a base body size. `None` for unknown names.
pub fn stylesheet(name: &str, base_pt: f64) -> Option<StyleSheet> {
    let name = canonical(name)?;
    let base = Pt(base_pt.clamp(6.0, 24.0));
    let b = base.0;
    let mut s = StyleSheet::book(base);
    s.template = name.to_string();
    match name {
        "Book" => {}
        "Report" => {
            // Sans headings, ragged-right body, no indent, space between paragraphs.
            for h in &mut s.headings {
                h.family = Family::Sans;
            }
            s.body.align = Align::Left;
            s.body.first_line_indent = Pt::ZERO;
            s.body.space_after = Pt(b * 0.6);
            s.body.hyphenate = false;
            for st in [&mut s.list_item, &mut s.quote] {
                st.space_after = Pt(b * 0.3);
            }
            s.caption.family = Family::Sans;
            s.table_cell.family = Family::Sans;
        }
        "Newsletter" => {
            // Narrow columns: compact sans headings, justified body with hyphenation.
            let scale = [1.8, 1.3, 1.1, 1.0, 1.0, 0.95];
            for (h, k) in s.headings.iter_mut().zip(scale) {
                h.family = Family::Sans;
                h.font_size = Pt(b * k);
                h.leading = Pt(b * k * 1.15);
                h.space_before = Pt(b * 0.9);
                h.space_after = Pt(b * 0.3);
            }
            s.body.first_line_indent = Pt(b);
            s.body.hyphenate = true;
            s.caption.family = Family::Sans;
            s.list_item.left_indent = Pt(b);
        }
        "Academic" => {
            // Restrained, numbered-looking heading sizes; single column; footnotes.
            let sizes = [1.4, 1.2, 1.05, 1.0, 1.0, 1.0];
            for (i, (h, k)) in s.headings.iter_mut().zip(sizes).enumerate() {
                h.font_size = Pt(b * k);
                h.leading = Pt(b * k * 1.25);
                h.space_before = Pt(b * if i == 0 { 1.8 } else { 1.2 });
                h.space_after = Pt(b * 0.5);
                h.bold = i < 4;
                h.italic = i >= 3;
            }
            s.headings[0].align = Align::Center;
            s.body.leading = Pt((b * 1.4 * 4.0).round() / 4.0);
            s.body.first_line_indent = Pt(b * 1.5);
            s.quote.italic = false;
            s.quote.font_size = Pt(b * 0.92);
            s.footnote = ParagraphStyle {
                font_size: Pt(b * 0.8),
                leading: Pt(b * 0.8 * 1.25),
                first_line_indent: Pt(b * 0.8),
                align: Align::Justify,
                ..s.footnote.clone()
            };
        }
        _ => unreachable!("canonical() returned a known template"),
    }
    Some(s)
}

/// Suggested base body size for a template.
pub fn default_base_pt(name: &str) -> f64 {
    match canonical(name) {
        Some("Newsletter") => 9.5,
        Some("Academic") => 11.0,
        Some("Report") => 10.5,
        _ => 10.0,
    }
}

/// Columns for a template on a page with this text-area width.
pub fn columns_for(name: &str, text_width: Pt) -> u32 {
    match canonical(name) {
        Some("Newsletter") if text_width.to_in() >= 6.5 => 3,
        Some("Newsletter") if text_width.to_in() >= 4.0 => 2,
        _ => 1,
    }
}

/// Page setup with the template's tweaks applied (columns, gutter, facing pages).
pub fn setup_for(name: &str, setup: &PageSetup) -> PageSetup {
    let mut s = setup.clone();
    let text_width = s.size.width - s.margins.left - s.margins.right;
    s.columns = columns_for(name, text_width);
    s.gutter = match canonical(name) {
        Some("Newsletter") => Pt(14.0),
        _ => Pt(18.0),
    };
    if canonical(name) == Some("Book") {
        s.facing_pages = true;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_differ_as_described() {
        let book = stylesheet("Book", 10.0).unwrap();
        let report = stylesheet("report", 10.0).unwrap();
        assert_eq!(report.template, "Report");
        assert_eq!(report.headings[0].family, Family::Sans);
        assert_eq!(report.body.align, Align::Left);
        assert_eq!(report.body.first_line_indent, Pt::ZERO);
        assert!(report.body.space_after > Pt::ZERO);
        assert_eq!(book.body.align, Align::Justify);
        let acad = stylesheet("Academic", 11.0).unwrap();
        assert!(acad.headings[0].font_size < book.headings[0].font_size * 1.1);
        assert!(stylesheet("Fancy", 10.0).is_none());
        assert_eq!(columns_for("Newsletter", Pt::from_in(7.5)), 3);
        assert_eq!(columns_for("Report", Pt::from_in(7.5)), 1);
    }
}
