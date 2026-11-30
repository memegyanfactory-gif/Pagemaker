//! Printer's marks in the slug (EXP-02, EXP-22): crop marks, bleed marks,
//! registration targets and a page-information line. Everything is drawn in
//! the `/All` separation (registration colour) outside the bleed box, with the
//! content origin at the trim box's bottom-left corner.

use std::sync::Arc;

use pdf_writer::{Content, Name};
use pm_layout::{GlyphRun, PageLayout};
use pm_text::font::{FontBook, FontId, Shaped};

use crate::{Geometry, PdfOptions};

/// Gap between the bleed edge and the start of a mark.
const OFFSET: f64 = 3.0;
/// Length of crop and bleed marks.
const LEN: f64 = 12.0;
/// Extra media around the bleed box when any mark is on.
pub(crate) const SLUG: f64 = OFFSET + LEN + 3.0;
/// Page-information text size.
const INFO_SIZE: f64 = 6.0;
const TARGET_R: f32 = 4.0;

/// Use the registration colour (100% on every plate) for fills.
pub(crate) fn registration_fill(content: &mut Content) {
    content.set_fill_color_space(Name(b"All"));
    content.set_fill_color([1.0]);
}

/// The page-information line, placed in the bottom slug right of centre (left
/// of the bottom registration target when it would not fit).
pub(crate) fn info_run(
    page: &PageLayout,
    g: &Geometry,
    font: FontId,
    shaped: Arc<Shaped>,
    book: &FontBook,
) -> GlyphRun {
    let upem = book.get(font).units_per_em as f64;
    let width = shaped.advance as f64 * INFO_SIZE / upem;
    let right = page.width / 2.0 + 2.0 * TARGET_R as f64 + 6.0;
    let x = if right + width <= page.width {
        right
    } else {
        (page.width / 2.0 - 2.0 * TARGET_R as f64 - 6.0 - width).max(0.0)
    };
    GlyphRun {
        x,
        // `y` is a baseline in top-down page coordinates: below the trim edge.
        y: page.height + g.bleed[2] + OFFSET + 9.0,
        font,
        size: INFO_SIZE,
        shaped,
        color: [0, 0, 0],
    }
}

fn target(content: &mut Content, cx: f32, cy: f32) {
    let r = TARGET_R;
    let k = 0.552_284_8 * r;
    content.move_to(cx + r, cy);
    content.cubic_to(cx + r, cy + k, cx + k, cy + r, cx, cy + r);
    content.cubic_to(cx - k, cy + r, cx - r, cy + k, cx - r, cy);
    content.cubic_to(cx - r, cy - k, cx - k, cy - r, cx, cy - r);
    content.cubic_to(cx + k, cy - r, cx + r, cy - k, cx + r, cy);
    content.close_path();
    let l = r + 2.0;
    content.move_to(cx - l, cy);
    content.line_to(cx + l, cy);
    content.move_to(cx, cy - l);
    content.line_to(cx, cy + l);
}

/// Draw the enabled marks (not the page-information text).
pub(crate) fn draw(content: &mut Content, page: &PageLayout, g: &Geometry, opts: &PdfOptions) {
    let [bt, br, bb, bl] = g.bleed;
    let (w, h) = (page.width, page.height);
    content.save_state();
    content.set_stroke_color_space(Name(b"All"));
    content.set_stroke_color([1.0]);
    content.set_line_width(0.25);
    let corners = [
        (0.0, 0.0, -1.0, -1.0),
        (w, 0.0, 1.0, -1.0),
        (0.0, h, -1.0, 1.0),
        (w, h, 1.0, 1.0),
    ];
    let line = |c: &mut Content, x0: f64, y0: f64, x1: f64, y1: f64| {
        c.move_to(x0 as f32, y0 as f32);
        c.line_to(x1 as f32, y1 as f32);
    };
    for (x, y, sx, sy) in corners {
        let ex = if sx < 0.0 { bl } else { br };
        let ey = if sy < 0.0 { bb } else { bt };
        if opts.crop_marks {
            // Along the trim lines, starting beyond the bleed.
            line(
                content,
                x + sx * (ex + OFFSET),
                y,
                x + sx * (ex + OFFSET + LEN),
                y,
            );
            line(
                content,
                x,
                y + sy * (ey + OFFSET),
                x,
                y + sy * (ey + OFFSET + LEN),
            );
        }
        if opts.bleed_marks && (ex > 0.0 || ey > 0.0) {
            // Along the bleed lines, shorter so they read apart from crop marks.
            let by = y + sy * ey;
            let bx = x + sx * ex;
            line(
                content,
                x + sx * (ex + OFFSET),
                by,
                x + sx * (ex + OFFSET + LEN * 0.6),
                by,
            );
            line(
                content,
                bx,
                y + sy * (ey + OFFSET),
                bx,
                y + sy * (ey + OFFSET + LEN * 0.6),
            );
        }
    }
    if opts.registration_marks {
        let d = OFFSET + LEN / 2.0;
        target(content, (w / 2.0) as f32, -(bb + d) as f32);
        target(content, (w / 2.0) as f32, (h + bt + d) as f32);
        target(content, -(bl + d) as f32, (h / 2.0) as f32);
        target(content, (w + br + d) as f32, (h / 2.0) as f32);
    }
    if opts.crop_marks || opts.bleed_marks || opts.registration_marks {
        content.stroke();
    }
    content.restore_state();
}
