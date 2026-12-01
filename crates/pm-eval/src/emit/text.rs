//! Ground truth → plain text, the way people type it: hard-wrapped at 72
//! columns, `===`/`---` underlined headings, a capitals line for level 3,
//! typed `-` and `1.` list markers indented by four spaces per level.

use pm_model::doc::{Document, Role};

const WIDTH: usize = 72;

fn wrap(text: &str, first: &str, rest: &str, out: &mut String) {
    let mut line = String::from(first);
    let mut empty = true;
    for w in text.split_whitespace() {
        if !empty && line.chars().count() + 1 + w.chars().count() > WIDTH {
            out.push_str(line.trim_end());
            out.push('\n');
            line = String::from(rest);
            empty = true;
        }
        if !empty {
            line.push(' ');
        }
        line.push_str(w);
        empty = false;
    }
    out.push_str(line.trim_end());
    out.push('\n');
}

pub fn emit(doc: &Document) -> String {
    let mut out = String::new();
    let mut counters = [0u32; 8];
    let blocks = &doc.stories[0].blocks;
    for (i, b) in blocks.iter().enumerate() {
        let text = b.text();
        let next_is_item = blocks
            .get(i + 1)
            .is_some_and(|n| matches!(n.role, Role::ListItem { .. }));
        match b.role {
            Role::Heading(l) => {
                counters = [0; 8];
                match l {
                    1 | 2 => {
                        out.push_str(&text);
                        out.push('\n');
                        let c = if l == 1 { "=" } else { "-" };
                        out.push_str(&c.repeat(text.chars().count()));
                        out.push_str("\n\n");
                    }
                    _ => {
                        out.push_str(&text.to_uppercase());
                        out.push_str("\n\n");
                    }
                }
            }
            Role::ListItem { level, ordered } => {
                let l = (level as usize).clamp(1, 8);
                for c in counters.iter_mut().skip(l) {
                    *c = 0;
                }
                counters[l - 1] += 1;
                let indent = "    ".repeat(l - 1);
                let marker = if ordered {
                    format!("{}. ", counters[l - 1])
                } else {
                    "- ".to_string()
                };
                let first = format!("{indent}{marker}");
                let rest = " ".repeat(first.chars().count());
                wrap(&text, &first, &rest, &mut out);
                if !next_is_item {
                    out.push('\n');
                    counters = [0; 8];
                }
            }
            Role::Code => {
                for l in text.lines() {
                    out.push_str("    ");
                    out.push_str(l);
                    out.push('\n');
                }
                out.push('\n');
            }
            Role::BlockQuote => {
                wrap(&text, "    ", "    ", &mut out);
                out.push('\n');
            }
            Role::Table | Role::Figure | Role::PageBreak | Role::SceneBreak => {}
            Role::Paragraph | Role::Caption => {
                wrap(&text, "", "", &mut out);
                out.push('\n');
            }
        }
    }
    out
}
