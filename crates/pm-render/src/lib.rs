//! Page rasteriser: draws the layout display list with real glyph outlines
//! (decision E3). The same shaped runs go to the PDF writer, so what the canvas
//! shows is what prints.

use std::collections::HashMap;

use pm_layout::{GlyphRun, PageLayout};
use pm_text::font::{FontBook, FontId};
use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, Pixmap, Transform};

struct Outline(PathBuilder);

impl pm_text::font::OutlineSink for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

/// Caches glyph outlines (in font units) across frames and pages.
#[derive(Default)]
pub struct GlyphCache {
    paths: HashMap<(FontId, u16), Option<Path>>,
}

impl GlyphCache {
    fn path(&mut self, book: &FontBook, font: FontId, glyph: u16) -> Option<&Path> {
        self.paths
            .entry((font, glyph))
            .or_insert_with(|| {
                let mut o = Outline(PathBuilder::new());
                if book.get(font).outline(glyph, &mut o) {
                    o.0.finish()
                } else {
                    None
                }
            })
            .as_ref()
    }

    pub fn len(&self) -> usize {
        self.paths.len()
    }
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }
}

/// Text colour as RGBA.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ink(pub [u8; 4]);

impl Default for Ink {
    fn default() -> Self {
        // Near-black reads softer on screen than pure black.
        Ink([24, 24, 27, 255])
    }
}

/// Rasterise one page (trim area only) at `scale` pixels per point.
/// Returns `None` if the requested pixmap would be empty or absurdly large.
pub fn render_page(
    page: &PageLayout,
    book: &FontBook,
    cache: &mut GlyphCache,
    scale: f32,
    ink: Ink,
) -> Option<Pixmap> {
    let w = (page.width as f32 * scale).round() as u32;
    let h = (page.height as f32 * scale).round() as u32;
    if w == 0 || h == 0 || (w as u64) * (h as u64) > 120_000_000 {
        return None;
    }
    let mut pixmap = Pixmap::new(w, h)?;
    pixmap.fill(Color::WHITE);
    let mut paint = Paint::default();
    let [r, g, b, a] = ink.0;
    paint.set_color_rgba8(r, g, b, a);
    paint.anti_alias = true;
    for run in page.runs.iter().chain(page.folio.iter()) {
        draw_run(&mut pixmap, run, book, cache, scale, &paint);
    }
    Some(pixmap)
}

fn draw_run(
    pixmap: &mut Pixmap,
    run: &GlyphRun,
    book: &FontBook,
    cache: &mut GlyphCache,
    scale: f32,
    paint: &Paint,
) {
    let font = book.get(run.font);
    let upem = font.units_per_em as f32;
    let k = run.size as f32 * scale / upem;
    let mut x = run.x as f32 * scale;
    let y = run.y as f32 * scale;
    // Skip runs entirely outside the pixmap (cheap culling).
    let max_h = pixmap.height() as f32;
    if y + run.size as f32 * scale < 0.0 || y - run.size as f32 * scale * 1.5 > max_h {
        return;
    }
    for g in &run.shaped.glyphs {
        let gx = x + g.x_offset as f32 * k;
        let gy = y - g.y_offset as f32 * k;
        if let Some(path) = cache.path(book, run.font, g.id) {
            // Font units are y-up; flip into the pixmap's y-down space.
            let t = Transform::from_row(k, 0.0, 0.0, -k, gx, gy);
            pixmap.fill_path(path, paint, FillRule::Winding, t, None);
        }
        x += g.x_advance as f32 * k;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_layout::{layout, FlowOptions, Fonts, LayoutCache};
    use pm_model::doc::{Document, StyleSheet};
    use pm_model::page::{find_preset, PageSetup};
    use pm_model::units::Pt;
    use pm_text::font::load_bundled_serif;

    #[test]
    fn renders_ink_inside_the_text_area() {
        let mut book = FontBook::default();
        let fonts = Fonts {
            text: load_bundled_serif(&mut book).unwrap(),
        };
        let doc = Document::from_simple_markdown(
            PageSetup::for_preset(&find_preset("A6").unwrap()),
            StyleSheet::book(Pt(10.0)),
            &"Some words to draw on the page, enough to fill a few lines of text.\n\n".repeat(5),
        );
        let r = layout(
            &doc,
            &book,
            &fonts,
            &mut LayoutCache::default(),
            &FlowOptions::default(),
        );
        let mut cache = GlyphCache::default();
        let pm = render_page(&r.pages[0], &book, &mut cache, 2.0, Ink::default()).unwrap();
        assert_eq!(pm.width(), (r.pages[0].width * 2.0).round() as u32);
        let dark = pm.pixels().iter().filter(|p| p.red() < 128).count();
        assert!(dark > 1000, "expected visible text, got {dark} dark pixels");
        // Corners (in the margin) stay white.
        let px = pm.pixel(2, 2).unwrap();
        assert_eq!((px.red(), px.green(), px.blue()), (255, 255, 255));
        assert!(!cache.is_empty());
    }
}
