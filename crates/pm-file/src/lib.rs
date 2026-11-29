//! Native file format v1 (FILE-01 … FILE-05).
//!
//! A document is a zip container:
//!
//! ```text
//! manifest.json        format name, schema version, app version
//! document.json        the document model (semantic + presentation layers)
//! assets/<id>-<name>   image bytes, referenced by asset id
//! source/<name>        the imported source file, so re-import and "show original" work
//! thumbnail.png        first page preview for file browsers (optional)
//! ```
//!
//! Saving is atomic (write a temporary file next to the target, then rename), so
//! a crash never leaves a half-written document. Older schema versions are
//! upgraded on open by [`migrate`].

use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use pm_model::doc::{Document, SCHEMA_VERSION};
use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;

/// File extension of native documents.
pub const EXTENSION: &str = "pmd2";
const FORMAT: &str = "pm-document";

#[derive(Debug)]
pub struct FileError(pub String);

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FileError {}

impl From<std::io::Error> for FileError {
    fn from(e: std::io::Error) -> Self {
        FileError(e.to_string())
    }
}

impl From<zip::result::ZipError> for FileError {
    fn from(e: zip::result::ZipError) -> Self {
        FileError(format!("not a valid document: {e}"))
    }
}

impl From<serde_json::Error> for FileError {
    fn from(e: serde_json::Error) -> Self {
        FileError(format!("document data is damaged: {e}"))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: String,
    pub schema: u32,
    pub app_version: String,
}

/// The imported source file kept inside the document (FILE-03).
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub name: String,
    pub bytes: Arc<Vec<u8>>,
}

/// Everything stored in a native file.
#[derive(Debug, Clone)]
pub struct Package {
    pub doc: Document,
    pub source: Option<Source>,
    pub thumbnail: Option<Vec<u8>>,
}

fn asset_path(a: &pm_model::doc::Asset) -> String {
    let safe: String = a
        .name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("assets/{}-{}", a.id.0, safe)
}

/// Serialise a package into zip bytes.
pub fn to_bytes(pkg: &Package) -> Result<Vec<u8>, FileError> {
    let mut buf = std::io::Cursor::new(Vec::new());
    write_to(&mut buf, pkg)?;
    Ok(buf.into_inner())
}

fn write_to<W: Write + Seek>(w: W, pkg: &Package) -> Result<(), FileError> {
    let mut z = zip::ZipWriter::new(w);
    let deflated =
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    // Already-compressed images are stored, not deflated again.
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let manifest = Manifest {
        format: FORMAT.into(),
        schema: SCHEMA_VERSION,
        app_version: env!("CARGO_PKG_VERSION").into(),
    };
    z.start_file("manifest.json", deflated)?;
    z.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
    z.start_file("document.json", deflated)?;
    z.write_all(&serde_json::to_vec(&pkg.doc)?)?;
    for a in &pkg.doc.assets {
        z.start_file(asset_path(a), stored)?;
        z.write_all(&a.bytes)?;
    }
    if let Some(src) = &pkg.source {
        z.start_file(
            format!("source/{}", src.name.replace(['/', '\\'], "_")),
            deflated,
        )?;
        z.write_all(&src.bytes)?;
    }
    if let Some(t) = &pkg.thumbnail {
        z.start_file("thumbnail.png", stored)?;
        z.write_all(t)?;
    }
    z.finish()?;
    Ok(())
}

/// Parse a package from zip bytes.
pub fn from_bytes(bytes: &[u8]) -> Result<Package, FileError> {
    read_from(std::io::Cursor::new(bytes))
}

fn read_entry<R: Read + Seek>(
    z: &mut zip::ZipArchive<R>,
    name: &str,
) -> Result<Vec<u8>, FileError> {
    let mut f = z
        .by_name(name)
        .map_err(|_| FileError(format!("missing {name}")))?;
    let mut v = Vec::with_capacity(f.size() as usize);
    f.read_to_end(&mut v)?;
    Ok(v)
}

fn read_from<R: Read + Seek>(r: R) -> Result<Package, FileError> {
    let mut z = zip::ZipArchive::new(r)?;
    let manifest: Manifest = serde_json::from_slice(&read_entry(&mut z, "manifest.json")?)?;
    if manifest.format != FORMAT {
        return Err(FileError(format!("unknown format {:?}", manifest.format)));
    }
    if manifest.schema > SCHEMA_VERSION {
        return Err(FileError(format!(
            "this document was saved by a newer version (schema {}); please update the app",
            manifest.schema
        )));
    }
    let raw: serde_json::Value = serde_json::from_slice(&read_entry(&mut z, "document.json")?)?;
    let value = migrate(raw, manifest.schema)?;
    let mut doc: Document = serde_json::from_value(value)?;
    for a in &mut doc.assets {
        let path = asset_path(a);
        match read_entry(&mut z, &path) {
            Ok(b) => a.bytes = Arc::new(b),
            Err(_) => a.bytes = Arc::new(Vec::new()),
        }
    }
    doc.assign_ids();
    let names: Vec<String> = z.file_names().map(str::to_string).collect();
    let source = names
        .iter()
        .find(|n| n.starts_with("source/") && n.len() > 7)
        .map(|n| -> Result<Source, FileError> {
            Ok(Source {
                name: n[7..].to_string(),
                bytes: Arc::new(read_entry(&mut z, n)?),
            })
        })
        .transpose()?;
    let thumbnail = names
        .iter()
        .any(|n| n == "thumbnail.png")
        .then(|| read_entry(&mut z, "thumbnail.png"))
        .transpose()?;
    Ok(Package {
        doc,
        source,
        thumbnail,
    })
}

/// One schema upgrade step: JSON of version `from` → `from + 1`.
type Step = fn(serde_json::Value) -> Result<serde_json::Value, FileError>;

/// Upgrade steps, indexed by the version they upgrade *from* (FILE-04).
/// Schema 1 is the first version, so there are none yet; each future schema
/// change appends a step here plus a test with a saved file of the old version.
const STEPS: &[(u32, Step)] = &[];

/// Upgrade document JSON from `from` to [`SCHEMA_VERSION`].
pub fn migrate(mut v: serde_json::Value, from: u32) -> Result<serde_json::Value, FileError> {
    if from == 0 {
        return Err(FileError("invalid schema version 0".into()));
    }
    for version in from..SCHEMA_VERSION {
        let step = STEPS
            .iter()
            .find(|(f, _)| *f == version)
            .ok_or_else(|| FileError(format!("no upgrade from schema {version}")))?;
        v = (step.1)(v)?;
    }
    Ok(v)
}

/// Save atomically: write `path.tmp`, flush to disk, then rename over `path` (FILE-02).
pub fn save(path: &Path, pkg: &Package) -> Result<(), FileError> {
    let bytes = to_bytes(pkg)?;
    let tmp = tmp_path(path);
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    Ok(())
}

pub fn open(path: &Path) -> Result<Package, FileError> {
    let bytes = std::fs::read(path)?;
    from_bytes(&bytes)
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".tmp");
    path.with_file_name(name)
}

/// Autosave location for crash recovery (FILE-02): one file per session.
pub fn autosave_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("pm").join("autosave")
}

/// Autosaved documents left by sessions that did not exit cleanly, newest first.
pub fn recoverable() -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(autosave_dir()) else {
        return Vec::new();
    };
    let mut v: Vec<(std::time::SystemTime, PathBuf)> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == EXTENSION))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.0));
    v.into_iter().map(|(_, p)| p).collect()
}

/// Copy the document, its source and its images into a folder for hand-off (FILE-05).
pub fn package_for_handoff(
    dir: &Path,
    pkg: &Package,
    file_stem: &str,
) -> Result<PathBuf, FileError> {
    std::fs::create_dir_all(dir.join("Links"))?;
    let doc_path = dir.join(format!("{file_stem}.{EXTENSION}"));
    save(&doc_path, pkg)?;
    for a in &pkg.doc.assets {
        std::fs::write(
            dir.join("Links")
                .join(asset_path(a).trim_start_matches("assets/")),
            &*a.bytes,
        )?;
    }
    if let Some(src) = &pkg.source {
        std::fs::write(dir.join(&src.name), &*src.bytes)?;
    }
    let mut fonts = String::from("Fonts used (bundled, SIL Open Font License 1.1):\n");
    for f in ["Source Serif 4", "Inter", "JetBrains Mono"] {
        fonts.push_str("- ");
        fonts.push_str(f);
        fonts.push('\n');
    }
    std::fs::write(dir.join("Fonts.txt"), fonts)?;
    Ok(doc_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_model::doc::{Block, BlockId, Figure, NoteKind, Role, Run, StyleSheet};
    use pm_model::page::{find_preset, PageSetup};
    use pm_model::units::Pt;

    fn sample() -> Package {
        let mut d = Document::new(
            PageSetup::for_preset(&find_preset("A5").unwrap()),
            StyleSheet::book(Pt(10.0)),
        );
        d.meta.title = "Test".into();
        let s = d.add_story();
        let n = d.add_note(
            NoteKind::Footnote,
            vec![Block::new(
                BlockId(0),
                Role::Paragraph,
                vec![Run::plain("note")],
            )],
        );
        d.push_block(s, Role::Heading(1), vec![Run::plain("Title")]);
        d.push_block(
            s,
            Role::Paragraph,
            vec![Run::plain("Body"), Run::note_ref(n)],
        );
        let a = d.add_asset("pic one.png", "image/png", vec![1, 2, 3, 4], 10, 20);
        let mut f = Block::new(BlockId(0), Role::Figure, vec![Run::plain("cap")]);
        f.figure = Some(Figure {
            asset: a,
            alt: "alt".into(),
            width: 0.5,
        });
        d.push(s, f);
        d.assign_ids();
        Package {
            doc: d,
            source: Some(Source {
                name: "orig.docx".into(),
                bytes: Arc::new(vec![9, 9]),
            }),
            thumbnail: Some(vec![0x89, b'P']),
        }
    }

    #[test]
    fn round_trip_keeps_everything() {
        let p = sample();
        let back = from_bytes(&to_bytes(&p).unwrap()).unwrap();
        assert_eq!(back.doc, p.doc);
        assert_eq!(back.doc.assets[0].bytes.as_slice(), &[1, 2, 3, 4]);
        assert_eq!(back.source, p.source);
        assert_eq!(back.thumbnail, p.thumbnail);
    }

    #[test]
    fn atomic_save_and_open() {
        let dir = std::env::temp_dir().join(format!("pm-file-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("doc.pmd2");
        save(&path, &sample()).unwrap();
        assert!(!tmp_path(&path).exists());
        let back = open(&path).unwrap();
        assert_eq!(back.doc.meta.title, "Test");
        let out = package_for_handoff(&dir.join("handoff"), &back, "doc").unwrap();
        assert!(out.exists());
        assert!(dir.join("handoff/orig.docx").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rejects_garbage_and_newer_versions() {
        assert!(from_bytes(b"not a zip").is_err());
        assert!(from_bytes(&[0x50, 0x4b, 3, 4, 0, 0]).is_err());
        let mut bytes = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut bytes);
            z.start_file("manifest.json", SimpleFileOptions::default())
                .unwrap();
            z.write_all(br#"{"format":"pm-document","schema":999,"app_version":"9"}"#)
                .unwrap();
            z.finish().unwrap();
        }
        let e = from_bytes(bytes.get_ref()).unwrap_err();
        assert!(e.0.contains("newer"), "{e}");
        assert!(migrate(serde_json::json!({}), 0).is_err());
    }
}
