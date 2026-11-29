//! A thin pull-parser over `quick-xml` with namespace-canonical names.
//!
//! Element and attribute names come out as `prefix:local` where the prefix is
//! chosen from the *namespace URI*, not from the file, so a document that binds
//! WordprocessingML to `ns0:` still reads as `w:p`. Names in unknown namespaces
//! get a `~` prefix so they never match by accident; unqualified names stay bare.
//! Empty elements are expanded into a start and an end event.

use quick_xml::events::Event;
use quick_xml::name::ResolveResult;
use quick_xml::{NsReader, XmlVersion};

use pm_model::import::ImportError;

/// A start tag with its attributes.
#[derive(Debug, Clone)]
pub(crate) struct Tag {
    pub name: String,
    pub attrs: Vec<(String, String)>,
}

impl Tag {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// Integer attribute, tolerant of junk (returns `None`).
    pub fn int(&self, name: &str) -> Option<i64> {
        self.attr(name).and_then(|v| v.trim().parse::<i64>().ok())
    }
}

#[derive(Debug)]
pub(crate) enum Ev {
    Start(Tag),
    End(String),
    Text(String),
    Eof,
}

pub(crate) struct Xml<'a> {
    r: NsReader<&'a [u8]>,
    depth: usize,
}

/// Maximum element nesting we accept; deeper input is rejected, not recursed into.
const MAX_DEPTH: usize = 512;

fn canon(ns: &[u8]) -> Option<&'static str> {
    Some(match ns {
        b"http://schemas.openxmlformats.org/wordprocessingml/2006/main"
        | b"http://purl.oclc.org/ooxml/wordprocessingml/main" => "w",
        b"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
        | b"http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing" => "wp",
        b"http://schemas.openxmlformats.org/drawingml/2006/main"
        | b"http://purl.oclc.org/ooxml/drawingml/main" => "a",
        b"http://schemas.openxmlformats.org/drawingml/2006/picture"
        | b"http://purl.oclc.org/ooxml/drawingml/picture" => "pic",
        b"http://schemas.openxmlformats.org/officeDocument/2006/relationships"
        | b"http://purl.oclc.org/ooxml/officeDocument/relationships" => "r",
        b"http://schemas.openxmlformats.org/package/2006/relationships" => "rel",
        b"http://schemas.openxmlformats.org/markup-compatibility/2006" => "mc",
        b"http://schemas.openxmlformats.org/officeDocument/2006/math" => "m",
        b"http://schemas.microsoft.com/office/word/2010/wordprocessingShape" => "wps",
        b"urn:schemas-microsoft-com:vml" => "v",
        b"urn:schemas-microsoft-com:office:office" => "o",
        b"http://purl.org/dc/elements/1.1/" => "dc",
        b"http://schemas.openxmlformats.org/package/2006/metadata/core-properties" => "cp",
        b"urn:oasis:names:tc:opendocument:xmlns:office:1.0" => "office",
        b"urn:oasis:names:tc:opendocument:xmlns:text:1.0" => "text",
        b"urn:oasis:names:tc:opendocument:xmlns:table:1.0" => "table",
        b"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" => "draw",
        b"urn:oasis:names:tc:opendocument:xmlns:style:1.0" => "style",
        b"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" => "fo",
        b"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" => "svg",
        b"urn:oasis:names:tc:opendocument:xmlns:meta:1.0" => "meta",
        b"http://www.w3.org/1999/xlink" => "xlink",
        _ => return None,
    })
}

fn qualify(res: &ResolveResult<'_>, local: &[u8]) -> String {
    let local = String::from_utf8_lossy(local);
    match res {
        ResolveResult::Unbound => local.into_owned(),
        ResolveResult::Bound(ns) => match canon(ns.0) {
            Some(p) => format!("{p}:{local}"),
            None => format!("~{local}"),
        },
        ResolveResult::Unknown(_) => format!("~{local}"),
    }
}

fn err(e: impl std::fmt::Display) -> ImportError {
    ImportError(format!("malformed XML: {e}"))
}

fn entity(name: &str) -> String {
    match name {
        "amp" => "&".into(),
        "lt" => "<".into(),
        "gt" => ">".into(),
        "quot" => "\"".into(),
        "apos" => "'".into(),
        other => format!("&{other};"),
    }
}

impl<'a> Xml<'a> {
    pub fn new(src: &'a str) -> Xml<'a> {
        let mut r = NsReader::from_str(src);
        let c = r.config_mut();
        c.expand_empty_elements = true;
        c.trim_text(false);
        Xml { r, depth: 0 }
    }

    pub fn next(&mut self) -> Result<Ev, ImportError> {
        loop {
            let (name, ev) = {
                let (res, ev) = self.r.read_resolved_event().map_err(err)?;
                let name = match &ev {
                    Event::Start(e) => Some(qualify(&res, e.local_name().as_ref())),
                    Event::End(e) => Some(qualify(&res, e.local_name().as_ref())),
                    _ => None,
                };
                (name, ev)
            };
            match ev {
                Event::Start(e) => {
                    self.depth += 1;
                    if self.depth > MAX_DEPTH {
                        return Err(ImportError("XML nested too deeply".into()));
                    }
                    let mut attrs = Vec::new();
                    for a in e.attributes().with_checks(false) {
                        let a = a.map_err(err)?;
                        let key = a.key.as_ref();
                        if key.starts_with(b"xmlns") {
                            continue;
                        }
                        let (res, local) = self.r.resolver().resolve_attribute(a.key);
                        let k = qualify(&res, local.as_ref());
                        let v = a
                            .normalized_value(XmlVersion::Implicit1_0)
                            .map_err(err)?
                            .into_owned();
                        attrs.push((k, v));
                    }
                    return Ok(Ev::Start(Tag {
                        name: name.unwrap_or_default(),
                        attrs,
                    }));
                }
                Event::End(_) => {
                    self.depth = self.depth.saturating_sub(1);
                    return Ok(Ev::End(name.unwrap_or_default()));
                }
                Event::Text(t) => {
                    let s = t.xml10_content().map_err(err)?;
                    if !s.is_empty() {
                        return Ok(Ev::Text(s.into_owned()));
                    }
                }
                Event::CData(t) => {
                    let s = t.decode().map_err(err)?;
                    if !s.is_empty() {
                        return Ok(Ev::Text(s.into_owned()));
                    }
                }
                Event::GeneralRef(r) => {
                    if r.is_char_ref() {
                        if let Ok(Some(c)) = r.resolve_char_ref() {
                            return Ok(Ev::Text(c.to_string()));
                        }
                    } else {
                        let n = r.decode().map_err(err)?;
                        return Ok(Ev::Text(entity(&n)));
                    }
                }
                Event::Eof => {
                    if self.depth > 0 {
                        return Err(ImportError(
                            "XML ends before its last element closes".into(),
                        ));
                    }
                    return Ok(Ev::Eof);
                }
                _ => {}
            }
        }
    }

    /// Skip the rest of the element whose start tag was just read.
    pub fn skip(&mut self) -> Result<(), ImportError> {
        let mut d = 1usize;
        loop {
            match self.next()? {
                Ev::Start(_) => d += 1,
                Ev::End(_) => {
                    d -= 1;
                    if d == 0 {
                        return Ok(());
                    }
                }
                Ev::Text(_) => {}
                Ev::Eof => return Err(ImportError("unexpected end of XML".into())),
            }
        }
    }

    /// All text inside the element whose start tag was just read (nested tags ignored).
    pub fn text(&mut self) -> Result<String, ImportError> {
        let mut s = String::new();
        let mut d = 1usize;
        loop {
            match self.next()? {
                Ev::Start(_) => d += 1,
                Ev::End(_) => {
                    d -= 1;
                    if d == 0 {
                        return Ok(s);
                    }
                }
                Ev::Text(t) => s.push_str(&t),
                Ev::Eof => return Err(ImportError("unexpected end of XML".into())),
            }
        }
    }
}
