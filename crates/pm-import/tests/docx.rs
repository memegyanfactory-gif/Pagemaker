//! DOCX importer tests on small packages built in memory (IMP-03..IMP-10).

mod common;

use common::*;
use pm_model::doc::{NoteKind, Role};
use pm_model::import::SourceKind;

const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006""#;

const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const RT: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// Builder for a minimal Word package.
#[derive(Default)]
struct Docx {
    body: String,
    styles: Option<String>,
    numbering: Option<String>,
    footnotes: Option<String>,
    header: Option<String>,
    footer: Option<String>,
    media: Vec<(String, Vec<u8>)>,
    rels: Vec<(String, String, String, bool)>,
    title: Option<String>,
}

impl Docx {
    fn new(body: impl Into<String>) -> Docx {
        Docx {
            body: body.into(),
            ..Docx::default()
        }
    }

    fn build(&self) -> Vec<u8> {
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        let mut rels = String::new();
        let mut rel = |id: &str, ty: &str, target: &str, ext: bool| {
            rels.push_str(&format!(
                r#"<Relationship Id="{id}" Type="{RT}/{ty}" Target="{target}"{}/>"#,
                if ext { r#" TargetMode="External""# } else { "" }
            ));
        };
        if let Some(s) = &self.styles {
            files.push(("word/styles.xml".into(), wrap("styles", s).into_bytes()));
            rel("rIdS", "styles", "styles.xml", false);
        }
        if let Some(s) = &self.numbering {
            files.push((
                "word/numbering.xml".into(),
                wrap("numbering", s).into_bytes(),
            ));
            rel("rIdN", "numbering", "numbering.xml", false);
        }
        if let Some(s) = &self.footnotes {
            files.push((
                "word/footnotes.xml".into(),
                wrap("footnotes", s).into_bytes(),
            ));
            rel("rIdF", "footnotes", "footnotes.xml", false);
        }
        if let Some(s) = &self.header {
            files.push(("word/header1.xml".into(), wrap("hdr", s).into_bytes()));
            rel("rIdH", "header", "header1.xml", false);
        }
        if let Some(s) = &self.footer {
            files.push(("word/footer1.xml".into(), wrap("ftr", s).into_bytes()));
            rel("rIdT", "footer", "footer1.xml", false);
        }
        for (id, ty, target, ext) in &self.rels {
            rel(id, ty, target, *ext);
        }
        for (name, bytes) in &self.media {
            files.push((format!("word/media/{name}"), bytes.clone()));
        }
        files.push((
            "word/_rels/document.xml.rels".into(),
            format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{REL_NS}">{rels}</Relationships>"#)
                .into_bytes(),
        ));
        let mut root = format!(
            r#"<Relationship Id="rId1" Type="{RT}/officeDocument" Target="word/document.xml"/>"#
        );
        if let Some(t) = &self.title {
            root.push_str(r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>"#);
            files.push((
                "docProps/core.xml".into(),
                format!(r#"<?xml version="1.0"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{t}</dc:title><dc:creator>Ann Author</dc:creator></cp:coreProperties>"#)
                    .into_bytes(),
            ));
        }
        files.push((
            "_rels/.rels".into(),
            format!(
                r#"<?xml version="1.0"?><Relationships xmlns="{REL_NS}">{root}</Relationships>"#
            )
            .into_bytes(),
        ));
        files.push((
            "[Content_Types].xml".into(),
            br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#.to_vec(),
        ));
        files.push((
            "word/document.xml".into(),
            format!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {NS}><w:body>{}<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr></w:body></w:document>"#,
                self.body
            )
            .into_bytes(),
        ));
        let refs: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect();
        zip(&refs)
    }
}

fn wrap(root: &str, inner: &str) -> String {
    format!(r#"<?xml version="1.0" encoding="UTF-8"?><w:{root} {NS}>{inner}</w:{root}>"#)
}

fn r(text: &str) -> String {
    format!(r#"<w:r><w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

fn p(text: &str) -> String {
    format!("<w:p>{}</w:p>", r(text))
}

fn ps(style: &str, text: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:pStyle w:val="{style}"/></w:pPr>{}</w:p>"#,
        r(text)
    )
}

fn style(kind: &str, id: &str, name: &str, extra: &str) -> String {
    format!(
        r#"<w:style w:type="{kind}" w:styleId="{id}"><w:name w:val="{name}"/>{extra}</w:style>"#
    )
}

fn base_styles(more: &str) -> String {
    format!(
        r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri"/><w:sz w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults>{}{}{}{}{more}"#,
        r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>"#,
        style(
            "paragraph",
            "Heading1",
            "heading 1",
            r#"<w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/></w:rPr>"#
        ),
        style(
            "paragraph",
            "Title",
            "Title",
            r#"<w:basedOn w:val="Normal"/><w:rPr><w:sz w:val="56"/></w:rPr>"#
        ),
        style(
            "paragraph",
            "Caption",
            "caption",
            r#"<w:basedOn w:val="Normal"/><w:rPr><w:i/></w:rPr>"#
        ),
    )
}

#[test]
fn style_inheritance_and_direct_formatting() {
    let styles = base_styles(&format!(
        "{}{}{}",
        style(
            "paragraph",
            "Emph",
            "Emphatic",
            r#"<w:basedOn w:val="Normal"/><w:rPr><w:b/></w:rPr>"#
        ),
        style(
            "paragraph",
            "EmphChild",
            "Emphatic Child",
            r#"<w:basedOn w:val="Emph"/><w:rPr><w:i/></w:rPr>"#
        ),
        style(
            "character",
            "Ital",
            "Ital Char",
            r#"<w:rPr><w:i/><w:u w:val="single"/></w:rPr>"#
        ),
    ));
    let body = format!(
        r#"{}<w:p><w:pPr><w:pStyle w:val="Emph"/></w:pPr>{}<w:r><w:rPr><w:rStyle w:val="Ital"/></w:rPr><w:t>both</w:t></w:r><w:r><w:rPr><w:b w:val="0"/></w:rPr><w:t xml:space="preserve"> plain</w:t></w:r></w:p>
        <w:p><w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:t>sup</w:t></w:r><w:r><w:rPr><w:vertAlign w:val="subscript"/></w:rPr><w:t>sub</w:t></w:r><w:r><w:rPr><w:strike/></w:rPr><w:t>gone</w:t></w:r><w:r><w:rPr><w:smallCaps/></w:rPr><w:t>caps</w:t></w:r></w:p>
        <w:p><w:r><w:t xml:space="preserve">See </w:t></w:r><w:hyperlink r:id="rIdL"><w:r><w:t>the site</w:t></w:r></w:hyperlink><w:r><w:t>.</w:t></w:r></w:p>"#,
        ps("EmphChild", "bold italic by inheritance"),
        r("bold "),
    );
    let mut d = Docx::new(body);
    d.styles = Some(styles);
    d.rels.push((
        "rIdL".into(),
        "hyperlink".into(),
        "https://example.com/".into(),
        true,
    ));
    let imp = import(&d.build(), "styles.docx");
    assert_eq!(imp.kind, SourceKind::Docx);
    let b = &imp.doc.stories[0].blocks;
    assert_eq!(b[0].text(), "bold italic by inheritance");
    assert!(b[0].runs[0].emphasis.bold && b[0].runs[0].emphasis.italic);

    let runs = &b[1].runs;
    assert_eq!(runs[0].text, "bold ");
    assert!(runs[0].emphasis.bold && !runs[0].emphasis.italic);
    assert_eq!(runs[1].text, "both");
    assert!(runs[1].emphasis.bold && runs[1].emphasis.italic && runs[1].emphasis.underline);
    assert_eq!(runs[2].text, " plain");
    assert!(!runs[2].emphasis.bold);

    let runs = &b[2].runs;
    assert!(runs[0].emphasis.superscript);
    assert!(runs[1].emphasis.subscript);
    assert!(runs[2].emphasis.strike);
    assert!(runs[3].emphasis.small_caps);

    let link = b[3].runs.iter().find(|r| r.text == "the site").unwrap();
    assert_eq!(link.link.as_deref(), Some("https://example.com/"));
    assert!(b[3]
        .runs
        .iter()
        .filter(|r| r.text != "the site")
        .all(|r| r.link.is_none()));
    assert_ids_unique(&imp.doc);
}

#[test]
fn headings_from_style_names_and_outline_levels() {
    let styles = base_styles(&style(
        "paragraph",
        "MyHead",
        "Chapter Head",
        r#"<w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr>"#,
    ));
    let body = format!(
        r#"{}{}{}<w:p><w:pPr><w:outlineLvl w:val="2"/></w:pPr>{}</w:p>{}"#,
        ps("Title", "The Title"),
        ps("Heading1", "Chapter One"),
        ps("MyHead", "Custom level two"),
        r("Direct level three"),
        p("Body text."),
    );
    let mut d = Docx::new(body);
    d.styles = Some(styles);
    let imp = import(&d.build(), "My Report.docx");
    assert_eq!(
        roles(&imp.doc),
        vec![
            Role::Heading(1),
            Role::Heading(1),
            Role::Heading(2),
            Role::Heading(3),
            Role::Paragraph
        ]
    );
    let b = &imp.doc.stories[0].blocks;
    let prov = b[1].prov.as_ref().unwrap();
    assert_eq!(prov.source_style.as_deref(), Some("heading 1"));
    assert_eq!(prov.labelled_by.as_deref(), Some("docx-style"));
    assert_eq!(
        b[2].prov.as_ref().unwrap().source_style.as_deref(),
        Some("Chapter Head")
    );
    // No core title: the first H1 becomes the title.
    assert_eq!(imp.doc.meta.title, "The Title");
    assert_eq!(imp.doc.meta.source, "My Report.docx");
    assert_eq!(imp.report.headings, 4);
}

#[test]
fn title_from_core_properties_then_file_stem() {
    let mut d = Docx::new(p("Just text."));
    d.title = Some("Core Title".into());
    let imp = import(&d.build(), "x.docx");
    assert_eq!(imp.doc.meta.title, "Core Title");
    assert_eq!(imp.doc.meta.author, "Ann Author");
    let imp = import(&Docx::new(p("Just text.")).build(), "dir/Some Name.docx");
    assert_eq!(imp.doc.meta.title, "Some Name");
}

fn numbering() -> String {
    r#"
    <w:abstractNum w:abstractNumId="0">
      <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl>
      <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="o"/></w:lvl>
    </w:abstractNum>
    <w:abstractNum w:abstractNumId="1">
      <w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="&#8226;"/></w:lvl>
      <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/></w:lvl>
    </w:abstractNum>
    <w:abstractNum w:abstractNumId="2">
      <w:lvl w:ilvl="0"><w:start w:val="5"/><w:numFmt w:val="upperRoman"/></w:lvl>
    </w:abstractNum>
    <w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
    <w:num w:numId="2"><w:abstractNumId w:val="0"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="1"/></w:lvlOverride></w:num>
    <w:num w:numId="3"><w:abstractNumId w:val="1"/></w:num>
    <w:num w:numId="4"><w:abstractNumId w:val="2"/></w:num>
    "#
    .into()
}

fn li(num: u32, lvl: u32, text: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:pStyle w:val="ListParagraph"/><w:numPr><w:ilvl w:val="{lvl}"/><w:numId w:val="{num}"/></w:numPr></w:pPr>{}</w:p>"#,
        r(text)
    )
}

#[test]
fn numbered_and_bulleted_lists_with_levels_and_restart() {
    let body = [
        li(1, 0, "One"),
        li(1, 0, "Two"),
        li(1, 1, "Sub bullet"),
        li(1, 0, "Three"),
        li(2, 0, "Again one"),
        li(2, 0, "Again two"),
        p("Between lists."),
        li(3, 0, "Bullet"),
        li(3, 1, "Lettered"),
        p("Between again."),
        li(4, 0, "Starts at five"),
        li(4, 0, "Six"),
    ]
    .concat();
    let mut d = Docx::new(body);
    d.styles = Some(base_styles(&style(
        "paragraph",
        "ListParagraph",
        "List Paragraph",
        "",
    )));
    d.numbering = Some(numbering());
    let imp = import(&d.build(), "lists.docx");
    let ord = |level| Role::ListItem {
        level,
        ordered: true,
    };
    let bul = |level| Role::ListItem {
        level,
        ordered: false,
    };
    assert_eq!(
        roles(&imp.doc),
        vec![
            ord(1),
            ord(1),
            bul(2),
            ord(1),
            ord(1),
            ord(1),
            Role::Paragraph,
            bul(1),
            ord(2),
            Role::Paragraph,
            ord(1),
            ord(1)
        ]
    );
    let b = &imp.doc.stories[0].blocks;
    let starts: Vec<Option<u32>> = b.iter().map(|x| x.list_start).collect();
    assert_eq!(
        starts[0], None,
        "a list starting at 1 needs no explicit start"
    );
    assert_eq!(starts[3], None, "Three continues after the sub-level");
    assert_eq!(starts[4], Some(1), "num 2 restarts numbering");
    assert_eq!(starts[10], Some(5));
    assert_eq!(starts[11], None);
    // The text never contains typed numbers.
    assert_eq!(b[0].text(), "One");
    assert_eq!(b[4].text(), "Again one");
    assert_eq!(imp.report.list_items, 10);
    assert!(imp.report.flags.is_empty(), "real lists are not flagged");
}

#[test]
fn footnotes_are_linked_to_their_marks() {
    let notes = r#"
      <w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>
      <w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>
      <w:footnote w:id="1"><w:p><w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> The first note.</w:t></w:r></w:p></w:footnote>
      <w:footnote w:id="2"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> Second note text.</w:t></w:r></w:p></w:footnote>
    "#;
    let body = format!(
        r#"<w:p>{}<w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteReference w:id="2"/></w:r>{}<w:r><w:footnoteReference w:id="1"/></w:r></w:p>"#,
        r("Main text"),
        r(" continues"),
    );
    let mut d = Docx::new(body);
    d.footnotes = Some(notes.into());
    let imp = import(&d.build(), "notes.docx");
    let doc = &imp.doc;
    assert_eq!(doc.notes.len(), 2);
    assert_eq!(imp.report.notes, 2);
    let runs = &doc.stories[0].blocks[0].runs;
    assert_eq!(runs[0].text, "Main text");
    let first_ref = runs[1].note.expect("note reference after 'Main text'");
    assert_eq!(runs[2].text, " continues");
    let second_ref = runs[3].note.expect("second reference at the end");
    assert_eq!(
        doc.note(first_ref).unwrap().blocks[0].text(),
        "Second note text."
    );
    assert_eq!(
        doc.note(second_ref).unwrap().blocks[0].text(),
        "The first note."
    );
    assert_eq!(doc.note(first_ref).unwrap().kind, NoteKind::Footnote);
    assert_eq!(doc.note_number(first_ref), Some(1));
    assert_eq!(doc.note_number(second_ref), Some(2));
    assert!(imp.report.warnings.is_empty(), "{:?}", imp.report.warnings);
    assert_ids_unique(doc);
}

fn tc(props: &str, text: &str) -> String {
    format!("<w:tc><w:tcPr>{props}</w:tcPr>{}</w:tc>", p(text))
}

#[test]
fn table_with_header_row_and_merged_cells() {
    let body = format!(
        r#"{}<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/><w:gridCol w:w="4000"/></w:tblGrid>
        <w:tr><w:trPr><w:tblHeader/></w:trPr>{}{}{}</w:tr>
        <w:tr>{}{}</w:tr>
        <w:tr>{}{}<w:tc><w:tcPr><w:vMerge/></w:tcPr><w:p/></w:tc></w:tr>
        </w:tbl>{}"#,
        p("Before."),
        tc("", "Name"),
        tc("", "Kind"),
        tc("", "Notes"),
        tc(r#"<w:gridSpan w:val="2"/>"#, "Wide cell"),
        tc(r#"<w:vMerge w:val="restart"/>"#, "Tall cell"),
        tc("", "x"),
        tc("", "y"),
        p("After."),
    );
    let imp = import(&Docx::new(body).build(), "table.docx");
    assert_eq!(
        roles(&imp.doc),
        vec![Role::Paragraph, Role::Table, Role::Paragraph]
    );
    let t = imp.doc.stories[0].blocks[1].table.as_ref().unwrap();
    assert_eq!(t.rows.len(), 3);
    assert!(t.rows[0].header);
    assert!(!t.rows[1].header);
    assert_eq!(t.rows[0].cells.len(), 3);
    assert_eq!(t.rows[1].cells[0].colspan, 2);
    assert_eq!(t.rows[1].cells[0].plain_text(), "Wide cell");
    assert_eq!(t.rows[1].cells[1].rowspan, 2);
    assert_eq!(
        t.rows[2].cells.len(),
        2,
        "the continuation cell is merged away"
    );
    assert_eq!(t.columns(), 3);
    let w: Vec<f32> = t.col_widths.clone();
    assert!(
        (w[0] - 0.25).abs() < 1e-4 && (w[2] - 0.5).abs() < 1e-4,
        "{w:?}"
    );
    assert_eq!(imp.report.tables, 1);
    assert_ids_unique(&imp.doc);
}

fn inline_image(rid: &str, cx: i64, descr: &str) -> String {
    format!(
        r#"<w:r><w:drawing><wp:inline><wp:extent cx="{cx}" cy="952500"/><wp:docPr id="1" name="Picture 1" descr="{descr}"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:blipFill><a:blip r:embed="{rid}"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
    )
}

#[test]
fn inline_image_becomes_a_figure_with_caption() {
    // Text width = 12240 − 2×1440 twips = 468 pt; half of it = 234 pt = 2 971 800 EMU.
    let body = format!(
        "{}<w:p>{}</w:p>{}{}",
        p("Look at this:"),
        inline_image("rIdImg", 2_971_800, "A red square"),
        ps("Caption", "Figure 1. A red square."),
        p("Done."),
    );
    let mut d = Docx::new(body);
    d.styles = Some(base_styles(""));
    d.media.push(("image1.png".into(), png(40, 30)));
    d.rels.push((
        "rIdImg".into(),
        "image".into(),
        "media/image1.png".into(),
        false,
    ));
    let imp = import(&d.build(), "image.docx");
    assert_eq!(
        roles(&imp.doc),
        vec![
            Role::Paragraph,
            Role::Figure,
            Role::Caption,
            Role::Paragraph
        ]
    );
    let doc = &imp.doc;
    assert_eq!(doc.assets.len(), 1);
    let a = &doc.assets[0];
    assert_eq!((a.width_px, a.height_px), (40, 30));
    assert_eq!(a.mime, "image/png");
    assert_eq!(a.name, "image1.png");
    let f = doc.stories[0].blocks[1].figure.as_ref().unwrap();
    assert_eq!(f.asset, a.id);
    assert_eq!(f.alt, "A red square");
    assert!((f.width - 0.5).abs() < 0.01, "width {}", f.width);
    assert_eq!(imp.report.figures, 1);
    assert_ids_unique(doc);
}

#[test]
fn headers_and_footers_stay_out_of_the_body() {
    let mut d = Docx::new(format!("{}{}", p("Body one."), p("Body two.")));
    d.header = Some(p("Running Head"));
    d.footer = Some(format!(
        r#"<w:p>{}<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>{}<w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#,
        r("Page "),
        r("7")
    ));
    let imp = import(&d.build(), "hf.docx");
    assert_eq!(texts(&imp.doc), vec!["Body one.", "Body two."]);
    assert_eq!(imp.doc.furniture.headers, vec!["Running Head"]);
    assert_eq!(imp.doc.furniture.footers, vec!["Page 7"]);
}

#[test]
fn hand_formatted_document_is_detected_and_flagged() {
    let bold = |t: &str| format!(r#"<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>{t}</w:t></w:r></w:p>"#);
    let big = |t: &str| {
        format!(r#"<w:p><w:r><w:rPr><w:sz w:val="40"/></w:rPr><w:t>{t}</w:t></w:r></w:p>"#)
    };
    let code = |t: &str| {
        format!(
            r#"<w:p><w:r><w:rPr><w:rFonts w:ascii="Consolas" w:hAnsi="Consolas"/></w:rPr><w:t xml:space="preserve">{t}</w:t></w:r></w:p>"#
        )
    };
    let body = [
        big("A Big Title"),
        bold("Introduction"),
        p("This is a normal paragraph of body text that goes on for a while."),
        p("1. First point"),
        p("2.\tSecond point"),
        p("• A bullet"),
        p("- Another bullet"),
        bold("This bold sentence ends with a period."),
        code("let x = 1;"),
        code("let y = 2;"),
        p("c) lettered item"),
    ]
    .concat();
    let mut d = Docx::new(body);
    d.styles = Some(base_styles(""));
    let imp = import(&d.build(), "hand.docx");
    let ord = Role::ListItem {
        level: 1,
        ordered: true,
    };
    let bul = Role::ListItem {
        level: 1,
        ordered: false,
    };
    assert_eq!(
        roles(&imp.doc),
        vec![
            Role::Heading(1),
            Role::Heading(3),
            Role::Paragraph,
            ord,
            ord,
            bul,
            bul,
            Role::Paragraph,
            Role::Code,
            ord
        ]
    );
    let b = &imp.doc.stories[0].blocks;
    assert_eq!(b[3].text(), "First point");
    assert_eq!(b[4].text(), "Second point");
    assert_eq!(b[5].text(), "A bullet");
    assert_eq!(b[8].text(), "let x = 1;\nlet y = 2;");
    assert_eq!(b[9].text(), "lettered item");
    assert_eq!(b[9].list_start, Some(3), "a list typed from c) starts at 3");
    let p1 = b[1].prov.as_ref().unwrap();
    assert_eq!(p1.labelled_by.as_deref(), Some("rules"));
    assert!(p1.confidence.unwrap() < 0.8);
    // Every rule-made role is flagged for the semantic pass.
    let flagged: Vec<_> = imp.report.flags.iter().map(|f| f.block).collect();
    for i in [0, 1, 3, 4, 5, 6, 8, 9] {
        assert!(flagged.contains(&b[i].id), "block {i} not flagged");
    }
    assert!(!flagged.contains(&b[2].id));
}

#[test]
fn breaks_tabs_fields_and_tracked_changes() {
    let body = format!(
        r#"<w:p>{}<w:r><w:tab/><w:t>tabbed</w:t><w:br/><w:t>soft</w:t></w:r></w:p>
        <w:p>{}<w:r><w:br w:type="page"/></w:r>{}</w:p>
        <w:p><w:pPr><w:pageBreakBefore/></w:pPr>{}</w:p>
        <w:p>{}<w:del w:id="1" w:author="x"><w:r><w:delText>deleted words</w:delText></w:r></w:del><w:ins w:id="2" w:author="x">{}</w:ins></w:p>
        <w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> HYPERLINK "https://rust-lang.org/" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>{}<w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>
        <w:p><mc:AlternateContent><mc:Choice Requires="wps">{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent></w:p>"#,
        r("Start"),
        r("Before break"),
        r("after break"),
        r("New page"),
        r("Kept "),
        r("inserted words"),
        r("Rust"),
        r("chosen"),
        r("fallback duplicate"),
    );
    let imp = import(&Docx::new(body).build(), "misc.docx");
    let t = texts(&imp.doc);
    assert_eq!(t[0], "Start\ttabbed soft");
    assert_eq!(
        roles(&imp.doc),
        vec![
            Role::Paragraph,
            Role::Paragraph,
            Role::PageBreak,
            Role::Paragraph,
            Role::PageBreak,
            Role::Paragraph,
            Role::Paragraph,
            Role::Paragraph,
            Role::Paragraph
        ]
    );
    assert_eq!(t[1], "Before break");
    assert_eq!(t[3], "after break");
    assert_eq!(t[5], "New page");
    assert_eq!(t[6], "Kept inserted words");
    let all = all_text(&imp.doc);
    assert!(!all.contains("deleted"));
    assert!(!all.contains("HYPERLINK"));
    assert!(!all.contains("fallback"));
    let rust = &imp.doc.stories[0].blocks[7].runs[0];
    assert_eq!(rust.text, "Rust");
    assert_eq!(rust.link.as_deref(), Some("https://rust-lang.org/"));
    assert_eq!(t[8], "chosen");
}

#[test]
fn text_boxes_and_nested_content_keep_their_text() {
    let body = format!(
        r#"<w:p>{}<w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor><wp:extent cx="100" cy="100"/><wp:docPr id="2" name="Text Box 1"/><a:graphic><a:graphicData><wps:wsp xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:txbx><w:txbxContent>{}</w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:pict><w:txbxContent>{}</w:txbxContent></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>
        <w:sdt><w:sdtPr><w:alias w:val="x"/></w:sdtPr><w:sdtContent>{}</w:sdtContent></w:sdt>"#,
        r("Anchor paragraph"),
        p("Boxed sidebar text"),
        p("Boxed sidebar text"),
        p("Inside a content control"),
    );
    let imp = import(&Docx::new(body).build(), "box.docx");
    assert_eq!(
        texts(&imp.doc),
        vec![
            "Anchor paragraph",
            "Boxed sidebar text",
            "Inside a content control"
        ]
    );
    assert!(imp.report.warnings.iter().any(|w| w.contains("text box")));
}

#[test]
fn no_text_lost_in_a_mixed_document() {
    let words_in = [
        "Alpha heading",
        "Bravo paragraph with several words",
        "Charlie list item",
        "Delta nested item",
        "Echo cell",
        "Foxtrot cell",
        "Golf footnote body",
        "Hotel after the table",
        "India quote",
    ];
    let notes = format!(
        r#"<w:footnote w:id="1"><w:p><w:r><w:footnoteRef/></w:r>{}</w:p></w:footnote>"#,
        r(words_in[6])
    );
    let body = format!(
        r#"{}{}{}{}<w:tbl><w:tblGrid><w:gridCol w:w="1"/><w:gridCol w:w="1"/></w:tblGrid><w:tr>{}{}</w:tr></w:tbl><w:p>{}<w:r><w:footnoteReference w:id="1"/></w:r></w:p>{}"#,
        ps("Heading1", words_in[0]),
        p(words_in[1]),
        li(3, 0, words_in[2]),
        li(3, 1, words_in[3]),
        tc("", words_in[4]),
        tc("", words_in[5]),
        r(words_in[7]),
        ps("Quote", words_in[8]),
    );
    let mut d = Docx::new(body);
    d.styles = Some(base_styles(&style("paragraph", "Quote", "Quote", "")));
    d.numbering = Some(numbering());
    d.footnotes = Some(notes);
    let imp = import(&d.build(), "mixed.docx");
    assert_no_text_lost(&words_in.join(" "), &imp.doc);
    let roles = roles(&imp.doc);
    assert!(roles.contains(&Role::BlockQuote));
    assert!(roles.contains(&Role::Table));
    assert!(!imp.report.summary().is_empty());
    assert_ids_unique(&imp.doc);
}

#[test]
fn unreferenced_notes_and_missing_parts_do_not_lose_text() {
    let notes = format!(
        r#"<w:footnote w:id="5"><w:p>{}</w:p></w:footnote>"#,
        r("Orphan note text")
    );
    let mut d = Docx::new(format!(
        "{}<w:p>{}</w:p>",
        p("Body."),
        inline_image("rIdMissing", 1000, "")
    ));
    d.footnotes = Some(notes);
    d.rels.push((
        "rIdMissing".into(),
        "image".into(),
        "media/nothing.png".into(),
        false,
    ));
    let imp = import(&d.build(), "orphan.docx");
    assert_no_text_lost("Body Orphan note text", &imp.doc);
    assert!(imp
        .report
        .warnings
        .iter()
        .any(|w| w.contains("not referenced")));
    assert!(imp.report.warnings.iter().any(|w| w.contains("missing")));
}

#[test]
fn reads_a_namespace_prefix_other_than_w() {
    let doc = r#"<?xml version="1.0"?><ns0:document xmlns:ns0="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><ns0:body><ns0:p><ns0:r><ns0:t>Odd prefix works</ns0:t></ns0:r></ns0:p></ns0:body></ns0:document>"#;
    let bytes = zip(&[("word/document.xml", doc.as_bytes())]);
    let imp = import(&bytes, "prefix.docx");
    assert_eq!(texts(&imp.doc), vec!["Odd prefix works"]);
}
