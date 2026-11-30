//! Page rasteriser: draws the layout display list with real glyph outlines
//! (decision E3). The same shaped runs go to the PDF writer, so what the canvas
//! shows is what prints.

use std::collections::HashMap;

use pm_layout::{GlyphRun, PageLayout, ShapeBox, ShapeKind};
use pm_model::doc::{Asset, AssetId};
use pm_text::font::{FontBook, FontId};
use tiny_skia::{
    Color, FillRule, FilterQuality, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Rect, Transform,
};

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

/// Decoded images, downscaled for the screen (at most 2048 px on the long side).
#[derive(Default)]
pub struct ImageCache {
    images: HashMap<AssetId, Option<Pixmap>>,
}

/// Longest side of a decoded screen image.
const MAX_SCREEN_IMAGE: u32 = 2048;

impl ImageCache {
    pub fn get(&mut self, asset: &Asset) -> Option<&Pixmap> {
        self.images
            .entry(asset.id)
            .or_insert_with(|| decode(&asset.bytes))
            .as_ref()
    }

    /// Forget decoded images (after an asset is replaced).
    pub fn clear(&mut self) {
        self.images.clear();
    }
}

/// Decode PNG/JPEG/GIF/WebP/TIFF/BMP bytes into a premultiplied pixmap.
pub fn decode(bytes: &[u8]) -> Option<Pixmap> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width().max(img.height()) > MAX_SCREEN_IMAGE {
        img.resize(
            MAX_SCREEN_IMAGE,
            MAX_SCREEN_IMAGE,
            image::imageops::FilterType::Triangle,
        )
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut data = rgba.into_raw();
    for px in data.as_chunks_mut::<4>().0 {
        let a = px[3] as u16;
        if a < 255 {
            for c in &mut px[..3] {
                *c = ((*c as u16 * a + 127) / 255) as u8;
            }
        }
    }
    Pixmap::from_vec(data, tiny_skia::IntSize::from_wh(w, h)?)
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
    render_page_with(
        page,
        book,
        cache,
        &mut ImageCache::default(),
        &[],
        scale,
        ink,
    )
}

/// [`render_page`] with images: `assets` are the document's assets.
pub fn render_page_with(
    page: &PageLayout,
    book: &FontBook,
    cache: &mut GlyphCache,
    images: &mut ImageCache,
    assets: &[Asset],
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
    for sh in &page.shapes {
        draw_shape(&mut pixmap, sh, scale);
    }
    for r in &page.rects {
        let mut p = Paint::default();
        p.set_color_rgba8(r.color[0], r.color[1], r.color[2], 255);
        p.anti_alias = true;
        // Hairlines stay at least one device pixel tall so they never vanish.
        let h = (r.rect.h as f32 * scale).max(1.0);
        if let Some(rect) = Rect::from_xywh(
            r.rect.x as f32 * scale,
            r.rect.y as f32 * scale,
            r.rect.w as f32 * scale,
            h,
        ) {
            pixmap.fill_rect(rect, &p, Transform::identity(), None);
        }
    }
    for im in &page.images {
        let Some(img) = assets
            .iter()
            .find(|a| a.id == im.asset)
            .and_then(|a| images.get(a))
        else {
            continue;
        };
        let sx = im.rect.w as f32 * scale / img.width() as f32;
        let sy = im.rect.h as f32 * scale / img.height() as f32;
        let t = Transform::from_row(
            sx,
            0.0,
            0.0,
            sy,
            im.rect.x as f32 * scale,
            im.rect.y as f32 * scale,
        );
        let clip = {
            let c = im.clip;
            let full = c.x <= im.rect.x + 0.01
                && c.y <= im.rect.y + 0.01
                && c.right() >= im.rect.right() - 0.01
                && c.bottom() >= im.rect.bottom() - 0.01;
            if full {
                None
            } else {
                let mut m = tiny_skia::Mask::new(pixmap.width(), pixmap.height());
                if let (Some(m), Some(r)) = (
                    m.as_mut(),
                    Rect::from_xywh(
                        c.x as f32 * scale,
                        c.y as f32 * scale,
                        c.w as f32 * scale,
                        c.h as f32 * scale,
                    ),
                ) {
                    m.fill_path(
                        &PathBuilder::from_rect(r),
                        FillRule::Winding,
                        true,
                        Transform::identity(),
                    );
                }
                m
            }
        };
        let quality = if sx < 1.0 {
            FilterQuality::Bicubic
        } else {
            FilterQuality::Bilinear
        };
        pixmap.draw_pixmap(
            0,
            0,
            img.as_ref(),
            &PixmapPaint {
                quality,
                ..PixmapPaint::default()
            },
            t,
            clip.as_ref(),
        );
    }
    let default_text = [0x1a, 0x1a, 0x1a];
    for run in page.runs.iter().chain(page.folio.iter()) {
        if run.color == default_text {
            draw_run(&mut pixmap, run, book, cache, scale, &paint);
        } else {
            let mut p = paint.clone();
            p.set_color_rgba8(run.color[0], run.color[1], run.color[2], 255);
            draw_run(&mut pixmap, run, book, cache, scale, &p);
        }
    }
    Some(pixmap)
}

/// Fill and stroke a page-item shape.
fn draw_shape(pixmap: &mut Pixmap, sh: &ShapeBox, scale: f32) {
    let r = sh.rect;
    let (x, y, w, h) = (
        r.x as f32 * scale,
        r.y as f32 * scale,
        (r.w as f32 * scale).max(0.5),
        (r.h as f32 * scale).max(0.5),
    );
    let path = match sh.kind {
        ShapeKind::Rect { radius } => {
            let rad = (radius as f32 * scale).min(w / 2.0).min(h / 2.0);
            if rad > 0.0 {
                rounded_rect(x, y, w, h, rad)
            } else {
                Rect::from_xywh(x, y, w, h).map(PathBuilder::from_rect)
            }
        }
        ShapeKind::Ellipse => Rect::from_xywh(x, y, w, h).and_then(PathBuilder::from_oval),
        ShapeKind::Line { rising } => {
            let mut pb = PathBuilder::new();
            if rising {
                pb.move_to(x, y + h);
                pb.line_to(x + w, y);
            } else {
                pb.move_to(x, y);
                pb.line_to(x + w, y + h);
            }
            pb.finish()
        }
    };
    let Some(path) = path else {
        return;
    };
    if let Some(c) = sh.fill {
        if !matches!(sh.kind, ShapeKind::Line { .. }) {
            let mut p = Paint::default();
            p.set_color_rgba8(c[0], c[1], c[2], 255);
            p.anti_alias = true;
            pixmap.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
        }
    }
    if let Some((c, width)) = sh.stroke {
        let mut p = Paint::default();
        p.set_color_rgba8(c[0], c[1], c[2], 255);
        p.anti_alias = true;
        let stroke = tiny_skia::Stroke {
            width: (width as f32 * scale).max(1.0),
            ..Default::default()
        };
        pixmap.stroke_path(&path, &p, &stroke, Transform::identity(), None);
    }
}

fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    // Cubic approximation of quarter circles.
    let k = r * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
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
    use pm_layout::{layout, FlowOptions, LayoutCache};
    use pm_model::doc::{Document, StyleSheet};
    use pm_model::page::{find_preset, PageSetup};
    use pm_model::units::Pt;
    use pm_text::font::load_bundled;

    #[test]
    fn renders_ink_inside_the_text_area() {
        let mut book = FontBook::default();
        let fonts = load_bundled(&mut book).unwrap();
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
