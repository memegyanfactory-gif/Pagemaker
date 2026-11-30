//! Embedded raster images (IMP-16): DCT streams are passed through as JPEG bytes;
//! everything else is decoded to 8-bit grey/RGB samples and re-encoded as PNG.

use hayro_syntax::object::dict::keys;
use hayro_syntax::object::stream::ImageDecodeParams;
use hayro_syntax::object::{Array, Name, Object, Stream};
use hayro_syntax::Filter;

/// An extracted image file.
pub struct ImageFile {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    pub ext: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Pixel size of an image XObject, from its dictionary.
pub fn dimensions(stream: &Stream<'_>) -> (u32, u32) {
    let d = stream.dict();
    (
        d.get::<u32>(keys::WIDTH).unwrap_or(0),
        d.get::<u32>(keys::HEIGHT).unwrap_or(0),
    )
}

/// Stencil masks are shapes painted in the fill colour, not pictures.
pub fn is_mask(stream: &Stream<'_>) -> bool {
    stream.dict().get::<bool>(keys::IMAGE_MASK).unwrap_or(false)
}

pub fn extract(stream: &Stream<'_>) -> Option<ImageFile> {
    let dict = stream.dict();
    let (width, height) = dimensions(stream);
    if width == 0 || height == 0 || is_mask(stream) {
        return None;
    }
    let filters = stream.filters();
    if filters.as_slice() == [Filter::DctDecode] {
        let bytes = stream.raw_data().into_owned();
        if bytes.starts_with(&[0xFF, 0xD8]) {
            return Some(ImageFile {
                bytes,
                mime: "image/jpeg",
                ext: "jpg",
                width,
                height,
            });
        }
    }
    // Colour space → component count (and palette for Indexed).
    let cs = dict.get::<Object<'_>>(keys::COLORSPACE);
    let (mut comps, palette) = color_info(cs.as_ref());
    let mut bpc = dict.get::<u8>(keys::BITS_PER_COMPONENT).unwrap_or(8);
    let params = ImageDecodeParams {
        is_indexed: palette.is_some(),
        bpc: Some(bpc),
        num_components: comps.map(|c| c as u8),
        target_dimension: None,
        width,
        height,
    };
    let res = stream.decoded_image(&params).ok()?;
    if let Some(info) = &res.image_data {
        bpc = info.bits_per_component;
        comps = match info.color_space {
            Some(hayro_syntax::object::stream::ImageColorSpace::Gray) => Some(1),
            Some(hayro_syntax::object::stream::ImageColorSpace::Rgb) => Some(3),
            Some(hayro_syntax::object::stream::ImageColorSpace::Cmyk) => Some(4),
            _ => comps,
        };
    }
    let data = res.data;
    let n = comps.unwrap_or(match palette {
        Some(_) => 1,
        None => {
            // Guess from the data length.
            let px = width as usize * height as usize;
            if px == 0 {
                return None;
            }
            (data.len() * 8 / (px * bpc.max(1) as usize)).clamp(1, 4)
        }
    });
    let samples = unpack(
        &data,
        width as usize,
        height as usize,
        n,
        bpc,
        palette.is_none(),
    )?;
    let (pixels, color) = match (&palette, n) {
        (Some((base, table)), 1) => {
            let mut out = Vec::with_capacity(samples.len() * 3);
            for &i in &samples {
                let i = i as usize;
                let px = match base {
                    1 => {
                        let g = *table.get(i).unwrap_or(&0);
                        [g, g, g]
                    }
                    4 => {
                        let c = |k: usize| *table.get(i * 4 + k).unwrap_or(&0) as f32 / 255.0;
                        cmyk(c(0), c(1), c(2), c(3))
                    }
                    _ => [
                        *table.get(i * 3).unwrap_or(&0),
                        *table.get(i * 3 + 1).unwrap_or(&0),
                        *table.get(i * 3 + 2).unwrap_or(&0),
                    ],
                };
                out.extend_from_slice(&px);
            }
            (out, png::ColorType::Rgb)
        }
        (_, 1) => (samples, png::ColorType::Grayscale),
        (_, 3) => (samples, png::ColorType::Rgb),
        (_, 4) => {
            let mut out = Vec::with_capacity(samples.len() / 4 * 3);
            for px in samples.as_chunks::<4>().0 {
                let f = |v: u8| v as f32 / 255.0;
                out.extend_from_slice(&cmyk(f(px[0]), f(px[1]), f(px[2]), f(px[3])));
            }
            (out, png::ColorType::Rgb)
        }
        _ => return None,
    };
    let mut bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut bytes, width, height);
        enc.set_color(color);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().ok()?;
        w.write_image_data(&pixels).ok()?;
        w.finish().ok()?;
    }
    Some(ImageFile {
        bytes,
        mime: "image/png",
        ext: "png",
        width,
        height,
    })
}

fn cmyk(c: f32, m: f32, y: f32, k: f32) -> [u8; 3] {
    let f = |v: f32| ((1.0 - v) * (1.0 - k) * 255.0).round().clamp(0.0, 255.0) as u8;
    [f(c), f(m), f(y)]
}

/// (components, Indexed palette as (base components, lookup bytes)).
type ColorInfo = (Option<usize>, Option<(usize, Vec<u8>)>);

fn color_info(cs: Option<&Object<'_>>) -> ColorInfo {
    let Some(cs) = cs else {
        return (None, None);
    };
    match cs {
        Object::Name(n) => (named(n), None),
        Object::Array(a) => array_info(a),
        _ => (None, None),
    }
}

fn named(n: &Name<'_>) -> Option<usize> {
    match n.as_ref() {
        b"DeviceGray" | b"CalGray" | b"G" => Some(1),
        b"DeviceRGB" | b"CalRGB" | b"RGB" | b"Lab" => Some(3),
        b"DeviceCMYK" | b"CMYK" => Some(4),
        _ => None,
    }
}

fn array_info(a: &Array<'_>) -> ColorInfo {
    let mut it = a.iter::<Object<'_>>();
    let Some(Object::Name(kind)) = it.next() else {
        return (None, None);
    };
    match kind.as_ref() {
        b"ICCBased" => {
            let n = match it.next() {
                Some(Object::Stream(s)) => s.dict().get::<usize>(b"N"),
                _ => None,
            };
            (n, None)
        }
        b"Indexed" | b"I" => {
            let base = it.next();
            let base_n = match &base {
                Some(Object::Name(n)) => named(n).unwrap_or(3),
                Some(Object::Array(b)) => array_info(b).0.unwrap_or(3),
                _ => 3,
            };
            let _hival = it.next();
            let table = match it.next() {
                Some(Object::String(s)) => s.as_bytes().to_vec(),
                Some(Object::Stream(s)) => s.decoded().map(|d| d.into_owned()).unwrap_or_default(),
                _ => Vec::new(),
            };
            (Some(1), Some((base_n, table)))
        }
        b"CalRGB" | b"Lab" => (Some(3), None),
        b"CalGray" => (Some(1), None),
        b"DeviceN" | b"Separation" => {
            let names = it.next();
            let n = match names {
                Some(Object::Array(n)) => n.iter::<Object<'_>>().count(),
                Some(Object::Name(_)) => 1,
                _ => 1,
            };
            (Some(n), None)
        }
        _ => (None, None),
    }
}

/// Unpack samples to one byte per component (scaling 1/2/4/16-bit data unless
/// they are palette indices).
fn unpack(data: &[u8], w: usize, h: usize, n: usize, bpc: u8, scale: bool) -> Option<Vec<u8>> {
    let total = w.checked_mul(h)?.checked_mul(n)?;
    if total > 400_000_000 {
        return None;
    }
    match bpc {
        8 => {
            if data.len() < total {
                return None;
            }
            Some(data[..total].to_vec())
        }
        16 => {
            if data.len() < total * 2 {
                return None;
            }
            Some(
                data.as_chunks::<2>()
                    .0
                    .iter()
                    .take(total)
                    .map(|c| c[0])
                    .collect(),
            )
        }
        1 | 2 | 4 => {
            let bits = bpc as usize;
            let row_bytes = (w * n * bits).div_ceil(8);
            if data.len() < row_bytes * h {
                return None;
            }
            let max = (1u16 << bits) - 1;
            let mut out = Vec::with_capacity(total);
            for y in 0..h {
                let row = &data[y * row_bytes..(y + 1) * row_bytes];
                for i in 0..w * n {
                    let bit = i * bits;
                    let byte = row[bit / 8];
                    let shift = 8 - bits - (bit % 8);
                    let v = (byte >> shift) as u16 & max;
                    out.push(if scale {
                        (v * 255 / max) as u8
                    } else {
                        v as u8
                    });
                }
            }
            Some(out)
        }
        _ => None,
    }
}
