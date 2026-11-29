//! Length units. Internally every length is a PDF point (1/72 in) stored as `f64`
//! (decision E1). Presets keep their defining unit and convert exactly.

use std::fmt;
use std::str::FromStr;

/// Points per inch (exact).
pub const PT_PER_IN: f64 = 72.0;
/// Millimetres per inch (exact).
pub const MM_PER_IN: f64 = 25.4;
/// Points per millimetre (exact ratio 72 / 25.4).
pub const PT_PER_MM: f64 = PT_PER_IN / MM_PER_IN;

/// A length in PDF points.
#[derive(
    serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, PartialOrd, Default,
)]
pub struct Pt(pub f64);

impl Pt {
    pub const ZERO: Pt = Pt(0.0);

    pub fn from_mm(mm: f64) -> Pt {
        Pt(mm * PT_PER_MM)
    }
    pub fn from_in(inches: f64) -> Pt {
        Pt(inches * PT_PER_IN)
    }
    pub fn to_mm(self) -> f64 {
        self.0 / PT_PER_MM
    }
    pub fn to_in(self) -> f64 {
        self.0 / PT_PER_IN
    }
}

impl std::ops::Add for Pt {
    type Output = Pt;
    fn add(self, o: Pt) -> Pt {
        Pt(self.0 + o.0)
    }
}
impl std::ops::Sub for Pt {
    type Output = Pt;
    fn sub(self, o: Pt) -> Pt {
        Pt(self.0 - o.0)
    }
}
impl std::ops::Mul<f64> for Pt {
    type Output = Pt;
    fn mul(self, k: f64) -> Pt {
        Pt(self.0 * k)
    }
}

/// Units a user can type or display.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Pt,
    Mm,
    Cm,
    In,
    /// Pica = 12 pt.
    Pica,
    /// CSS pixel at 96 ppi (used for screen presets).
    Px,
}

impl Unit {
    pub fn to_pt(self, v: f64) -> Pt {
        Pt(match self {
            Unit::Pt => v,
            Unit::Mm => v * PT_PER_MM,
            Unit::Cm => v * 10.0 * PT_PER_MM,
            Unit::In => v * PT_PER_IN,
            Unit::Pica => v * 12.0,
            Unit::Px => v * PT_PER_IN / 96.0,
        })
    }
    pub fn from_pt(self, p: Pt) -> f64 {
        match self {
            Unit::Pt => p.0,
            Unit::Mm => p.0 / PT_PER_MM,
            Unit::Cm => p.0 / PT_PER_MM / 10.0,
            Unit::In => p.0 / PT_PER_IN,
            Unit::Pica => p.0 / 12.0,
            Unit::Px => p.0 * 96.0 / PT_PER_IN,
        }
    }
    fn suffix(self) -> &'static str {
        match self {
            Unit::Pt => "pt",
            Unit::Mm => "mm",
            Unit::Cm => "cm",
            Unit::In => "in",
            Unit::Pica => "p",
            Unit::Px => "px",
        }
    }
}

impl fmt::Display for Unit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.suffix())
    }
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ParseLengthError(pub String);

impl fmt::Display for ParseLengthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cannot parse length: {}", self.0)
    }
}
impl std::error::Error for ParseLengthError {}

/// Parse user input such as `6in`, `148 mm`, `36pt`, `3p6` (3 picas 6 points),
/// `1.5"` or a bare number (interpreted in `default_unit`).
pub fn parse_length(input: &str, default_unit: Unit) -> Result<Pt, ParseLengthError> {
    let s = input.trim().to_ascii_lowercase();
    let err = || ParseLengthError(input.to_string());
    if s.is_empty() {
        return Err(err());
    }
    // Unit suffixes (checked before pica notation, which also uses "p").
    let suffixes: [(&str, Unit); 9] = [
        ("inch", Unit::In),
        ("pica", Unit::Pica),
        ("mm", Unit::Mm),
        ("cm", Unit::Cm),
        ("in", Unit::In),
        ("\"", Unit::In),
        ("pt", Unit::Pt),
        ("px", Unit::Px),
        ("pc", Unit::Pica),
    ];
    for (suf, unit) in suffixes {
        if let Some(num) = s.strip_suffix(suf) {
            let v: f64 = num.trim().parse().map_err(|_| err())?;
            return Ok(unit.to_pt(v));
        }
    }
    // Pica notation: <picas>p<points>, e.g. 36p0, 3p6, p6.
    if let Some((a, b)) = s.split_once('p') {
        let num = |t: &str| -> Result<f64, ParseLengthError> {
            let t = t.trim();
            if t.is_empty() {
                Ok(0.0)
            } else {
                t.parse().map_err(|_| err())
            }
        };
        if a.trim().is_empty() && b.trim().is_empty() {
            return Err(err());
        }
        return Ok(Pt(num(a)? * 12.0 + num(b)?));
    }
    let v = f64::from_str(&s).map_err(|_| err())?;
    Ok(default_unit.to_pt(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn a4_is_not_rounded() {
        let w = Pt::from_mm(210.0);
        let h = Pt::from_mm(297.0);
        assert!(close(w.0, 595.275_590_551_181_1));
        assert!(close(h.0, 841.889_763_779_527_6));
    }

    #[test]
    fn letter_is_exact() {
        assert_eq!(Pt::from_in(8.5).0, 612.0);
        assert_eq!(Pt::from_in(11.0).0, 792.0);
    }

    #[test]
    fn parses_common_inputs() {
        assert_eq!(parse_length("6in", Unit::Mm).unwrap().0, 432.0);
        assert!(close(
            parse_length("148 mm", Unit::Pt).unwrap().to_mm(),
            148.0
        ));
        assert_eq!(parse_length("36pt", Unit::Mm).unwrap().0, 36.0);
        assert_eq!(parse_length("3p6", Unit::Mm).unwrap().0, 42.0);
        assert_eq!(parse_length("36p0", Unit::Mm).unwrap().0, 432.0);
        assert_eq!(parse_length("1.5\"", Unit::Mm).unwrap().0, 108.0);
        assert_eq!(parse_length("10", Unit::Pt).unwrap().0, 10.0);
        assert!(close(parse_length("2cm", Unit::Pt).unwrap().to_mm(), 20.0));
        assert_eq!(parse_length("96px", Unit::Pt).unwrap().0, 72.0);
        assert_eq!(parse_length("3pc", Unit::Pt).unwrap().0, 36.0);
        assert_eq!(parse_length("2 pica", Unit::Pt).unwrap().0, 24.0);
        assert_eq!(parse_length("p6", Unit::Mm).unwrap().0, 6.0);
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_length("", Unit::Pt).is_err());
        assert!(parse_length("abc", Unit::Pt).is_err());
        assert!(parse_length("12furlongs", Unit::Pt).is_err());
        assert!(parse_length("p", Unit::Pt).is_err());
    }

    #[test]
    fn round_trips_units() {
        for u in [Unit::Pt, Unit::Mm, Unit::Cm, Unit::In, Unit::Pica, Unit::Px] {
            assert!(close(u.from_pt(u.to_pt(123.456)), 123.456));
        }
    }
}
