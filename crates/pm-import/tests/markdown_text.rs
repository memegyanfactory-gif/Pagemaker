//! Markdown (IMP-11) and plain-text (IMP-12) importer tests.

mod common;

use common::*;
use pm_model::doc::Role;
use pm_model::import::SourceKind;

const MD: &str = r#"---
title: "Front Matter Title"
author: Someone
---

# Main Heading

A paragraph with *italic*, **bold**, `code`, ~~struck~~ and a [link](https://example.com).
It continues on a second line.

## Lists

- apple
- banana
  - nested berry
  - nested cherry
- date

3. third
4. fourth

> A quoted line
> that wraps.

```rust
fn main() {
    println!("hi");
}
```

| Name | Value |
|------|-------|
| one  | 1     |
| two  | 2     |

Text with a note.[^n1]

![A missing picture](pics/none.png)

---

[^n1]: The footnote body.
"#;

#[test]
fn markdown_structure() {
    let imp = import(MD.as_bytes(), "doc.md");
    assert_eq!(imp.kind, SourceKind::Markdown);
    let doc = &imp.doc;
    assert_eq!(doc.meta.title, "Front Matter Title");
    assert_eq!(doc.meta.author, "Someone");
    let ul = |level| Role::ListItem {
        level,
        ordered: false,
    };
    let ol = Role::ListItem {
        level: 1,
        ordered: true,
    };
    assert_eq!(
        roles(doc),
        vec![
            Role::Heading(1),
            Role::Paragraph,
            Role::Heading(2),
            ul(1),
            ul(1),
            ul(2),
            ul(2),
            ul(1),
            ol,
            ol,
            Role::BlockQuote,
            Role::Code,
            Role::Table,
            Role::Paragraph,
            Role::Paragraph,
        ]
    );
    let b = &doc.stories[0].blocks;
    assert_eq!(
        b[1].text(),
        "A paragraph with italic, bold, code, struck and a link. It continues on a second line."
    );
    let runs = &b[1].runs;
    assert!(runs.iter().any(|r| r.text == "italic" && r.emphasis.italic));
    assert!(runs.iter().any(|r| r.text == "bold" && r.emphasis.bold));
    assert!(runs.iter().any(|r| r.text == "code" && r.emphasis.code));
    assert!(runs.iter().any(|r| r.text == "struck" && r.emphasis.strike));
    assert!(runs
        .iter()
        .any(|r| r.text == "link" && r.link.as_deref() == Some("https://example.com")));
    assert_eq!(b[8].list_start, Some(3));
    assert_eq!(b[9].list_start, None);
    assert_eq!(b[10].text(), "A quoted line that wraps.");
    assert_eq!(b[11].text(), "fn main() {\n    println!(\"hi\");\n}");
    assert_eq!(
        b[11].prov.as_ref().unwrap().source_style.as_deref(),
        Some("rust")
    );
    let t = b[12].table.as_ref().unwrap();
    assert_eq!(t.rows.len(), 3);
    assert!(t.rows[0].header && !t.rows[1].header);
    assert_eq!(t.rows[2].cells[0].plain_text(), "two");
    // Footnote linkage.
    let nref = b[13].runs.iter().find_map(|r| r.note).expect("note ref");
    assert_eq!(
        doc.note(nref).unwrap().blocks[0].text(),
        "The footnote body."
    );
    // Missing image: warning, alt text kept.
    assert!(imp
        .report
        .warnings
        .iter()
        .any(|w| w == "image not found: pics/none.png"));
    assert_eq!(b[14].text(), "A missing picture");
    assert!(b
        .iter()
        .all(|x| x.prov.as_ref().unwrap().labelled_by.as_deref() == Some("markdown")));
    // Compare against the body text with the markup (front matter, URLs, labels) removed.
    let body = MD.split("---\n").skip(2).collect::<Vec<_>>().join(" ");
    let body = body
        .replace("[^n1]", "")
        .replace("(https://example.com)", "")
        .replace("(pics/none.png)", "")
        .replace("```rust", "");
    assert_no_text_lost(&body, doc);
    assert_ids_unique(doc);
}

#[test]
fn markdown_image_with_base_dir_is_embedded() {
    let dir = std::env::temp_dir().join(format!("pm-import-md-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("pic.png"), png(10, 20)).unwrap();
    let src = "# T\n\n![Alt words](pic.png)\n";
    let imp =
        pm_import::import_with_base(src.as_bytes(), "a.md", setup(), sheet(), Some(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(roles(&imp.doc), vec![Role::Heading(1), Role::Figure]);
    assert_eq!(imp.doc.assets[0].width_px, 10);
    assert_eq!(
        imp.doc.stories[0].blocks[1].figure.as_ref().unwrap().alt,
        "Alt words"
    );
    assert_eq!(imp.doc.meta.title, "T");
}

#[test]
fn markdown_loose_list_items_keep_all_paragraphs() {
    let src = "1. First para\n\n   second para of first\n\n2. Next\n";
    let imp = import(src.as_bytes(), "l.md");
    assert_eq!(
        texts(&imp.doc),
        vec!["First para second para of first", "Next"]
    );
}

#[test]
fn text_paragraphs_from_blank_lines_and_wrapped_lines() {
    let src = "CHAPTER ONE\r\n\r\nIt was a dark and stormy night; the rain fell in torrents, except at\r\noccasional intervals, when it was checked by a violent gust of wind\r\nwhich swept up the streets.\r\n\r\nA second paragraph that is\r\nalso wrapped by hand at a fixed width for the purposes of this test.\r\n\r\n- first bullet\r\n- second bullet that wraps onto\r\n  a continuation line\r\n  - nested bullet\r\n\r\n1. one\r\n2. two\r\n\r\nChapter 2\r\n\r\nThe end, with a well-\r\nknown hyphen.\r\n";
    let imp = import(src.as_bytes(), "story.txt");
    assert_eq!(imp.kind, SourceKind::Text);
    let ul = |level| Role::ListItem {
        level,
        ordered: false,
    };
    let ol = Role::ListItem {
        level: 1,
        ordered: true,
    };
    assert_eq!(
        roles(&imp.doc),
        vec![
            Role::Heading(1),
            Role::Paragraph,
            Role::Paragraph,
            ul(1),
            ul(1),
            ul(2),
            ol,
            ol,
            Role::Heading(1),
            Role::Paragraph
        ]
    );
    let t = texts(&imp.doc);
    assert!(t[1].starts_with("It was a dark") && t[1].ends_with("up the streets."));
    assert!(!t[1].contains('\n'));
    assert_eq!(t[4], "second bullet that wraps onto a continuation line");
    assert_eq!(t[6], "one");
    assert_eq!(t[9], "The end, with a well-known hyphen.");
    assert_eq!(imp.doc.meta.title, "CHAPTER ONE");
    // Headings and lists made by rules are flagged.
    assert!(imp.report.flags.len() >= 7);
    assert_no_text_lost(src, &imp.doc);
    assert_ids_unique(&imp.doc);
}

#[test]
fn text_capitals_headings_rank_below_underlined_ones() {
    let src = "Title Here\n==========\n\nIntro text.\n\nA Section\n---------\n\nSome text.\n\nA SUBSECTION\n\nMore text.\n";
    let imp = import(src.as_bytes(), "x.txt");
    assert_eq!(
        roles(&imp.doc),
        vec![
            Role::Heading(1),
            Role::Paragraph,
            Role::Heading(2),
            Role::Paragraph,
            Role::Heading(3),
            Role::Paragraph
        ]
    );
}

#[test]
fn text_without_hard_wraps_is_one_paragraph_per_line() {
    let long = "word ".repeat(40);
    let src = format!("{long}\n{long}\n{long}\n");
    let imp = import(src.as_bytes(), "x.txt");
    assert_eq!(imp.doc.stories[0].blocks.len(), 3);
}

#[test]
fn text_encodings() {
    // UTF-16LE with BOM.
    let mut b = vec![0xFF, 0xFE];
    for u in "Hello wörld\n\nSecond".encode_utf16() {
        b.extend_from_slice(&u.to_le_bytes());
    }
    let imp = import(&b, "u16.txt");
    assert_eq!(texts(&imp.doc), vec!["Hello wörld", "Second"]);
    // UTF-16BE with BOM.
    let mut b = vec![0xFE, 0xFF];
    for u in "Big endian".encode_utf16() {
        b.extend_from_slice(&u.to_be_bytes());
    }
    assert_eq!(texts(&import(&b, "u16be.txt").doc), vec!["Big endian"]);
    // Windows-1252: curly quotes and é.
    let b = b"\x93Caf\xe9\x94 au lait".to_vec();
    let imp = import(&b, "cp.txt");
    assert_eq!(texts(&imp.doc), vec!["\u{201c}Café\u{201d} au lait"]);
    assert!(imp
        .report
        .warnings
        .iter()
        .any(|w| w.contains("Windows-1252")));
    // UTF-8 with BOM.
    let imp = import("\u{feff}Bom text".as_bytes(), "bom.txt");
    assert_eq!(texts(&imp.doc), vec!["Bom text"]);
}

#[test]
fn smart_punctuation_is_not_applied() {
    let imp = import(b"He said \"hi\" -- it's 'fine'...", "q.txt");
    assert_eq!(texts(&imp.doc), vec!["He said \"hi\" -- it's 'fine'..."]);
    let imp = import(b"He said \"hi\" -- it's 'fine'...", "q.md");
    assert_eq!(texts(&imp.doc), vec!["He said \"hi\" -- it's 'fine'..."]);
}
