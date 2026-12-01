//! Ground truth → DOCX (OOXML written by hand with string templates).
//!
//! Two flavours:
//! - **clean**: real `Heading1`–`Heading4` styles, `numbering.xml` lists,
//!   `Caption`, `Quote` and `Code` paragraph styles, header rows marked with
//!   `w:tblHeader`, a running header part;
//! - **hand-formatted**: what people do without styles — headings as large or
//!   bold runs, typed `•`/`-`/`1.` list markers with indents, Courier for code,
//!   italic captions, a bold first table row.
//!
//! Both use real footnotes (`footnotes.xml`) and embedded PNG pictures.

use std::io::Write;

use pm_model::doc::{Block, Document, Role, Run};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavour {
    Clean,
    Hand,
}

const W_NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture""#;

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            _ => o.push(c),
        }
    }
    o
}

/// A zip with the given entries (deflated).
pub fn zip(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in files {
            z.start_file(name.as_str(), opts).expect("zip entry");
            z.write_all(data).expect("zip write");
        }
        z.finish().expect("zip finish");
    }
    buf.into_inner()
}

fn text_run(text: &str, rpr: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let rpr = if rpr.is_empty() {
        String::new()
    } else {
        format!("<w:rPr>{rpr}</w:rPr>")
    };
    format!(
        r#"<w:r>{rpr}<w:t xml:space="preserve">{}</w:t></w:r>"#,
        esc(text)
    )
}

struct Writer<'a> {
    doc: &'a Document,
    flavour: Flavour,
    body: String,
    footnotes: String,
    /// (rel id, media path, bytes)
    media: Vec<(String, String, Vec<u8>)>,
    /// Numbered lists each get their own `w:num` so numbering restarts.
    ordered_nums: u32,
    in_ordered: Option<u32>,
    counters: [u32; 9],
    pic_id: u32,
}

impl Writer<'_> {
    fn runs(&mut self, runs: &[Run], base_rpr: &str) -> String {
        let mut s = String::new();
        for r in runs {
            if let Some(id) = r.note {
                let n = self.doc.note_number(id).unwrap_or(0);
                let text = self
                    .doc
                    .note(id)
                    .map(|n| {
                        n.blocks
                            .iter()
                            .map(|b| b.text())
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .unwrap_or_default();
                self.footnotes.push_str(&format!(
                    r#"<w:footnote w:id="{n}"><w:p><w:pPr><w:pStyle w:val="FootnoteText"/></w:pPr><w:r><w:rPr><w:rStyle w:val="FootnoteReference"/><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteRef/></w:r>{}</w:p></w:footnote>"#,
                    text_run(&format!(" {text}"), "")
                ));
                s.push_str(&format!(
                    r#"<w:r><w:rPr><w:rStyle w:val="FootnoteReference"/><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteReference w:id="{n}"/></w:r>"#
                ));
                continue;
            }
            let mut rpr = base_rpr.to_string();
            if r.emphasis.bold {
                rpr.push_str("<w:b/>");
            }
            if r.emphasis.italic {
                rpr.push_str("<w:i/>");
            }
            s.push_str(&text_run(&r.text, &rpr));
        }
        s
    }

    fn para(&mut self, ppr: &str, content: &str) {
        let ppr = if ppr.is_empty() {
            String::new()
        } else {
            format!("<w:pPr>{ppr}</w:pPr>")
        };
        self.body.push_str(&format!("<w:p>{ppr}{content}</w:p>"));
    }

    fn block(&mut self, b: &Block) {
        let hand = self.flavour == Flavour::Hand;
        if !matches!(b.role, Role::ListItem { ordered: true, .. }) {
            self.in_ordered = None;
        }
        if !matches!(b.role, Role::ListItem { .. }) {
            self.counters = [0; 9];
        }
        match b.role {
            Role::Heading(l) => {
                if hand {
                    // 11 pt body: 18 / 15 / 13 pt bold, level 4 bold at body size.
                    let sz = match l {
                        1 => 36,
                        2 => 30,
                        3 => 26,
                        _ => 22,
                    };
                    let c = self.runs(&b.runs, &format!(r#"<w:b/><w:sz w:val="{sz}"/>"#));
                    self.para(r#"<w:spacing w:before="240" w:after="120"/>"#, &c);
                } else {
                    let c = self.runs(&b.runs, "");
                    self.para(&format!(r#"<w:pStyle w:val="Heading{l}"/>"#), &c);
                }
            }
            Role::Paragraph => {
                let c = self.runs(&b.runs, "");
                self.para("", &c);
            }
            Role::ListItem { level, ordered } => {
                let ilvl = level.saturating_sub(1).min(8) as usize;
                if hand {
                    for c in self.counters.iter_mut().skip(ilvl + 1) {
                        *c = 0;
                    }
                    self.counters[ilvl] += 1;
                    let marker = if ordered {
                        format!("{}. ", self.counters[ilvl])
                    } else if level % 2 == 1 {
                        "• ".to_string()
                    } else {
                        "- ".to_string()
                    };
                    let mut c = text_run(&marker, "");
                    c.push_str(&self.runs(&b.runs, ""));
                    let left = 720 * level as u32;
                    self.para(&format!(r#"<w:ind w:left="{left}" w:hanging="360"/>"#), &c);
                } else {
                    let num = if ordered {
                        match self.in_ordered {
                            Some(n) => n,
                            None => {
                                self.ordered_nums += 1;
                                let n = 1 + self.ordered_nums;
                                self.in_ordered = Some(n);
                                n
                            }
                        }
                    } else {
                        1
                    };
                    let c = self.runs(&b.runs, "");
                    self.para(
                        &format!(
                            r#"<w:pStyle w:val="ListParagraph"/><w:numPr><w:ilvl w:val="{ilvl}"/><w:numId w:val="{num}"/></w:numPr>"#
                        ),
                        &c,
                    );
                }
            }
            Role::BlockQuote => {
                if hand {
                    let c = self.runs(&b.runs, "<w:i/>");
                    self.para(r#"<w:ind w:left="720" w:right="720"/>"#, &c);
                } else {
                    let c = self.runs(&b.runs, "");
                    self.para(r#"<w:pStyle w:val="Quote"/>"#, &c);
                }
            }
            Role::Code => {
                for line in b.text().split('\n') {
                    if hand {
                        let c = text_run(
                            line,
                            r#"<w:rFonts w:ascii="Courier New" w:hAnsi="Courier New" w:cs="Courier New"/><w:sz w:val="20"/>"#,
                        );
                        self.para(r#"<w:spacing w:after="0"/>"#, &c);
                    } else {
                        let c = text_run(line, "");
                        self.para(r#"<w:pStyle w:val="Code"/>"#, &c);
                    }
                }
            }
            Role::Caption => self.caption(&b.runs),
            Role::Figure => {
                if let Some(a) = b.figure.as_ref().and_then(|f| self.doc.asset(f.asset)) {
                    self.pic_id += 1;
                    let id = self.pic_id;
                    let rid = format!("rIdImg{id}");
                    let path = format!("media/image{id}.png");
                    self.media
                        .push((rid.clone(), path.clone(), a.bytes.to_vec()));
                    // 9525 EMU per pixel at 96 dpi.
                    let cx = a.width_px as u64 * 9525 * 2;
                    let cy = a.height_px as u64 * 9525 * 2;
                    let drawing = format!(
                        r#"<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/><wp:docPr id="{id}" name="Picture {id}"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="{id}" name="image{id}.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
                    );
                    self.para(r#"<w:jc w:val="center"/>"#, &drawing);
                }
                if !b.runs.is_empty() {
                    self.caption(&b.runs);
                }
            }
            Role::Table => self.table(b),
            Role::PageBreak => self.para("", r#"<w:r><w:br w:type="page"/></w:r>"#),
            Role::SceneBreak => self.para("", "<w:r><w:t>* * *</w:t></w:r>"),
        }
    }

    fn caption(&mut self, runs: &[Run]) {
        if self.flavour == Flavour::Hand {
            let c = self.runs(runs, r#"<w:i/><w:sz w:val="20"/>"#);
            self.para(r#"<w:jc w:val="center"/>"#, &c);
        } else {
            let c = self.runs(runs, "");
            self.para(r#"<w:pStyle w:val="Caption"/>"#, &c);
        }
    }

    fn table(&mut self, b: &Block) {
        let Some(t) = &b.table else { return };
        let cols = t.columns().max(1);
        let w = 9000 / cols;
        let mut s = String::from(
            r#"<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid>"#,
        );
        for _ in 0..cols {
            s.push_str(&format!(r#"<w:gridCol w:w="{w}"/>"#));
        }
        s.push_str("</w:tblGrid>");
        for row in &t.rows {
            s.push_str("<w:tr>");
            if row.header && self.flavour == Flavour::Clean {
                s.push_str("<w:trPr><w:tblHeader/></w:trPr>");
            }
            for c in &row.cells {
                let rpr = if row.header { "<w:b/>" } else { "" };
                let content = text_run(&c.plain_text(), rpr);
                s.push_str(&format!(
                    r#"<w:tc><w:tcPr><w:tcW w:w="{w}" w:type="dxa"/></w:tcPr><w:p>{content}</w:p></w:tc>"#
                ));
            }
            s.push_str("</w:tr>");
        }
        s.push_str("</w:tbl>");
        self.body.push_str(&s);
        // Word always puts a paragraph after a table.
    }
}

fn styles_xml(flavour: Flavour) -> String {
    let mut s = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:styles {W_NS}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri"/><w:sz w:val="22"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>"#
    );
    if flavour == Flavour::Clean {
        for (l, sz) in [(1, 32), (2, 28), (3, 24), (4, 22)] {
            s.push_str(&format!(
                r#"<w:style w:type="paragraph" w:styleId="Heading{l}"><w:name w:val="heading {l}"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="240" w:after="80"/><w:outlineLvl w:val="{}"/></w:pPr><w:rPr><w:b/><w:sz w:val="{sz}"/></w:rPr></w:style>"#,
                l - 1
            ));
        }
        s.push_str(r#"<w:style w:type="paragraph" w:styleId="ListParagraph"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:pPr><w:ind w:left="720"/></w:pPr></w:style><w:style w:type="paragraph" w:styleId="Caption"><w:name w:val="caption"/><w:basedOn w:val="Normal"/><w:rPr><w:i/><w:sz w:val="18"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/><w:pPr><w:ind w:left="864" w:right="864"/></w:pPr><w:rPr><w:i/></w:rPr></w:style><w:style w:type="paragraph" w:customStyle="1" w:styleId="Code"><w:name w:val="Code"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:after="0"/></w:pPr><w:rPr><w:rFonts w:ascii="Consolas" w:hAnsi="Consolas"/><w:sz w:val="20"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="FootnoteText"><w:name w:val="footnote text"/><w:basedOn w:val="Normal"/><w:rPr><w:sz w:val="20"/></w:rPr></w:style><w:style w:type="character" w:styleId="FootnoteReference"><w:name w:val="footnote reference"/><w:rPr><w:vertAlign w:val="superscript"/></w:rPr></w:style><w:style w:type="table" w:styleId="TableGrid"><w:name w:val="Table Grid"/></w:style>"#);
    }
    s.push_str("</w:styles>");
    s
}

fn numbering_xml(ordered_nums: u32) -> String {
    let mut s =
        format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:numbering {W_NS}>"#);
    // abstract 0: bullets; abstract 1: decimal / lower letter / lower roman.
    s.push_str(
        r#"<w:abstractNum w:abstractNumId="0"><w:multiLevelType w:val="hybridMultilevel"/>"#,
    );
    for i in 0..9 {
        let ch = ["•", "◦", "▪"][i % 3];
        s.push_str(&format!(
            r#"<w:lvl w:ilvl="{i}"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="{ch}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="{}" w:hanging="360"/></w:pPr></w:lvl>"#,
            720 * (i + 1)
        ));
    }
    s.push_str(r#"</w:abstractNum><w:abstractNum w:abstractNumId="1"><w:multiLevelType w:val="hybridMultilevel"/>"#);
    for i in 0..9 {
        let fmt = ["decimal", "lowerLetter", "lowerRoman"][i % 3];
        s.push_str(&format!(
            r#"<w:lvl w:ilvl="{i}"><w:start w:val="1"/><w:numFmt w:val="{fmt}"/><w:lvlText w:val="%{}."/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="{}" w:hanging="360"/></w:pPr></w:lvl>"#,
            i + 1,
            720 * (i + 1)
        ));
    }
    s.push_str(r#"</w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#);
    for k in 0..ordered_nums {
        s.push_str(&format!(
            r#"<w:num w:numId="{}"><w:abstractNumId w:val="1"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="1"/></w:lvlOverride></w:num>"#,
            k + 2
        ));
    }
    s.push_str("</w:numbering>");
    s
}

/// Write `doc` as a .docx file.
pub fn emit(doc: &Document, flavour: Flavour) -> Vec<u8> {
    let mut w = Writer {
        doc,
        flavour,
        body: String::new(),
        footnotes: String::new(),
        media: Vec::new(),
        ordered_nums: 0,
        in_ordered: None,
        counters: [0; 9],
        pic_id: 0,
    };
    for b in &doc.stories[0].blocks {
        w.block(b);
    }
    let header_ref = if flavour == Flavour::Clean {
        r#"<w:headerReference w:type="default" r:id="rIdHdr1"/><w:footerReference w:type="default" r:id="rIdFtr1"/>"#
    } else {
        ""
    };
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {W_NS}><w:body>{}<w:sectPr>{header_ref}<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr></w:body></w:document>"#,
        w.body
    );
    let footnotes = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:footnotes {W_NS}><w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>{}</w:footnotes>"#,
        w.footnotes
    );
    let mut rels = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdStyles" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rIdNotes" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes" Target="footnotes.xml"/>"#,
    );
    if flavour == Flavour::Clean {
        rels.push_str(r#"<Relationship Id="rIdNum" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/><Relationship Id="rIdHdr1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/><Relationship Id="rIdFtr1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer1.xml"/>"#);
    }
    for (rid, path, _) in &w.media {
        rels.push_str(&format!(
            r#"<Relationship Id="{rid}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="{path}"/>"#
        ));
    }
    rels.push_str("</Relationships>");
    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/><Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/><Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/><Override PartName="/word/footer1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/></Types>"#;
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#;
    let core = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{}</dc:title><dc:creator>{}</dc:creator></cp:coreProperties>"#,
        esc(&doc.meta.title),
        esc(&doc.meta.author)
    );
    let mut files: Vec<(String, Vec<u8>)> = vec![
        (
            "[Content_Types].xml".into(),
            content_types.as_bytes().to_vec(),
        ),
        ("_rels/.rels".into(), root_rels.as_bytes().to_vec()),
        ("docProps/core.xml".into(), core.into_bytes()),
        ("word/document.xml".into(), document.into_bytes()),
        ("word/_rels/document.xml.rels".into(), rels.into_bytes()),
        ("word/styles.xml".into(), styles_xml(flavour).into_bytes()),
        ("word/footnotes.xml".into(), footnotes.into_bytes()),
    ];
    if flavour == Flavour::Clean {
        files.push((
            "word/numbering.xml".into(),
            numbering_xml(w.ordered_nums).into_bytes(),
        ));
        let header = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:hdr {W_NS}><w:p><w:pPr><w:jc w:val="right"/></w:pPr>{}</w:p></w:hdr>"#,
            text_run(&doc.meta.title, "")
        );
        let footer = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:ftr {W_NS}><w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p></w:ftr>"#
        );
        files.push(("word/header1.xml".into(), header.into_bytes()));
        files.push(("word/footer1.xml".into(), footer.into_bytes()));
    }
    for (_, path, bytes) in w.media {
        files.push((format!("word/{path}"), bytes));
    }
    zip(&files)
}

/// The XML parts of a DOCX before zipping, for structure-aware fuzzing.
pub fn parts(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    use std::io::Read;
    let mut out = Vec::new();
    let Ok(mut z) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) else {
        return out;
    };
    for i in 0..z.len() {
        let Ok(mut f) = z.by_index(i) else { continue };
        let name = f.name().to_string();
        let mut data = Vec::new();
        if f.read_to_end(&mut data).is_ok() {
            out.push((name, data));
        }
    }
    out
}
