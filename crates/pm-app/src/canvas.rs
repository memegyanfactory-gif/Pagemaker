//! The page canvas: pasteboard, pages, guides; pan and zoom.
//!
//! Pages are rasterised by `pm-render` from the same display list the PDF uses,
//! uploaded as textures, and cached per page. Rasterising is budgeted per frame
//! and deferred while the user is actively zooming, so interaction stays smooth.

use std::collections::HashMap;
use std::time::Instant;

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, ColorImage, CornerRadius, FontId, Pos2, Rect, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Vec2,
};
use pm_layout::{LayoutResult, PageLayout};
use pm_render::{render_page, GlyphCache, Ink};
use pm_text::font::FontBook;

use crate::theme::Palette;

/// Gap between pages and spreads, in points.
const GAP: f32 = 36.0;
/// Margin of pasteboard around the pages when fitting, in screen pixels.
const FIT_PAD: f32 = 48.0;
pub const MIN_ZOOM: f32 = 0.05;
pub const MAX_ZOOM: f32 = 64.0;
/// Raster budget per frame, in milliseconds.
const RENDER_BUDGET_MS: f64 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Select,
    Text,
    Hand,
}

struct PageTexture {
    generation: u64,
    scale: f32,
    texture: TextureHandle,
}

pub struct Canvas {
    /// Screen pixels per point (100% zoom = 1 pt per logical px).
    pub zoom: f32,
    /// Canvas offset: screen position (relative to the canvas rect) of the
    /// document origin.
    pub pan: Vec2,
    pub fit_requested: bool,
    pub scroll_to_page: Option<usize>,
    pub show_guides: bool,
    pub tool: Tool,
    pub current_page: usize,
    textures: HashMap<usize, PageTexture>,
    glyphs: GlyphCache,
    last_zoom_change: Instant,
    /// Page origins in document points (top-left of each page's trim).
    placements: Vec<Pos2>,
    placements_generation: u64,
    bounds: Rect,
}

impl Default for Canvas {
    fn default() -> Self {
        Canvas {
            zoom: 1.0,
            pan: Vec2::ZERO,
            fit_requested: true,
            scroll_to_page: None,
            show_guides: true,
            tool: Tool::Select,
            current_page: 0,
            textures: HashMap::new(),
            glyphs: GlyphCache::default(),
            last_zoom_change: Instant::now(),
            placements: Vec::new(),
            placements_generation: u64::MAX,
            bounds: Rect::NOTHING,
        }
    }
}

/// Arrange pages: single pages stacked vertically, or facing spreads
/// (page 1 alone on the right, then pairs) when `facing`.
fn place_pages(layout: &LayoutResult, facing: bool) -> (Vec<Pos2>, Rect) {
    let mut out = Vec::with_capacity(layout.pages.len());
    let mut bounds = Rect::NOTHING;
    let mut y = 0.0f32;
    let mut i = 0;
    let pages = &layout.pages;
    while i < pages.len() {
        let p = &pages[i];
        let (w, h) = (p.width as f32, p.height as f32);
        if facing {
            if i == 0 {
                // First page sits to the right of the spine.
                out.push(pos2(0.0, y));
                bounds = bounds.union(Rect::from_min_size(pos2(-w, y), vec2(2.0 * w, h)));
                y += h + GAP;
                i += 1;
            } else {
                out.push(pos2(-w, y));
                let mut row_h = h;
                if let Some(q) = pages.get(i + 1) {
                    out.push(pos2(0.0, y));
                    row_h = row_h.max(q.height as f32);
                }
                bounds = bounds.union(Rect::from_min_size(pos2(-w, y), vec2(2.0 * w, row_h)));
                y += row_h + GAP;
                i += 2;
            }
        } else {
            out.push(pos2(-w / 2.0, y));
            bounds = bounds.union(Rect::from_min_size(pos2(-w / 2.0, y), vec2(w, h)));
            y += h + GAP;
            i += 1;
        }
    }
    (out, bounds)
}

impl Canvas {
    pub fn invalidate(&mut self) {
        self.placements_generation = u64::MAX;
    }

    fn to_screen(&self, origin: Pos2, p: Pos2) -> Pos2 {
        origin + self.pan + p.to_vec2() * self.zoom
    }

    fn set_zoom_around(&mut self, new_zoom: f32, anchor: Vec2) {
        let new_zoom = new_zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        // Keep the document point under `anchor` fixed.
        let doc = (anchor - self.pan) / self.zoom;
        self.zoom = new_zoom;
        self.pan = anchor - doc * self.zoom;
        self.last_zoom_change = Instant::now();
    }

    pub fn zoom_by(&mut self, factor: f32, viewport: Vec2) {
        self.set_zoom_around(self.zoom * factor, viewport / 2.0);
    }

    pub fn set_zoom_centered(&mut self, z: f32, viewport: Vec2) {
        self.set_zoom_around(z, viewport / 2.0);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        layout: &LayoutResult,
        generation: u64,
        facing: bool,
        book: &FontBook,
        pal: &Palette,
    ) {
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::ZERO, pal.canvas);

        if self.placements_generation != generation {
            let (p, b) = place_pages(layout, facing);
            self.placements = p;
            self.bounds = b;
            self.placements_generation = generation;
        }
        let origin = rect.min;
        let view = rect.size();

        // Fit / scroll requests.
        if self.fit_requested && self.bounds.is_positive() {
            let first_h = layout
                .pages
                .first()
                .map(|p| p.height as f32)
                .unwrap_or(800.0);
            let first_w = self.bounds.width();
            let z = ((view.x - 2.0 * FIT_PAD) / first_w).min((view.y - 2.0 * FIT_PAD) / first_h);
            self.zoom = z.clamp(MIN_ZOOM, MAX_ZOOM);
            let center_x = self.bounds.center().x;
            self.pan = vec2(
                view.x / 2.0 - center_x * self.zoom,
                FIT_PAD - self.bounds.min.y * self.zoom,
            );
            self.fit_requested = false;
        }
        if let Some(i) = self.scroll_to_page.take() {
            if let Some(p) = self.placements.get(i) {
                self.pan.y = FIT_PAD - p.y * self.zoom;
            }
        }

        // Input: scroll pans, Ctrl/pinch zooms at the pointer, Hand tool or
        // middle-drag or Space-drag pans.
        let (scroll, zoom_delta, hover, space, middle) = ui.input(|i| {
            (
                i.smooth_scroll_delta,
                i.zoom_delta(),
                i.pointer.hover_pos(),
                i.key_down(egui::Key::Space),
                i.pointer.middle_down(),
            )
        });
        if resp.hovered() {
            if zoom_delta != 1.0 {
                let anchor = hover.map(|h| h - origin).unwrap_or(view / 2.0);
                self.set_zoom_around(self.zoom * zoom_delta, anchor);
            } else if scroll != Vec2::ZERO {
                self.pan += scroll;
            }
        }
        let panning = self.tool == Tool::Hand || space || middle;
        if resp.dragged() && panning {
            self.pan += resp.drag_delta();
        }
        if resp.hovered() && panning {
            ui.ctx().set_cursor_icon(if resp.dragged() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
        } else if resp.hovered() && self.tool == Tool::Text {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }

        // Keep at least part of the document on screen.
        if self.bounds.is_positive() {
            let b = self.bounds;
            let min_x = view.x * 0.5 - b.max.x * self.zoom;
            let max_x = view.x * 0.5 - b.min.x * self.zoom;
            let min_y = view.y * 0.5 - b.max.y * self.zoom;
            let max_y = view.y * 0.5 - b.min.y * self.zoom;
            self.pan.x = self.pan.x.clamp(min_x.min(max_x), max_x.max(min_x));
            self.pan.y = self.pan.y.clamp(min_y.min(max_y), max_y.max(min_y));
        }

        // Rasterise visible pages within the frame budget; defer while zooming.
        let ppp = ui.ctx().pixels_per_point();
        let zooming = self.last_zoom_change.elapsed().as_millis() < 140;
        let target_scale = quantize(self.zoom * ppp);
        let started = Instant::now();
        let mut pending = false;
        let mut best_visible: Option<(usize, f32)> = None;

        for (i, page) in layout.pages.iter().enumerate() {
            let Some(pos) = self.placements.get(i).copied() else {
                break;
            };
            let page_rect = Rect::from_min_size(
                self.to_screen(origin, pos),
                vec2(page.width as f32, page.height as f32) * self.zoom,
            );
            if !page_rect.intersects(rect.expand(200.0)) {
                continue;
            }
            let visible_area = page_rect.intersect(rect).area();
            if best_visible.is_none_or(|(_, a)| visible_area > a) {
                best_visible = Some((i, visible_area));
            }

            // Shadow and paper.
            let shadow = egui::epaint::Shadow {
                offset: [0, 2],
                blur: 12,
                spread: 0,
                color: pal.page_shadow,
            };
            painter.add(shadow.as_shape(page_rect, CornerRadius::ZERO));
            painter.rect_filled(page_rect, CornerRadius::ZERO, Color32::WHITE);

            let needs = match self.textures.get(&i) {
                None => true,
                Some(t) => t.generation != generation || (!zooming && t.scale != target_scale),
            };
            let may_render = !zooming || !self.textures.contains_key(&i);
            if needs && may_render && started.elapsed().as_secs_f64() * 1000.0 < RENDER_BUDGET_MS {
                // Cap each page texture at ~24 Mpx; deeper zoom shows a softer image
                // until tiled rendering lands.
                let cap = (24e6 / (page.width * page.height)).sqrt() as f32;
                let scale = target_scale.min(cap);
                if let Some(pm) = render_page(page, book, &mut self.glyphs, scale, Ink::default()) {
                    let image = ColorImage::from_rgba_premultiplied(
                        [pm.width() as usize, pm.height() as usize],
                        pm.data(),
                    );
                    match self.textures.get_mut(&i) {
                        Some(t) => {
                            t.texture.set(image, TextureOptions::LINEAR);
                            t.generation = generation;
                            t.scale = target_scale;
                        }
                        None => {
                            let texture = ui.ctx().load_texture(
                                format!("page-{i}"),
                                image,
                                TextureOptions::LINEAR,
                            );
                            self.textures.insert(
                                i,
                                PageTexture {
                                    generation,
                                    scale: target_scale,
                                    texture,
                                },
                            );
                        }
                    }
                }
            } else if needs {
                pending = true;
            }
            if let Some(t) = self.textures.get(&i) {
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                painter.image(t.texture.id(), page_rect, uv, Color32::WHITE);
            }

            if self.show_guides {
                draw_guides(&painter, page, page_rect, self.zoom, pal);
            }
        }
        // Drop textures for pages that no longer exist.
        let n = layout.pages.len();
        self.textures.retain(|k, _| *k < n);
        if let Some((i, _)) = best_visible {
            self.current_page = i;
        }
        if pending || zooming {
            ui.ctx().request_repaint();
        }

        if layout.overset_lines > 0 {
            painter.text(
                rect.left_bottom() + vec2(16.0, -16.0),
                Align2::LEFT_BOTTOM,
                format!("{} lines overset", layout.overset_lines),
                FontId::proportional(12.0),
                pal.danger,
            );
        }
    }
}

/// Raster scales are snapped to steps of 2^(1/4) so tiny zoom changes reuse textures.
fn quantize(s: f32) -> f32 {
    let step = 0.25f32;
    let e = (s.max(0.01).log2() / step).ceil() * step;
    2f32.powf(e).min(8.0)
}

fn draw_guides(
    painter: &egui::Painter,
    page: &PageLayout,
    page_rect: Rect,
    zoom: f32,
    pal: &Palette,
) {
    let to = |x: f64, y: f64| page_rect.min + vec2(x as f32, y as f32) * zoom;
    // Column edges as hairlines (an overlay fill would tint the text beneath).
    let n = page.frames.len();
    for (k, f) in page.frames.iter().enumerate() {
        let r = Rect::from_min_max(
            to(f.rect.x, f.rect.y),
            to(f.rect.x + f.rect.w, f.rect.y + f.rect.h),
        );
        if n > 1 {
            let s = Stroke::new(1.0, pal.column_guide);
            if k > 0 {
                painter.line_segment([r.left_top(), r.left_bottom()], s);
            }
            if k + 1 < n {
                painter.line_segment([r.right_top(), r.right_bottom()], s);
            }
        }
        if f.overset {
            let c = r.right_bottom() + vec2(-6.0, -6.0);
            painter.rect_filled(
                Rect::from_center_size(c, vec2(10.0, 10.0)),
                CornerRadius::same(2),
                pal.danger,
            );
            painter.text(
                c,
                Align2::CENTER_CENTER,
                "+",
                FontId::proportional(10.0),
                Color32::WHITE,
            );
        }
    }
    // Margins.
    let m = page.margins;
    let mr = Rect::from_min_max(to(m.x, m.y), to(m.x + m.w, m.y + m.h));
    painter.rect_stroke(
        mr,
        CornerRadius::ZERO,
        Stroke::new(1.0, pal.margin_guide),
        StrokeKind::Middle,
    );
    // Bleed: drawn only on sides that have it (book pages have none at the spine).
    let [t, r, b, l] = page.bleed;
    let s = Stroke::new(1.0, pal.bleed_guide);
    let (x0, x1) = (if l > 0.0 { -l } else { 0.0 }, page.width + r);
    let (y0, y1) = (-t, page.height + b);
    let (tl, tr, bl, br) = (to(x0, y0), to(x1, y0), to(x0, y1), to(x1, y1));
    if t > 0.0 {
        painter.line_segment([tl, tr], s);
    }
    if b > 0.0 {
        painter.line_segment([bl, br], s);
    }
    if l > 0.0 {
        painter.line_segment([tl, bl], s);
    }
    if r > 0.0 {
        painter.line_segment([tr, br], s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantize_is_monotonic_and_bounded() {
        let mut last = 0.0;
        for i in 1..400 {
            let q = quantize(i as f32 * 0.02);
            assert!(q >= last);
            assert!(q >= (i as f32 * 0.02).min(8.0) - 1e-4);
            last = q;
        }
        assert_eq!(quantize(100.0), 8.0);
    }
}
