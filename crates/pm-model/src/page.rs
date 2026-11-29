//! Page sizes, presets and document page setup (PAGE-01 … PAGE-09).

use crate::units::{Pt, Unit};

/// Natural orientation of a size as defined (not the user's current choice).
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Portrait,
    Landscape,
    Square,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    Portrait,
    Landscape,
}

/// A page-size preset, stored in its defining unit so conversions stay exact.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq)]
pub struct Preset {
    pub group: String,
    pub name: String,
    pub width: f64,
    pub height: f64,
    pub unit: Unit,
}

impl Preset {
    pub fn width_pt(&self) -> Pt {
        self.unit.to_pt(self.width)
    }
    pub fn height_pt(&self) -> Pt {
        self.unit.to_pt(self.height)
    }
    pub fn shape(&self) -> Shape {
        shape_of(self.width, self.height)
    }
    pub fn size(&self) -> PageSize {
        PageSize {
            width: self.width_pt(),
            height: self.height_pt(),
        }
    }
}

fn shape_of(w: f64, h: f64) -> Shape {
    if (w - h).abs() < 1e-9 {
        Shape::Square
    } else if w < h {
        Shape::Portrait
    } else {
        Shape::Landscape
    }
}

const PRESETS_TSV: &str = include_str!("../data/page-presets.tsv");

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PresetParseError {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for PresetParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "preset line {}: {}", self.line, self.message)
    }
}
impl std::error::Error for PresetParseError {}

/// Parse a preset table (format documented at the top of `data/page-presets.tsv`).
pub fn parse_presets(tsv: &str) -> Result<Vec<Preset>, PresetParseError> {
    let mut out = Vec::new();
    for (i, raw) in tsv.lines().enumerate() {
        let line = raw.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let e = |m: &str| PresetParseError {
            line: i + 1,
            message: m.to_string(),
        };
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 5 {
            return Err(e("expected 5 tab-separated columns"));
        }
        let width: f64 = cols[2].parse().map_err(|_| e("bad width"))?;
        let height: f64 = cols[3].parse().map_err(|_| e("bad height"))?;
        if width <= 0.0 || height <= 0.0 {
            return Err(e("dimensions must be positive"));
        }
        let unit = match cols[4] {
            "mm" => Unit::Mm,
            "in" => Unit::In,
            "px" => Unit::Px,
            _ => return Err(e("unit must be mm, in or px")),
        };
        out.push(Preset {
            group: cols[0].to_string(),
            name: cols[1].to_string(),
            width,
            height,
            unit,
        });
    }
    Ok(out)
}

/// The built-in presets shipped with the app.
pub fn builtin_presets() -> Vec<Preset> {
    parse_presets(PRESETS_TSV).expect("built-in preset table is valid")
}

/// Find a built-in preset by name (case-insensitive). If a size appears in several
/// groups the first one wins; they are identical sizes.
pub fn find_preset(name: &str) -> Option<Preset> {
    builtin_presets()
        .into_iter()
        .find(|p| p.name.eq_ignore_ascii_case(name))
}

/// Trim size in points, already oriented.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct PageSize {
    pub width: Pt,
    pub height: Pt,
}

/// Allowed custom size range (PAGE-09): 10 mm … 200 in.
pub const MIN_PAGE_SIDE_MM: f64 = 10.0;
pub const MAX_PAGE_SIDE_IN: f64 = 200.0;

impl PageSize {
    pub fn new(width: Pt, height: Pt) -> Result<PageSize, String> {
        let min = Pt::from_mm(MIN_PAGE_SIDE_MM);
        let max = Pt::from_in(MAX_PAGE_SIDE_IN);
        for (label, v) in [("width", width), ("height", height)] {
            if !(v.0.is_finite()) || v < min || v > max {
                return Err(format!(
                    "{label} must be between {MIN_PAGE_SIDE_MM} mm and {MAX_PAGE_SIDE_IN} in"
                ));
            }
        }
        Ok(PageSize { width, height })
    }

    /// Return this size in the requested orientation. Squares are unchanged.
    pub fn oriented(self, o: Orientation) -> PageSize {
        let is_landscape = self.width > self.height;
        let want_landscape = o == Orientation::Landscape;
        if self.width == self.height || is_landscape == want_landscape {
            self
        } else {
            PageSize {
                width: self.height,
                height: self.width,
            }
        }
    }
}

/// Four-sided inset. For facing pages `left` is the inside and `right` the outside.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Default)]
pub struct Insets {
    pub top: Pt,
    pub bottom: Pt,
    pub left: Pt,
    pub right: Pt,
}

impl Insets {
    pub fn uniform(v: Pt) -> Insets {
        Insets {
            top: v,
            bottom: v,
            left: v,
            right: v,
        }
    }
}

/// Which edge pages are bound on (PAGE-05, D8).
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Binding {
    Left,
    Right,
}

/// Document-level page setup.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq)]
pub struct PageSetup {
    pub size: PageSize,
    pub facing_pages: bool,
    pub binding: Binding,
    /// When `facing_pages`, `left` = inside and `right` = outside.
    pub margins: Insets,
    pub columns: u32,
    pub gutter: Pt,
    pub bleed: Insets,
    pub slug: Insets,
}

impl PageSetup {
    /// Sensible defaults for a size (PAGE-08 / research §3.13): bleed 3 mm for metric
    /// presets and 0.125 in for imperial ones; margins 0.5 in / 12.7 mm.
    pub fn for_preset(p: &Preset) -> PageSetup {
        let bleed = match p.unit {
            Unit::In => Pt::from_in(0.125),
            Unit::Px => Pt::ZERO,
            _ => Pt::from_mm(3.0),
        };
        let margin = match p.unit {
            Unit::Px => Pt::ZERO,
            _ => Pt::from_in(0.5),
        };
        PageSetup {
            size: p.size(),
            facing_pages: false,
            binding: Binding::Left,
            margins: Insets::uniform(margin),
            columns: 1,
            gutter: Pt(12.0),
            bleed: Insets::uniform(bleed),
            slug: Insets::default(),
        }
    }

    /// Is page `index` (0-based; page 1 = index 0) a left-hand page?
    /// With left binding, page 1 is a right-hand (recto) page.
    pub fn is_left_page(&self, index: usize) -> bool {
        if !self.facing_pages {
            return false;
        }
        let odd_page_number = index.is_multiple_of(2); // page 1, 3, 5 …
        match self.binding {
            Binding::Left => !odd_page_number,
            Binding::Right => odd_page_number,
        }
    }

    /// Margins resolved to physical left/right for a given page.
    pub fn page_margins(&self, index: usize) -> Insets {
        let m = self.margins;
        if !self.facing_pages {
            return m;
        }
        // The spine sits between the two pages of a spread, so a right-hand page
        // always has its inside edge on the left. Binding only decides which page
        // numbers are right-hand pages.
        if !self.is_left_page(index) {
            Insets {
                top: m.top,
                bottom: m.bottom,
                left: m.left,
                right: m.right,
            }
        } else {
            Insets {
                top: m.top,
                bottom: m.bottom,
                left: m.right,
                right: m.left,
            }
        }
    }

    /// Bleed for a page. Books never bleed on the binding edge (research §3.13).
    pub fn page_bleed(&self, index: usize) -> Insets {
        let mut b = self.bleed;
        if self.facing_pages {
            if !self.is_left_page(index) {
                b.left = Pt::ZERO;
            } else {
                b.right = Pt::ZERO;
            }
        }
        b
    }
}

/// KDP inside-margin rule by page count (PAGE-21; research §3.13). Returns inches.
pub fn kdp_min_inside_margin_in(page_count: u32) -> Option<f64> {
    match page_count {
        24..=150 => Some(0.375),
        151..=300 => Some(0.5),
        301..=500 => Some(0.625),
        501..=700 => Some(0.75),
        701..=828 => Some(0.875),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_table_parses_and_names_are_unique_per_group() {
        // The same size may appear in several groups (e.g. 8 × 10 in), but never
        // twice in one group.
        let ps = builtin_presets();
        assert!(ps.len() >= 50);
        let mut names: Vec<_> = ps
            .iter()
            .map(|p| (p.group.clone(), p.name.to_lowercase()))
            .collect();
        names.sort();
        let before = names.len();
        names.dedup();
        assert_eq!(before, names.len(), "duplicate preset names");
    }

    #[test]
    fn iso_a_halves_each_step() {
        // Each A size is the previous one folded in half (floored to whole mm).
        let ps = builtin_presets();
        let a: Vec<_> = (0..=10)
            .map(|i| ps.iter().find(|p| p.name == format!("A{i}")).unwrap())
            .collect();
        for w in a.windows(2) {
            assert_eq!(w[1].height, w[0].width);
            assert_eq!(w[1].width, (w[0].height / 2.0).floor());
        }
    }

    #[test]
    fn key_sizes_exact() {
        let a4 = find_preset("a4").unwrap().size();
        assert!((a4.width.to_mm() - 210.0).abs() < 1e-9);
        let letter = find_preset("Letter").unwrap().size();
        assert_eq!((letter.width.0, letter.height.0), (612.0, 792.0));
        let ledger = find_preset("Ledger").unwrap();
        assert_eq!(ledger.shape(), Shape::Landscape);
        assert_eq!(find_preset("4 × 4 in").unwrap().shape(), Shape::Square);
    }

    #[test]
    fn orientation_swaps_except_square() {
        let a5 = find_preset("A5").unwrap().size();
        let l = a5.oriented(Orientation::Landscape);
        assert_eq!((l.width, l.height), (a5.height, a5.width));
        assert_eq!(l.oriented(Orientation::Portrait), a5);
        let sq = find_preset("6 × 6 in").unwrap().size();
        assert_eq!(sq.oriented(Orientation::Landscape), sq);
    }

    #[test]
    fn custom_size_limits() {
        assert!(PageSize::new(Pt::from_mm(5.0), Pt::from_mm(100.0)).is_err());
        assert!(PageSize::new(Pt::from_in(201.0), Pt::from_in(10.0)).is_err());
        assert!(PageSize::new(Pt::from_in(4.0), Pt::from_in(5.0)).is_ok());
    }

    #[test]
    fn defaults_by_unit() {
        let a4 = PageSetup::for_preset(&find_preset("A4").unwrap());
        assert!((a4.bleed.top.to_mm() - 3.0).abs() < 1e-9);
        let six_nine = PageSetup::for_preset(&find_preset("6 × 9 in").unwrap());
        assert_eq!(six_nine.bleed.top, Pt::from_in(0.125));
    }

    #[test]
    fn facing_pages_mirror_margins_and_drop_spine_bleed() {
        let mut s = PageSetup::for_preset(&find_preset("6 × 9 in").unwrap());
        s.facing_pages = true;
        s.margins = Insets {
            top: Pt(36.0),
            bottom: Pt(36.0),
            left: Pt(54.0),
            right: Pt(36.0),
        };
        // Page 1 is a recto: spine on its left.
        assert!(!s.is_left_page(0));
        assert_eq!(s.page_margins(0).left, Pt(54.0));
        assert_eq!(s.page_bleed(0).left, Pt::ZERO);
        assert!(s.page_bleed(0).right > Pt::ZERO);
        // Page 2 is a verso: spine on its right.
        assert!(s.is_left_page(1));
        assert_eq!(s.page_margins(1).right, Pt(54.0));
        assert_eq!(s.page_bleed(1).right, Pt::ZERO);
        // Right-bound (RTL) books flip this.
        s.binding = Binding::Right;
        assert!(s.is_left_page(0));
        assert_eq!(s.page_margins(0).right, Pt(54.0));
    }

    #[test]
    fn kdp_gutter_table() {
        assert_eq!(kdp_min_inside_margin_in(24), Some(0.375));
        assert_eq!(kdp_min_inside_margin_in(300), Some(0.5));
        assert_eq!(kdp_min_inside_margin_in(828), Some(0.875));
        assert_eq!(kdp_min_inside_margin_in(10), None);
    }

    #[test]
    fn parser_reports_bad_lines() {
        let err = parse_presets("G\tX\t1\t2\tfurlong").unwrap_err();
        assert_eq!(err.line, 1);
        assert!(parse_presets("G\tX\t1\t2").is_err());
        assert!(parse_presets("G\tX\t-1\t2\tmm").is_err());
    }
}
