//! A picture file becomes a document with one figure block.

use pm_model::doc::StyleSheet;
use pm_model::import::{ImportError, Imported, SourceKind};
use pm_model::page::PageSetup;

use crate::common::{add_image, fail, figure_block, natural_fraction, prov, Out};

/// Raster formats we recognise by magic bytes.
pub(crate) fn is_image(b: &[u8], ext: &str) -> bool {
    b.starts_with(b"\x89PNG\r\n\x1a\n")
        || b.starts_with(&[0xFF, 0xD8, 0xFF])
        || b.starts_with(b"GIF87a")
        || b.starts_with(b"GIF89a")
        || (b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP")
        || b.starts_with(b"II*\0")
        || b.starts_with(b"MM\0*")
        || (b.starts_with(b"BM") && ext == "bmp")
}

pub(crate) fn import(
    bytes: &[u8],
    file_name: &str,
    setup: PageSetup,
    styles: StyleSheet,
) -> Result<Imported, ImportError> {
    if imagesize::blob_size(bytes).is_err() {
        return Err(fail(format!("{file_name}: the image header is damaged")));
    }
    let mut out = Out::new(setup, styles, file_name);
    let (asset, w, _h, warn) = add_image(&mut out.doc, file_name, bytes.to_vec());
    if let Some(w) = warn {
        out.warn(w);
    }
    let width = natural_fraction(w, &out.doc.setup);
    out.push(figure_block(
        asset,
        String::new(),
        width,
        prov("rules", None, 1.0),
    ));
    Ok(out.finish(SourceKind::Image, file_name))
}
