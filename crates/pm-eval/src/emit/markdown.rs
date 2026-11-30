//! Ground truth → CommonMark (+ GFM tables and footnotes).

use pm_model::doc::{Block, Document, Role, Run};

/// Markdown text plus the image files it references (relative paths).
/// Images are referenced as `{image_dir}/{asset name}`.
pub fn emit(doc: &Document, image_dir: &str) -> (String, Vec<(String, Vec<u8>)>) {
    let mut out = String::new();
    let mut files = Vec::new();
    let mut note_defs: Vec<String> = Vec::new();
    let blocks = &doc.stories[0].blocks;
    for (i, b) in blocks.iter().enumerate() {
        let next_is_item = blocks
            .get(i + 1)
            .is_some_and(|n| matches!(n.role, Role::ListItem { .. }));
        match b.role {
            Role::Heading(l) => {
                out.push_str(&"#".repeat(l as usize));
                out.push(' ');
                out.push_str(&b.text());
                out.push_str("\n\n");
            }
            Role::Paragraph => {
                out.push_str(&inline(doc, &b.runs, &mut note_defs));
                out.push_str("\n\n");
            }
            Role::ListItem { level, ordered } => {
                // Children are indented to the content column of their parent.
                let unit = if ordered { 3 } else { 2 };
                out.push_str(&" ".repeat(unit * (level as usize - 1)));
                out.push_str(if ordered { "1. " } else { "- " });
                out.push_str(&inline(doc, &b.runs, &mut note_defs));
                out.push('\n');
                if !next_is_item {
                    out.push('\n');
                }
            }
            Role::BlockQuote => {
                out.push_str("> ");
                out.push_str(&inline(doc, &b.runs, &mut note_defs));
                out.push_str("\n\n");
            }
            Role::Code => {
                out.push_str("```\n");
                out.push_str(&b.text());
                out.push_str("\n```\n\n");
            }
            Role::Table => table(b, &mut out),
            Role::Figure => {
                if let Some(a) = b.figure.as_ref().and_then(|f| doc.asset(f.asset)) {
                    let path = format!("{image_dir}/{}", a.name);
                    out.push_str(&format!("![]({path})\n\n"));
                    files.push((path, a.bytes.to_vec()));
                }
                if !b.runs.is_empty() {
                    out.push('*');
                    out.push_str(&b.text());
                    out.push_str("*\n\n");
                }
            }
            Role::Caption => {
                out.push('*');
                out.push_str(&b.text());
                out.push_str("*\n\n");
            }
            Role::PageBreak => {}
        }
        // Footnote definitions go right after the block that references them.
        if !note_defs.is_empty() && !matches!(b.role, Role::ListItem { .. }) {
            for d in note_defs.drain(..) {
                out.push_str(&d);
                out.push_str("\n\n");
            }
        }
    }
    for d in note_defs {
        out.push_str(&d);
        out.push_str("\n\n");
    }
    (out, files)
}

fn inline(doc: &Document, runs: &[Run], defs: &mut Vec<String>) -> String {
    let mut s = String::new();
    for r in runs {
        if let Some(id) = r.note {
            let n = doc.note_number(id).unwrap_or(0);
            s.push_str(&format!("[^{n}]"));
            let body = doc
                .note(id)
                .map(|n| {
                    n.blocks
                        .iter()
                        .map(|b| b.text())
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default();
            defs.push(format!("[^{n}]: {body}"));
            continue;
        }
        let e = r.emphasis;
        let mark = if e.bold {
            "**"
        } else if e.italic {
            "*"
        } else {
            ""
        };
        s.push_str(mark);
        s.push_str(&r.text);
        s.push_str(mark);
    }
    s
}

fn table(b: &Block, out: &mut String) {
    let Some(t) = &b.table else { return };
    for (i, row) in t.rows.iter().enumerate() {
        out.push('|');
        for c in &row.cells {
            out.push(' ');
            out.push_str(&c.plain_text());
            out.push_str(" |");
        }
        out.push('\n');
        if i == 0 {
            out.push('|');
            for _ in &row.cells {
                out.push_str(" --- |");
            }
            out.push('\n');
        }
    }
    out.push('\n');
}
