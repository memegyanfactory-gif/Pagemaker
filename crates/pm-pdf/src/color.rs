//! Colour management for print output (EXP-20).
//!
//! RGB from the layout (sRGB) is converted to CMYK through `moxcms` using an
//! ICC output profile. By default that profile is generated here: "PM Generic
//! CMYK", an idealised subtractive press model with full grey-component
//! replacement, so neutral greys and near-black text come out on the black
//! plate only. A real job should use the printer's own profile (for example a
//! FOGRA or GRACoL characterisation), passed in through
//! [`crate::PdfOptions::output_profile`].
//!
//! The generated profile is ICC v4, class `prtr`, data space CMYK, PCS Lab, with
//! `A2B0` (CMYK → Lab) and `B2A0` (Lab → CMYK) as `mAB`/`mBA` CLUTs. It is our
//! own work, released with the app under its licence (no third-party data).

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use moxcms::{
    ColorProfile, DataColorSpace, Layout, LocalizableString, LutMultidimensionalType, LutStore,
    LutWarehouse, Matrix3d, ProfileClass, ProfileText, RenderingIntent, ToneReprCurve,
    TransformExecutor, TransformOptions, Vector3d, Xyzd,
};

/// Name of the generated output condition.
pub const GENERIC_CMYK_NAME: &str = "PM Generic CMYK (idealised press, full GCR)";

const D50: [f64; 3] = [0.9642, 1.0, 0.8249];

fn srgb_to_linear(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn lab_f(t: f64) -> f64 {
    if t > 216.0 / 24389.0 {
        t.cbrt()
    } else {
        (24389.0 / 27.0 * t + 16.0) / 116.0
    }
}

fn lab_f_inv(t: f64) -> f64 {
    if t * t * t > 216.0 / 24389.0 {
        t * t * t
    } else {
        (116.0 * t - 16.0) * 27.0 / 24389.0
    }
}

/// Gamma-encoded sRGB (0..1) to CIE Lab (D50).
fn srgb_to_lab(rgb: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = rgb.map(srgb_to_linear);
    // sRGB → XYZ, Bradford-adapted to D50.
    let x = 0.436_074_7 * r + 0.385_064_9 * g + 0.143_080_4 * b;
    let y = 0.222_504_5 * r + 0.716_878_6 * g + 0.060_616_9 * b;
    let z = 0.013_932_2 * r + 0.097_104_5 * g + 0.714_173_3 * b;
    let (fx, fy, fz) = (lab_f(x / D50[0]), lab_f(y / D50[1]), lab_f(z / D50[2]));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

fn lab_to_srgb(lab: [f64; 3]) -> [f64; 3] {
    let fy = (lab[0] + 16.0) / 116.0;
    let fx = fy + lab[1] / 500.0;
    let fz = fy - lab[2] / 200.0;
    let (x, y, z) = (
        lab_f_inv(fx) * D50[0],
        lab_f_inv(fy) * D50[1],
        lab_f_inv(fz) * D50[2],
    );
    let r = 3.133_856_1 * x - 1.616_866_7 * y - 0.490_614_6 * z;
    let g = -0.978_768_4 * x + 1.916_141_5 * y + 0.033_454 * z;
    let b = 0.071_945_3 * x - 0.228_991_4 * y + 1.405_242_7 * z;
    [r, g, b].map(linear_to_srgb)
}

/// The press model: each ink absorbs its complementary primary.
fn model_cmyk_to_srgb([c, m, y, k]: [f64; 4]) -> [f64; 3] {
    [
        (1.0 - c) * (1.0 - k),
        (1.0 - m) * (1.0 - k),
        (1.0 - y) * (1.0 - k),
    ]
}

/// Inverse of the press model with full grey-component replacement: the common
/// part of C, M and Y goes to K, so neutrals print on the black plate only.
fn model_srgb_to_cmyk(rgb: [f64; 3]) -> [f64; 4] {
    let [r, g, b] = rgb.map(|v| v.clamp(0.0, 1.0));
    let k = 1.0 - r.max(g).max(b);
    if k >= 1.0 - 1e-9 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let d = 1.0 - k;
    [(d - r) / d, (d - g) / d, (d - b) / d, k]
}

fn encode_lab(lab: [f64; 3]) -> [u16; 3] {
    [
        (lab[0] / 100.0 * 65535.0).round().clamp(0.0, 65535.0) as u16,
        ((lab[1] + 128.0) / 255.0 * 65535.0)
            .round()
            .clamp(0.0, 65535.0) as u16,
        ((lab[2] + 128.0) / 255.0 * 65535.0)
            .round()
            .clamp(0.0, 65535.0) as u16,
    ]
}

fn identity_curves(n: usize) -> Vec<ToneReprCurve> {
    (0..n).map(|_| ToneReprCurve::Lut(Vec::new())).collect()
}

fn text(s: &str) -> Option<ProfileText> {
    Some(ProfileText::Localizable(vec![LocalizableString {
        language: "en".into(),
        country: "US".into(),
        value: s.into(),
    }]))
}

/// Build the generated CMYK output profile.
fn generic_cmyk_profile() -> ColorProfile {
    // A2B0: CMYK → Lab, 9 grid points per ink.
    const GA: usize = 9;
    let mut a2b = Vec::with_capacity(GA.pow(4) * 3);
    for c in 0..GA {
        for m in 0..GA {
            for y in 0..GA {
                for k in 0..GA {
                    let s = (GA - 1) as f64;
                    let rgb = model_cmyk_to_srgb([
                        c as f64 / s,
                        m as f64 / s,
                        y as f64 / s,
                        k as f64 / s,
                    ]);
                    a2b.extend(encode_lab(srgb_to_lab(rgb)));
                }
            }
        }
    }
    // B2A0: Lab → CMYK, 17 grid points per axis.
    const GB: usize = 17;
    let mut b2a = Vec::with_capacity(GB.pow(3) * 4);
    for l in 0..GB {
        for a in 0..GB {
            for b in 0..GB {
                let s = (GB - 1) as f64;
                let lab = [
                    l as f64 / s * 100.0,
                    a as f64 / s * 255.0 - 128.0,
                    b as f64 / s * 255.0 - 128.0,
                ];
                let cmyk = model_srgb_to_cmyk(lab_to_srgb(lab));
                b2a.extend(cmyk.map(|v| (v * 65535.0).round().clamp(0.0, 65535.0) as u16));
            }
        }
    }
    let mut grid_a = [0u8; 16];
    grid_a[..4].fill(GA as u8);
    let mut grid_b = [0u8; 16];
    grid_b[..3].fill(GB as u8);
    let a2b = LutWarehouse::Multidimensional(LutMultidimensionalType {
        num_input_channels: 4,
        num_output_channels: 3,
        grid_points: grid_a,
        clut: Some(LutStore::Store16(a2b)),
        a_curves: identity_curves(4),
        b_curves: identity_curves(3),
        m_curves: Vec::new(),
        matrix: Matrix3d::IDENTITY,
        bias: Vector3d { v: [0.0; 3] },
    });
    let b2a = LutWarehouse::Multidimensional(LutMultidimensionalType {
        num_input_channels: 3,
        num_output_channels: 4,
        grid_points: grid_b,
        clut: Some(LutStore::Store16(b2a)),
        a_curves: identity_curves(4),
        b_curves: identity_curves(3),
        m_curves: Vec::new(),
        matrix: Matrix3d::IDENTITY,
        bias: Vector3d { v: [0.0; 3] },
    });
    let d50 = Xyzd {
        x: D50[0],
        y: D50[1],
        z: D50[2],
    };
    let mut p = ColorProfile::default();
    p.pcs = DataColorSpace::Lab;
    p.color_space = DataColorSpace::Cmyk;
    p.profile_class = ProfileClass::OutputDevice;
    p.rendering_intent = RenderingIntent::Perceptual;
    p.white_point = d50;
    p.media_white_point = Some(d50);
    // Only the required A2B0 and B2A0 (perceptual): the other intents fall back
    // to them, and the profile stays small enough to embed in every PDF/X.
    p.lut_a_to_b_perceptual = Some(a2b);
    p.lut_b_to_a_perceptual = Some(b2a);
    p.description = text(GENERIC_CMYK_NAME);
    p.copyright = text("No copyright, use freely (generated by pm-pdf)");
    p
}

/// The generated profile, encoded once per process.
pub fn generic_cmyk_icc() -> &'static [u8] {
    static ICC: OnceLock<Vec<u8>> = OnceLock::new();
    ICC.get_or_init(|| {
        generic_cmyk_profile()
            .encode()
            .expect("generated CMYK profile encodes")
    })
}

type Executor = Arc<dyn TransformExecutor<u8> + Send + Sync>;

/// sRGB → CMYK converter with a cache for flat colours.
pub struct CmykConverter {
    transform: Executor,
    cache: HashMap<[u8; 3], [f32; 4]>,
    /// ICC bytes of the output profile (for the output intent).
    pub icc: Vec<u8>,
}

impl CmykConverter {
    /// Build a converter for `profile` (CMYK ICC bytes), or the generated one.
    pub fn new(profile: Option<&[u8]>) -> Result<CmykConverter, String> {
        let icc = profile.unwrap_or_else(|| generic_cmyk_icc()).to_vec();
        let dst = ColorProfile::new_from_slice(&icc).map_err(|e| format!("{e:?}"))?;
        if dst.color_space != DataColorSpace::Cmyk {
            return Err("output profile is not CMYK".into());
        }
        let transform = ColorProfile::new_srgb()
            .create_transform_8bit(
                Layout::Rgb,
                &dst,
                Layout::Rgba,
                TransformOptions {
                    rendering_intent: RenderingIntent::Perceptual,
                    ..TransformOptions::default()
                },
            )
            .map_err(|e| format!("{e:?}"))?;
        Ok(CmykConverter {
            transform,
            cache: HashMap::new(),
            icc,
        })
    }

    /// Convert a flat colour. Neutral greys (including near-black body text)
    /// go to the black plate only: `(0, 0, 0, 1 - grey)`.
    pub fn flat(&mut self, c: [u8; 3]) -> [f32; 4] {
        if let Some(v) = self.cache.get(&c) {
            return *v;
        }
        let v = match neutral(c) {
            Some(k) => [0.0, 0.0, 0.0, k as f32 / 255.0],
            None => {
                let mut out = [0u8; 4];
                if self.transform.transform(&c, &mut out).is_err() {
                    let m = model_srgb_to_cmyk(c.map(|v| v as f64 / 255.0));
                    m.map(|v| v as f32)
                } else {
                    out.map(|v| v as f32 / 255.0)
                }
            }
        };
        self.cache.insert(c, v);
        v
    }

    /// Convert interleaved RGB pixels to interleaved CMYK (0 = no ink).
    pub fn pixels(&self, rgb: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8; rgb.len() / 3 * 4];
        let rgb = &rgb[..rgb.len() / 3 * 3];
        let failed = self.transform.transform(rgb, &mut out).is_err();
        let (src, _) = rgb.as_chunks::<3>();
        let (dst, _) = out.as_chunks_mut::<4>();
        for (s, d) in src.iter().zip(dst.iter_mut()) {
            if let Some(k) = neutral(*s) {
                // Neutral pixels on the black plate only, as for flat colours.
                *d = [0, 0, 0, k];
            } else if failed {
                let m = model_srgb_to_cmyk(s.map(|v| v as f64 / 255.0));
                *d = m.map(|v| (v * 255.0).round() as u8);
            }
        }
        out
    }
}

/// `Some(k)` (black ink, 0..=255) when the colour is a neutral grey.
fn neutral(c: [u8; 3]) -> Option<u8> {
    let (lo, hi) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    (hi - lo <= 3).then(|| 255 - ((c[0] as u16 + c[1] as u16 + c[2] as u16) / 3) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_profile_round_trips_through_moxcms() {
        let icc = generic_cmyk_icc();
        let p = ColorProfile::new_from_slice(icc).expect("moxcms parses our profile");
        assert_eq!(p.color_space, DataColorSpace::Cmyk);
        assert_eq!(p.pcs, DataColorSpace::Lab);
        assert_eq!(&icc[36..40], b"acsp");
        assert_eq!(&icc[12..16], b"prtr");
    }

    #[test]
    fn converts_colours_sensibly() {
        let mut cv = CmykConverter::new(None).unwrap();
        assert_eq!(cv.flat([255, 255, 255]), [0.0, 0.0, 0.0, 0.0]);
        let body = cv.flat([0x1a, 0x1a, 0x1a]);
        assert_eq!(&body[..3], &[0.0, 0.0, 0.0]);
        assert!((0.88..=1.0).contains(&body[3]), "{body:?}");
        // Pure red: magenta and yellow, little cyan.
        let red = cv.flat([255, 0, 0]);
        assert!(red[1] > 0.7 && red[2] > 0.7 && red[0] < 0.2, "{red:?}");
        // Blue: cyan and magenta.
        let blue = cv.flat([0, 0, 255]);
        assert!(blue[0] > 0.7 && blue[1] > 0.7 && blue[2] < 0.25, "{blue:?}");
        let px = cv.pixels(&[255, 0, 0, 128, 128, 128]);
        assert_eq!(&px[4..8], &[0, 0, 0, 127]);
        assert!(px[1] > 170 && px[2] > 170);
    }
}
