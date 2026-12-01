//! AI-04 layout suggestions on import: template, base size, margins and
//! columns for a page size, with a deterministic rules fallback.

use pm_model::doc::{Document, Role};
use pm_model::edit::Command;
use pm_model::page::{Insets, PageSize};
use pm_model::units::Pt;
use serde::Serialize;
use serde_json::{json, Value};

use crate::config::AiConfig;
use crate::provider::{Message, Provider, Request};
use crate::templates;

/// Average character width as a fraction of the font size (text faces).
const CHAR_WIDTH_EM: f64 = 0.48;
pub const MEASURE_MIN: f64 = 55.0;
pub const MEASURE_MAX: f64 = 75.0;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LayoutSuggestion {
    pub template: String,
    pub body_pt: f64,
    /// `left` = inside, `right` = outside.
    pub margins: Insets,
    pub columns: u32,
    pub gutter: Pt,
    pub page: PageSize,
    /// Estimated characters per line of body text.
    pub chars_per_line: f64,
    pub reason: String,
    /// Produced by the model (else by the rules).
    pub from_ai: bool,
}

impl LayoutSuggestion {
    /// The suggestion as one undoable command (styles + page setup). Custom
    /// paragraph and character styles are kept.
    pub fn to_command(&self, doc: &Document) -> Command {
        let mut st = templates::stylesheet(&self.template, self.body_pt)
            .unwrap_or_else(|| pm_model::doc::StyleSheet::book(Pt(self.body_pt)));
        st.custom = doc.styles.custom.clone();
        st.char_styles = doc.styles.char_styles.clone();
        let mut setup = templates::setup_for(&self.template, &doc.setup);
        setup.size = self.page;
        setup.margins = self.margins;
        setup.columns = self.columns;
        setup.gutter = self.gutter;
        Command::Batch(vec![
            Command::SetStyles(Box::new(st)),
            Command::SetSetup(Box::new(setup)),
        ])
    }
}

/// Characters per line for a body size and column width.
pub fn chars_per_line(body_pt: f64, column_width: Pt) -> f64 {
    column_width.0 / (body_pt * CHAR_WIDTH_EM)
}

fn column_width(page: PageSize, m: &Insets, columns: u32, gutter: Pt) -> Pt {
    let text = page.width.0 - m.left.0 - m.right.0;
    let c = columns.max(1) as f64;
    Pt((text - gutter.0 * (c - 1.0)) / c)
}

/// Guess a template from the document's content.
pub fn guess_template(doc: &Document, page: PageSize) -> &'static str {
    let blocks: Vec<_> = doc.stories.iter().flat_map(|s| s.blocks.iter()).collect();
    let headings: Vec<String> = blocks
        .iter()
        .filter(|b| b.role.is_heading())
        .map(|b| b.text().to_lowercase())
        .collect();
    if headings.iter().any(|h| {
        let h = h.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ' ');
        h.starts_with("abstract") || h.starts_with("references") || h.starts_with("bibliography")
    }) {
        return "Academic";
    }
    let words = doc.word_count().max(1);
    let paras: Vec<usize> = blocks
        .iter()
        .filter(|b| b.role == Role::Paragraph)
        .map(|b| b.text().split_whitespace().count())
        .collect();
    let avg_para = paras.iter().sum::<usize>() as f64 / paras.len().max(1) as f64;
    if page.width.to_in() >= 8.0 && words < 4000 && avg_para < 60.0 && headings.len() >= 3 {
        return "Newsletter";
    }
    let tables = blocks.iter().filter(|b| b.role == Role::Table).count();
    let lists = blocks
        .iter()
        .filter(|b| matches!(b.role, Role::ListItem { .. }))
        .count();
    if tables > 0
        || lists * 10 > blocks.len()
        || (!headings.is_empty() && words / headings.len() < 400)
    {
        return "Report";
    }
    "Book"
}

fn base_for_width(width: Pt) -> f64 {
    match width.to_in() {
        w if w < 4.5 => 9.0,
        w if w < 5.5 => 9.5,
        w if w < 6.5 => 10.0,
        w if w < 8.0 => 10.5,
        w if w < 10.0 => 11.0,
        _ => 12.0,
    }
}

/// Deterministic suggestion: base size from page width, margins proportional to
/// the page, then adjusted so the measure lands in 55–75 characters.
pub fn suggest_layout_rules(doc: &Document, page: PageSize) -> LayoutSuggestion {
    let template = guess_template(doc, page);
    let mut body = base_for_width(page.width);
    match template {
        "Newsletter" => body -= 0.5,
        "Academic" => body = body.max(10.5),
        _ => {}
    }
    let side_min = Pt::from_in(0.375);
    let side_max = Pt::from_in(1.5).0.min(page.width.0 / 4.0);
    let side = Pt((page.width.0 * 0.11).clamp(side_min.0, Pt::from_in(1.25).0.min(side_max)));
    let top = Pt((page.height.0 * 0.08).clamp(Pt::from_in(0.5).0, Pt::from_in(1.0).0));
    let mut m = Insets {
        top,
        bottom: Pt(top.0 * 1.15),
        left: side,
        right: side,
    };
    let gutter = if template == "Newsletter" {
        Pt(14.0)
    } else {
        Pt(18.0)
    };
    let mut columns = templates::columns_for(template, page.width - m.left - m.right);
    let measure = |m: &Insets, cols: u32, body: f64| {
        chars_per_line(body, column_width(page, m, cols, gutter))
    };
    let mut steps = Vec::new();

    // Too long: wider margins, then larger type, then two columns.
    while measure(&m, columns, body) > MEASURE_MAX && m.left.0 + 6.0 <= side_max {
        m.left = Pt(m.left.0 + 6.0);
        m.right = Pt(m.right.0 + 6.0);
    }
    if m.left != side {
        steps.push("wider margins");
    }
    while measure(&m, columns, body) > MEASURE_MAX && body < 12.0 {
        body += 0.5;
        steps.push("larger type");
    }
    if measure(&m, columns, body) > MEASURE_MAX + 10.0 && columns == 1 {
        columns = 2;
        steps.push("two columns");
    }
    // Too short: narrower margins, then smaller type, then fewer columns.
    while measure(&m, columns, body) < MEASURE_MIN && m.left.0 - 6.0 >= side_min.0 {
        m.left = Pt(m.left.0 - 6.0);
        m.right = Pt(m.right.0 - 6.0);
    }
    while measure(&m, columns, body) < MEASURE_MIN && columns > 1 {
        columns -= 1;
        steps.push("fewer columns");
    }
    while measure(&m, columns, body) < MEASURE_MIN && body > 8.5 {
        body -= 0.5;
        steps.push("smaller type");
    }
    steps.dedup();
    let cpl = measure(&m, columns, body);
    let mut reason = format!(
        "{template} style for a {:.0} × {:.0} mm page: {body} pt body, {} column{}, \
         {:.0} mm side margins — about {:.0} characters per line (comfortable reading is \
         {MEASURE_MIN:.0}–{MEASURE_MAX:.0}).",
        page.width.to_mm(),
        page.height.to_mm(),
        columns,
        if columns == 1 { "" } else { "s" },
        m.left.to_mm(),
        cpl,
    );
    if !steps.is_empty() {
        reason += &format!(" Adjusted with {}.", steps.join(", "));
    }
    LayoutSuggestion {
        template: template.to_string(),
        body_pt: body,
        margins: m,
        columns,
        gutter,
        page,
        chars_per_line: cpl,
        reason,
        from_ai: false,
    }
}

const SYSTEM_PROMPT: &str = "\
You are a book and document designer inside a desktop-publishing app. Given a summary of \
an imported document and a target page size, choose a design template (Book, Report, \
Newsletter or Academic), a body text size, page margins and a column count. Aim for \
40-75 characters per line per column (55-75 for single-column body text), margins in \
proportion to the page, and a template that suits the content. A rules-based baseline is \
given; improve on it only where you have a reason. Give the reason in one or two short \
sentences addressed to the user.";

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "template": {"type": "string", "enum": templates::TEMPLATES},
            "body_pt": {"type": "number"},
            "margins_mm": {
                "type": "object",
                "properties": {
                    "top": {"type": "number"},
                    "bottom": {"type": "number"},
                    "inside": {"type": "number"},
                    "outside": {"type": "number"}
                },
                "required": ["top", "bottom", "inside", "outside"],
                "additionalProperties": false
            },
            "columns": {"type": "integer"},
            "reason": {"type": "string"}
        },
        "required": ["template", "body_pt", "margins_mm", "columns", "reason"],
        "additionalProperties": false
    })
}

fn summary(doc: &Document, page: PageSize, rules: &LayoutSuggestion) -> String {
    let mut counts = std::collections::BTreeMap::<String, usize>::new();
    let mut headings = Vec::new();
    for b in doc.stories.iter().flat_map(|s| s.blocks.iter()) {
        *counts.entry(b.role.label()).or_default() += 1;
        if b.role.is_heading() && headings.len() < 30 {
            let t: String = b.text().chars().take(80).collect();
            headings.push(format!("{} {t}", b.role.label()));
        }
    }
    json!({
        "page_mm": [round1(page.width.to_mm()), round1(page.height.to_mm())],
        "words": doc.word_count(),
        "blocks_by_role": counts,
        "first_headings": headings,
        "rules_baseline": {
            "template": rules.template,
            "body_pt": rules.body_pt,
            "margins_mm": {
                "top": round1(rules.margins.top.to_mm()),
                "bottom": round1(rules.margins.bottom.to_mm()),
                "inside": round1(rules.margins.left.to_mm()),
                "outside": round1(rules.margins.right.to_mm()),
            },
            "columns": rules.columns,
            "chars_per_line": rules.chars_per_line.round(),
        }
    })
    .to_string()
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn from_ai(v: &Value, page: PageSize) -> Result<LayoutSuggestion, String> {
    let template = v["template"]
        .as_str()
        .and_then(templates::canonical)
        .ok_or("unknown template")?;
    let body = v["body_pt"].as_f64().ok_or("body_pt missing")?;
    if !(7.0..=16.0).contains(&body) {
        return Err(format!("body size {body} pt is out of range"));
    }
    let mm = |k: &str| -> Result<Pt, String> {
        let x = v["margins_mm"][k]
            .as_f64()
            .ok_or(format!("margin {k} missing"))?;
        if !(3.0..=80.0).contains(&x) {
            return Err(format!("margin {k} = {x} mm is out of range"));
        }
        Ok(Pt::from_mm(x))
    };
    let margins = Insets {
        top: mm("top")?,
        bottom: mm("bottom")?,
        left: mm("inside")?,
        right: mm("outside")?,
    };
    let columns = v["columns"].as_u64().ok_or("columns missing")?;
    if !(1..=4).contains(&columns) {
        return Err("columns must be 1-4".into());
    }
    let columns = columns as u32;
    let gutter = if template == "Newsletter" {
        Pt(14.0)
    } else {
        Pt(18.0)
    };
    let col = column_width(page, &margins, columns, gutter);
    let cpl = chars_per_line(body, col);
    if !(40.0..=90.0).contains(&cpl) {
        return Err(format!("{cpl:.0} characters per line is outside 40–90"));
    }
    if page.height.0 - margins.top.0 - margins.bottom.0 < page.height.0 * 0.5 {
        return Err("margins leave less than half the page height".into());
    }
    Ok(LayoutSuggestion {
        template: template.to_string(),
        body_pt: body,
        margins,
        columns,
        gutter,
        page,
        chars_per_line: cpl,
        reason: v["reason"].as_str().unwrap_or("").trim().to_string(),
        from_ai: true,
    })
}

/// Suggest a layout. With a provider, asks the strong model (falling back to the
/// rules on any error or invalid answer); without one, uses the rules.
/// Blocking when `provider` is set.
pub fn suggest_layout(
    provider: Option<&dyn Provider>,
    cfg: &AiConfig,
    doc: &Document,
    page: PageSize,
) -> LayoutSuggestion {
    let rules = suggest_layout_rules(doc, page);
    let Some(p) = provider else {
        return rules;
    };
    let req = Request {
        model: cfg.strong_model.clone(),
        system: SYSTEM_PROMPT.to_string(),
        messages: vec![Message::user_text(summary(doc, page, &rules))],
        tools: Vec::new(),
        max_tokens: 4000,
        json_schema: Some(schema()),
        effort: Some("low".into()),
        cache_system: false,
        cache_conversation: false,
        refusal_fallback: cfg.refusal_fallback,
        server_tools: Vec::new(),
    };
    let answer = p
        .complete(&req)
        .map_err(|e| e.to_string())
        .and_then(|r| serde_json::from_str::<Value>(r.text().trim()).map_err(|e| e.to_string()))
        .and_then(|v| from_ai(&v, page));
    match answer {
        Ok(s) => s,
        Err(_) => rules,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_model::doc::{Run, StyleSheet};
    use pm_model::page::{find_preset, PageSetup};

    fn doc() -> Document {
        let mut d = Document::new(
            PageSetup::for_preset(&find_preset("A5").unwrap()),
            StyleSheet::book(Pt(10.0)),
        );
        let s = d.add_story();
        d.push_block(s, Role::Heading(1), vec![Run::plain("Chapter One")]);
        for _ in 0..30 {
            d.push_block(s, Role::Paragraph, vec![Run::plain("word ".repeat(120))]);
        }
        d
    }

    #[test]
    fn rules_hit_the_measure_on_common_sizes() {
        let d = doc();
        for name in ["A4", "A5", "Letter", "6 × 9 in", "A6"] {
            let page = find_preset(name).unwrap().size();
            let s = suggest_layout_rules(&d, page);
            assert!(
                (MEASURE_MIN - 1.0..=MEASURE_MAX + 10.0).contains(&s.chars_per_line),
                "{name}: {} cpl ({})",
                s.chars_per_line,
                s.reason
            );
            assert!(s.reason.contains("characters per line"));
        }
    }

    #[test]
    fn academic_is_detected() {
        let mut d = doc();
        let s = d.stories[0].id;
        d.push_block(s, Role::Heading(1), vec![Run::plain("References")]);
        assert_eq!(
            guess_template(&d, find_preset("A4").unwrap().size()),
            "Academic"
        );
    }
}
