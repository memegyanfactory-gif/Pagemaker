//! Page items: the manual, PageMaker-style layer (presentation layer, §3.1).
//!
//! The main story autoflows through master columns. Page items sit on top: text
//! frames that thread a story of their own (LAY-03, LAY-32), image frames with
//! fit and crop (IMG-03), and simple shapes. Every item is *pinned*: it keeps its
//! page and its position relative to the page, and is re-mapped proportionally
//! when the page size changes (LAY-11).

use serde::{Deserialize, Serialize};

use crate::doc::{AssetId, StoryId};

/// Stable identifier for a page item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ItemId(pub u64);

/// How an image fills its frame (IMG-03).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Fit {
    /// Whole image visible, letterboxed.
    #[default]
    Fit,
    /// Frame fully covered, image cropped.
    Fill,
    /// Actual size (72 ppi = 1 px per point scaled by `scale`), centred.
    Center,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ItemKind {
    /// A text frame showing part of `story`; frames of one story are threaded in
    /// ascending `order` (UI-07, UI-08).
    Text {
        story: StoryId,
        order: u32,
        #[serde(default = "one")]
        columns: u32,
        #[serde(default)]
        gutter: f64,
        /// Inset from the frame edge to the text, in points.
        #[serde(default)]
        inset: f64,
    },
    /// A placed image (IMG-01..03). `offset` moves the image inside the frame
    /// (crop by dragging), `scale` multiplies the fit scale.
    Image {
        asset: AssetId,
        #[serde(default)]
        fit: Fit,
        #[serde(default)]
        offset: [f64; 2],
        #[serde(default = "unit_scale")]
        scale: f64,
    },
    Rect {
        #[serde(default)]
        radius: f64,
    },
    Ellipse,
    /// A straight line from the frame's top-left to its bottom-right corner (or
    /// the other diagonal when `rising`).
    Line {
        #[serde(default)]
        rising: bool,
    },
}

fn one() -> u32 {
    1
}

fn unit_scale() -> f64 {
    1.0
}

/// Text wrap around an item (LAY-20).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Wrap {
    /// Jump over for frames, images and shapes; none for lines.
    #[default]
    Auto,
    /// Text runs underneath/over the item.
    None,
    /// Text stops above the item and continues below it.
    JumpOver,
    /// Text flows beside the item, on its wider side (LAY-20).
    Around,
}

/// Fill and stroke for shapes and frames.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Paint {
    pub fill: Option<[u8; 3]>,
    pub stroke: Option<[u8; 3]>,
    pub stroke_width: f64,
}

impl Default for Paint {
    fn default() -> Self {
        Paint {
            fill: None,
            stroke: Some([0x1a, 0x1a, 0x1a]),
            stroke_width: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageItem {
    pub id: ItemId,
    /// 0-based page index.
    pub page: usize,
    /// x, y, w, h in points from the page's top-left trim corner.
    pub rect: [f64; 4],
    /// Page size (w, h in points) the rect was placed on; when the page size
    /// changes the rect is scaled proportionally (pinned items, LAY-11).
    pub placed_on: [f64; 2],
    pub kind: ItemKind,
    #[serde(default)]
    pub paint: Paint,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub wrap: Wrap,
    /// Gap kept between the item and wrapped text, in points.
    #[serde(default = "standoff")]
    pub standoff: f64,
}

fn standoff() -> f64 {
    6.0
}

impl PageItem {
    /// The item's rect on a page of size `w` × `h`.
    pub fn rect_on(&self, w: f64, h: f64) -> [f64; 4] {
        let [pw, ph] = self.placed_on;
        if pw <= 0.0 || ph <= 0.0 || ((pw - w).abs() < 1e-6 && (ph - h).abs() < 1e-6) {
            return self.rect;
        }
        let (sx, sy) = (w / pw, h / ph);
        let [x, y, rw, rh] = self.rect;
        [x * sx, y * sy, rw * sx, rh * sy]
    }

    /// Whether text wraps around this item.
    pub fn wraps(&self) -> bool {
        match self.wrap {
            Wrap::Auto => !matches!(self.kind, ItemKind::Line { .. }),
            Wrap::None => false,
            Wrap::JumpOver | Wrap::Around => true,
        }
    }

    /// Text flows beside this item rather than jumping over it.
    pub fn wraps_around(&self) -> bool {
        self.wrap == Wrap::Around
    }

    pub fn is_text(&self) -> bool {
        matches!(self.kind, ItemKind::Text { .. })
    }

    pub fn label(&self) -> &'static str {
        match self.kind {
            ItemKind::Text { .. } => "Text frame",
            ItemKind::Image { .. } => "Image",
            ItemKind::Rect { .. } => "Rectangle",
            ItemKind::Ellipse => "Ellipse",
            ItemKind::Line { .. } => "Line",
        }
    }
}
