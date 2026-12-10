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
use pm_model::doc::{Asset, BlockId};
use pm_render::{render_page_with, GlyphCache, ImageCache, Ink};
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
    /// Draw a text frame (PageMaker: drag with the Text tool).
    Frame,
    Rect,
    Ellipse,
    Line,
}

impl Tool {
    pub fn draws(self) -> bool {
        matches!(self, Tool::Frame | Tool::Rect | Tool::Ellipse | Tool::Line)
    }
}

/// A page item as the canvas needs it: id, page, rect in page points, locked.
#[derive(Debug, Clone, Copy)]
pub struct ItemView {
    pub id: pm_model::items::ItemId,
    pub page: usize,
    pub rect: pm_layout::Rect,
    pub locked: bool,
}

/// What an item drag is doing.
#[derive(Debug, Clone, Copy, PartialEq)]
enum DragMode {
    Move,
    /// Resize from one of 8 handles: (-1|0|1, -1|0|1) for x and y.
    Resize(i8, i8),
}

#[derive(Debug, Clone, Copy)]
struct ItemDrag {
    id: pm_model::items::ItemId,
    page: usize,
    mode: DragMode,
    start: pm_layout::Rect,
    origin: Pos2,
}

#[derive(Debug, Clone, Copy)]
struct DrawDrag {
    page: usize,
    from: (f64, f64),
}

/// What the app wants highlighted on the canvas.
#[derive(Default)]
pub struct Overlay<'a> {
    /// Caret (true) and selection rectangles of the text being edited:
    /// (page, rect in page points).
    pub marks: Vec<(usize, pm_layout::Rect, bool)>,
    /// Manuscript suggestion marks (MAN-52): (page, text rect in page points,
    /// colour, emphasised), drawn as an underline.
    pub suggestions: Vec<(usize, pm_layout::Rect, Color32, bool)>,
    pub selected: Option<BlockId>,
    /// Blocks to review after an import (low confidence).
    pub flagged: &'a [BlockId],
    /// Block being edited in place (drawn with a stronger outline).
    pub editing: Option<BlockId>,
    pub items: Vec<ItemView>,
    pub selected_item: Option<pm_model::items::ItemId>,
}

/// Pointer events on pages, in page coordinates (points).
#[derive(Default, Debug, Clone, Copy)]
pub struct CanvasOut {
    pub clicked: Option<(usize, f64, f64)>,
    pub double_clicked: Option<(usize, f64, f64)>,
    /// A click on the pasteboard (outside every page).
    pub clicked_empty: bool,
    /// An item was clicked (selected) with the Select tool.
    pub clicked_item: Option<pm_model::items::ItemId>,
    /// An item is being moved/resized: new rect in page points; `true` when the
    /// drag ended this frame.
    pub item_rect: Option<(pm_model::items::ItemId, pm_layout::Rect, bool)>,
    /// A shape or frame was drawn with a drawing tool: (tool, page, rect).
    pub drawn: Option<(Tool, usize, pm_layout::Rect)>,
    /// The red overset marker of a text frame was clicked (UI-08).
    pub overset_clicked: Option<pm_model::items::ItemId>,
    /// A drag over text: (page, x, y, started this frame).
    pub text_drag: Option<(usize, f64, f64, bool)>,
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
    /// Preview: no guides, frames or highlights (UI-12).
    pub preview: bool,
    /// Rulers along the top and left (UI-09).
    pub show_rulers: bool,
    /// Unit shown on the rulers.
    pub unit: pm_model::units::Unit,
    /// Ruler guides in page coordinates, shared by every page.
    pub guides: Vec<Guide>,
    dragging_guide: Option<usize>,
    item_drag: Option<ItemDrag>,
    draw_drag: Option<DrawDrag>,
    /// A story waiting to be placed into the next drawn frame (loaded cursor).
    pub loaded: Option<pm_model::doc::StoryId>,
    pub current_page: usize,
    textures: HashMap<usize, PageTexture>,
    glyphs: GlyphCache,
    pub images: ImageCache,
    /// Screen position of the canvas origin in the last frame.
    pub last_origin: Pos2,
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
            preview: false,
            show_rulers: true,
            unit: pm_model::units::Unit::Mm,
            guides: Vec::new(),
            dragging_guide: None,
            item_drag: None,
            draw_drag: None,
            loaded: None,
            current_page: 0,
            textures: HashMap::new(),
            glyphs: GlyphCache::default(),
            images: ImageCache::default(),
            last_origin: Pos2::ZERO,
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

    /// Screen rectangle of a rectangle on a page (as of the last frame).
    pub fn screen_rect(&self, page: usize, r: pm_layout::Rect) -> Option<Rect> {
        let pos = *self.placements.get(page)?;
        let min = self.to_screen(self.last_origin, pos) + vec2(r.x as f32, r.y as f32) * self.zoom;
        Some(Rect::from_min_size(
            min,
            vec2(r.w as f32, r.h as f32) * self.zoom,
        ))
    }

    /// Page and page coordinates under a screen point.
    fn hit(&self, layout: &LayoutResult, origin: Pos2, p: Pos2) -> Option<(usize, f64, f64)> {
        for (i, page) in layout.pages.iter().enumerate() {
            let pos = *self.placements.get(i)?;
            let tl = self.to_screen(origin, pos);
            let r =
                Rect::from_min_size(tl, vec2(page.width as f32, page.height as f32) * self.zoom);
            if r.contains(p) {
                let d = (p - tl) / self.zoom;
                return Some((i, d.x as f64, d.y as f64));
            }
        }
        None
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
        assets: &[Asset],
        overlay: &Overlay,
        pal: &Palette,
    ) -> CanvasOut {
        let mut out = CanvasOut::default();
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
        self.last_origin = origin;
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
                if let Some(pm) = render_page_with(
                    page,
                    book,
                    &mut self.glyphs,
                    &mut self.images,
                    assets,
                    scale,
                    Ink::default(),
                ) {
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

            if self.show_guides && !self.preview {
                for g in &self.guides {
                    let s = Stroke::new(1.0, pal.accent.gamma_multiply(0.8));
                    if g.vertical {
                        let x = page_rect.min.x + g.pos as f32 * self.zoom;
                        painter
                            .line_segment([pos2(x, page_rect.min.y), pos2(x, page_rect.max.y)], s);
                    } else {
                        let y = page_rect.min.y + g.pos as f32 * self.zoom;
                        painter
                            .line_segment([pos2(page_rect.min.x, y), pos2(page_rect.max.x, y)], s);
                    }
                }
            }
            if self.show_guides && !self.preview {
                draw_guides(&painter, page, page_rect, self.zoom, pal);
            }
            // Selection, hover and review highlights.
            let to = |r: pm_layout::Rect| {
                Rect::from_min_size(
                    page_rect.min + vec2(r.x as f32, r.y as f32) * self.zoom,
                    vec2(r.w as f32, r.h as f32) * self.zoom,
                )
                .expand(3.0)
            };
            let hover_doc = hover.filter(|h| page_rect.contains(*h)).map(|h| {
                let d = (h - page_rect.min) / self.zoom;
                (d.x as f64, d.y as f64)
            });
            for a in page.blocks.iter().filter(|_| !self.preview) {
                let r = to(a.rect);
                if overlay.flagged.contains(&a.block) {
                    painter.rect_filled(
                        Rect::from_min_max(
                            r.left_top() - vec2(4.0, 0.0),
                            r.left_bottom() - vec2(1.5, 0.0),
                        ),
                        CornerRadius::same(1),
                        pal.warn,
                    );
                }
                if overlay.selected == Some(a.block) || overlay.editing == Some(a.block) {
                    painter.rect_stroke(
                        r,
                        CornerRadius::same(3),
                        Stroke::new(1.5, pal.accent),
                        StrokeKind::Outside,
                    );
                } else if self.tool != Tool::Hand
                    && !panning
                    && hover_doc.is_some_and(|(x, y)| a.rect.contains(x, y))
                {
                    painter.rect_stroke(
                        r,
                        CornerRadius::same(3),
                        Stroke::new(1.0, pal.accent.gamma_multiply(0.45)),
                        StrokeKind::Outside,
                    );
                }
            }
        }
        // Caret and text selection (UI-06).
        for (pi, r, caret) in &overlay.marks {
            let (Some(pos), Some(_)) = (self.placements.get(*pi).copied(), layout.pages.get(*pi))
            else {
                continue;
            };
            let tl = self.to_screen(origin, pos);
            let sr = Rect::from_min_size(
                tl + vec2(r.x as f32, r.y as f32) * self.zoom,
                vec2(r.w as f32, r.h as f32) * self.zoom,
            );
            if *caret {
                painter.line_segment(
                    [sr.center_top(), sr.center_bottom()],
                    Stroke::new(1.6, pal.accent),
                );
            } else {
                painter.rect_filled(sr, CornerRadius::ZERO, pal.accent.gamma_multiply(0.28));
            }
        }
        for (pi, r, color, strong) in &overlay.suggestions {
            let Some(pos) = self.placements.get(*pi).copied() else {
                continue;
            };
            let tl = self.to_screen(origin, pos);
            let sr = Rect::from_min_size(
                tl + vec2(r.x as f32, r.y as f32) * self.zoom,
                vec2(r.w as f32, r.h as f32) * self.zoom,
            );
            if !sr.intersects(rect) {
                continue;
            }
            if *strong {
                painter.rect_filled(sr, CornerRadius::ZERO, color.gamma_multiply(0.18));
            }
            let y = sr.bottom() + 1.0;
            painter.line_segment(
                [pos2(sr.left(), y), pos2(sr.right(), y)],
                Stroke::new(if *strong { 2.5 } else { 1.5 }, *color),
            );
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

        if self.show_rulers && !self.preview {
            self.rulers(ui, rect, origin, layout, pal);
        }

        if !self.preview {
            self.items_overlay(ui, &painter, &resp, origin, layout, overlay, pal, &mut out);
        }

        // Clicks select blocks (Select and Text tools); panning gestures do not.
        let item_handled = out.clicked_item.is_some()
            || out.item_rect.is_some()
            || out.drawn.is_some()
            || out.overset_clicked.is_some()
            || self.item_drag.is_some()
            || self.draw_drag.is_some();
        if !panning && self.tool != Tool::Hand && !self.tool.draws() && !item_handled {
            if let Some(p) = resp.interact_pointer_pos() {
                if resp.drag_started() || (resp.dragged() && !resp.clicked()) {
                    // A drag starts where the button went down, not where the
                    // pointer is once it has moved far enough to count as a drag.
                    let at = if resp.drag_started() {
                        ui.input(|i| i.pointer.press_origin()).unwrap_or(p)
                    } else {
                        p
                    };
                    out.text_drag = self
                        .hit(layout, origin, at)
                        .map(|(pg, x, y)| (pg, x, y, resp.drag_started()));
                }
                if out.text_drag.is_some() {
                } else if resp.double_clicked() {
                    out.double_clicked = self.hit(layout, origin, p);
                } else if resp.clicked() {
                    out.clicked = self.hit(layout, origin, p);
                    out.clicked_empty = out.clicked.is_none();
                }
            }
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
        out
    }
}

const HANDLE: f32 = 7.0;

impl Canvas {
    fn page_tl(&self, origin: Pos2, page: usize) -> Option<Pos2> {
        self.placements
            .get(page)
            .map(|p| self.to_screen(origin, *p))
    }

    fn item_screen(&self, origin: Pos2, page: usize, r: pm_layout::Rect) -> Option<Rect> {
        let tl = self.page_tl(origin, page)?;
        Some(Rect::from_min_size(
            tl + vec2(r.x as f32, r.y as f32) * self.zoom,
            vec2(r.w as f32, r.h as f32) * self.zoom,
        ))
    }

    /// Page items: selection handles, thread markers, move/resize drags and
    /// drawing new frames and shapes (UI-04, UI-05, UI-07, UI-08).
    #[allow(clippy::too_many_arguments)]
    fn items_overlay(
        &mut self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        resp: &egui::Response,
        origin: Pos2,
        layout: &LayoutResult,
        overlay: &Overlay,
        pal: &Palette,
        out: &mut CanvasOut,
    ) {
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let (pressed, down, released) = ui.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
            )
        });
        let over_canvas = resp.hovered() || resp.dragged() || resp.drag_stopped();

        // Thread markers on manual text frames (UI-07).
        let mut overset_marks: Vec<(Rect, pm_model::items::ItemId)> = Vec::new();
        for (pi, page) in layout.pages.iter().enumerate() {
            for f in page.frames.iter().filter(|f| f.item.is_some()) {
                let Some(r) = self.item_screen(origin, pi, f.rect) else {
                    continue;
                };
                if self.show_guides {
                    painter.rect_stroke(
                        r,
                        CornerRadius::ZERO,
                        Stroke::new(1.0, pal.column_guide.gamma_multiply(0.6)),
                        StrokeKind::Middle,
                    );
                }
                let mark = |c: Pos2, kind: u8| {
                    let b = Rect::from_center_size(c, vec2(10.0, 8.0));
                    let fill = match kind {
                        2 => pal.danger,
                        _ => Color32::WHITE,
                    };
                    painter.rect_filled(b, CornerRadius::same(2), fill);
                    painter.rect_stroke(
                        b,
                        CornerRadius::same(2),
                        Stroke::new(
                            1.0,
                            if kind == 2 {
                                pal.danger
                            } else {
                                pal.column_guide
                            },
                        ),
                        StrokeKind::Inside,
                    );
                    if kind >= 1 {
                        let col = if kind == 2 {
                            Color32::WHITE
                        } else {
                            pal.column_guide
                        };
                        painter.line_segment(
                            [b.center() - vec2(3.0, 0.0), b.center() + vec2(3.0, 0.0)],
                            Stroke::new(1.2, col),
                        );
                        painter.line_segment(
                            [b.center() - vec2(0.0, 2.5), b.center() + vec2(0.0, 2.5)],
                            Stroke::new(1.2, col),
                        );
                    }
                    b
                };
                // Top: "+" when text continues from an earlier frame.
                mark(r.center_top(), u8::from(f.thread_index > 0));
                // Bottom: "+" continues, red "+" overset, empty = end of story.
                let kind = if f.overset { 2 } else { u8::from(!f.is_last) };
                let b = mark(r.center_bottom(), kind);
                if f.overset {
                    if let Some(id) = f.item {
                        overset_marks.push((b.expand(3.0), id));
                    }
                }
            }
        }

        // Selection frame and handles.
        let sel = overlay
            .selected_item
            .and_then(|id| overlay.items.iter().find(|i| i.id == id))
            .copied();
        let mut handle_rects: Vec<(Rect, i8, i8)> = Vec::new();
        if let Some(it) = sel {
            let shown = match self.item_drag {
                Some(d) if d.id == it.id => None,
                _ => Some(it.rect),
            };
            if let Some(r) = shown.and_then(|r| self.item_screen(origin, it.page, r)) {
                painter.rect_stroke(
                    r,
                    CornerRadius::ZERO,
                    Stroke::new(1.5, pal.accent),
                    StrokeKind::Outside,
                );
                if !it.locked {
                    for (hx, hy) in [
                        (-1, -1),
                        (0, -1),
                        (1, -1),
                        (1, 0),
                        (1, 1),
                        (0, 1),
                        (-1, 1),
                        (-1, 0),
                    ] {
                        let c = pos2(
                            r.center().x + hx as f32 * r.width() / 2.0,
                            r.center().y + hy as f32 * r.height() / 2.0,
                        );
                        let h = Rect::from_center_size(c, vec2(HANDLE, HANDLE));
                        painter.rect_filled(h, CornerRadius::same(1), Color32::WHITE);
                        painter.rect_stroke(
                            h,
                            CornerRadius::same(1),
                            Stroke::new(1.0, pal.accent),
                            StrokeKind::Inside,
                        );
                        handle_rects.push((h.expand(3.0), hx, hy));
                    }
                }
            }
        }

        // Start of a press.
        if pressed && over_canvas && self.dragging_guide.is_none() {
            if let Some(p) = pointer {
                if let Some((_, id)) = overset_marks.iter().find(|(b, _)| b.contains(p)) {
                    out.overset_clicked = Some(*id);
                    return;
                }
                if self.tool.draws() {
                    if let Some((page, x, y)) = self.hit_pages(layout, origin, p) {
                        self.draw_drag = Some(DrawDrag { page, from: (x, y) });
                    }
                } else if self.tool == Tool::Select {
                    if let (Some(it), Some((_, hx, hy))) =
                        (sel, handle_rects.iter().find(|(h, _, _)| h.contains(p)))
                    {
                        self.item_drag = Some(ItemDrag {
                            id: it.id,
                            page: it.page,
                            mode: DragMode::Resize(*hx, *hy),
                            start: it.rect,
                            origin: p,
                        });
                    } else if let Some(it) = overlay.items.iter().rev().find(|it| {
                        self.item_screen(origin, it.page, it.rect)
                            .is_some_and(|r| r.expand(2.0).contains(p))
                    }) {
                        out.clicked_item = Some(it.id);
                        if !it.locked {
                            self.item_drag = Some(ItemDrag {
                                id: it.id,
                                page: it.page,
                                mode: DragMode::Move,
                                start: it.rect,
                                origin: p,
                            });
                        }
                    }
                }
            }
        }

        // Ongoing item drag.
        if let Some(d) = self.item_drag {
            if let Some(p) = pointer {
                let dx = ((p.x - d.origin.x) / self.zoom) as f64;
                let dy = ((p.y - d.origin.y) / self.zoom) as f64;
                let mut r = d.start;
                match d.mode {
                    DragMode::Move => {
                        r.x += dx;
                        r.y += dy;
                    }
                    DragMode::Resize(hx, hy) => {
                        if hx < 0 {
                            r.x += dx;
                            r.w -= dx;
                        } else if hx > 0 {
                            r.w += dx;
                        }
                        if hy < 0 {
                            r.y += dy;
                            r.h -= dy;
                        } else if hy > 0 {
                            r.h += dy;
                        }
                        if r.w < 4.0 {
                            r.w = 4.0;
                        }
                        if r.h < 4.0 {
                            r.h = 4.0;
                        }
                    }
                }
                // Snap edges to ruler guides within 4 screen px.
                let tol = (4.0 / self.zoom) as f64;
                for g in &self.guides {
                    if g.vertical {
                        if (r.x - g.pos).abs() < tol && d.mode == DragMode::Move {
                            r.x = g.pos;
                        } else if (r.right() - g.pos).abs() < tol && d.mode == DragMode::Move {
                            r.x = g.pos - r.w;
                        }
                    } else if (r.y - g.pos).abs() < tol && d.mode == DragMode::Move {
                        r.y = g.pos;
                    } else if (r.bottom() - g.pos).abs() < tol && d.mode == DragMode::Move {
                        r.y = g.pos - r.h;
                    }
                }
                if let Some(sr) = self.item_screen(origin, d.page, r) {
                    painter.rect_stroke(
                        sr,
                        CornerRadius::ZERO,
                        Stroke::new(1.5, pal.accent),
                        StrokeKind::Outside,
                    );
                }
                let moved = (p - d.origin).length() > 2.0;
                if moved || !down {
                    out.item_rect = Some((d.id, r, !down));
                }
            }
            if !down || released {
                self.item_drag = None;
            }
            ui.ctx().request_repaint();
        }

        // Ongoing draw.
        if let Some(d) = self.draw_drag {
            if let (Some(p), Some(tl)) = (pointer, self.page_tl(origin, d.page)) {
                let (x0, y0) = d.from;
                let q = (p - tl) / self.zoom;
                let (x1, y1) = (q.x as f64, q.y as f64);
                let mut r = pm_layout::Rect {
                    x: x0.min(x1),
                    y: y0.min(y1),
                    w: (x1 - x0).abs(),
                    h: (y1 - y0).abs(),
                };
                let sr = Rect::from_min_size(
                    tl + vec2(r.x as f32, r.y as f32) * self.zoom,
                    vec2(r.w as f32, r.h as f32) * self.zoom,
                );
                painter.rect_stroke(
                    sr,
                    CornerRadius::ZERO,
                    Stroke::new(1.0, pal.accent),
                    StrokeKind::Middle,
                );
                if !down {
                    if r.w < 6.0 && r.h < 6.0 {
                        // A click: default-sized item at the point.
                        let (w, h) = if self.tool == Tool::Frame {
                            (200.0, 120.0)
                        } else {
                            (100.0, 80.0)
                        };
                        r = pm_layout::Rect { x: x0, y: y0, w, h };
                    }
                    out.drawn = Some((self.tool, d.page, r));
                    self.draw_drag = None;
                }
            } else if !down {
                self.draw_drag = None;
            }
            ui.ctx().request_repaint();
        }
        if over_canvas && self.tool.draws() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if self.loaded.is_some() && over_canvas {
            if let Some(p) = pointer {
                painter.text(
                    p + vec2(12.0, 12.0),
                    Align2::LEFT_TOP,
                    "Click or drag to place text",
                    FontId::proportional(11.0),
                    pal.accent,
                );
            }
        }
    }

    /// Page and page coordinates under a screen point.
    fn hit_pages(&self, layout: &LayoutResult, origin: Pos2, p: Pos2) -> Option<(usize, f64, f64)> {
        self.hit(layout, origin, p)
    }
}

/// A ruler guide (UI-09): a vertical or horizontal line at `pos` points from
/// the page's top-left trim corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Guide {
    pub vertical: bool,
    pub pos: f64,
}

const RULER: f32 = 18.0;

impl Canvas {
    /// Rulers along the top and left edges, measured from the top-left corner of
    /// the page in view; drag from a ruler to create a guide, drag a guide back
    /// onto a ruler to remove it.
    fn rulers(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        origin: Pos2,
        layout: &LayoutResult,
        pal: &Palette,
    ) {
        let Some(page_pos) = self.placements.get(self.current_page).copied() else {
            return;
        };
        let page_tl = self.to_screen(origin, page_pos);
        let painter = ui.painter_at(rect);
        let top = Rect::from_min_size(rect.min, vec2(rect.width(), RULER));
        let left = Rect::from_min_size(rect.min, vec2(RULER, rect.height()));
        for r in [top, left] {
            painter.rect_filled(r, CornerRadius::ZERO, pal.panel);
        }
        painter.line_segment(
            [top.left_bottom(), top.right_bottom()],
            Stroke::new(1.0, pal.border),
        );
        painter.line_segment(
            [left.right_top(), left.right_bottom()],
            Stroke::new(1.0, pal.border),
        );
        // Tick spacing: a "nice" step in the ruler unit, at least ~60 px apart.
        let unit = self.unit;
        let unit_pt = unit.to_pt(1.0).0 as f32;
        let px_per_unit = unit_pt * self.zoom;
        let mut step = 1.0f32;
        for s in [
            0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 25.0, 50.0, 100.0, 200.0, 500.0, 1000.0,
        ] {
            step = s;
            if s * px_per_unit >= 60.0 {
                break;
            }
        }
        let minor = step / 5.0;
        let font = FontId::proportional(9.0);
        let text = pal.muted;
        let tick = Stroke::new(1.0, pal.faint);
        // Horizontal ruler.
        let start = ((top.min.x + RULER - page_tl.x) / px_per_unit / minor).floor() as i64;
        let end = ((top.max.x - page_tl.x) / px_per_unit / minor).ceil() as i64;
        for k in start..=end {
            let v = k as f32 * minor;
            let x = page_tl.x + v * px_per_unit;
            if x < top.min.x + RULER {
                continue;
            }
            let major = k % 5 == 0;
            let h = if major { RULER * 0.6 } else { RULER * 0.25 };
            painter.line_segment([pos2(x, top.max.y - h), pos2(x, top.max.y)], tick);
            if major {
                painter.text(
                    pos2(x + 2.0, top.min.y + 1.0),
                    Align2::LEFT_TOP,
                    trim_num(v),
                    font.clone(),
                    text,
                );
            }
        }
        // Vertical ruler.
        let start = ((left.min.y + RULER - page_tl.y) / px_per_unit / minor).floor() as i64;
        let end = ((left.max.y - page_tl.y) / px_per_unit / minor).ceil() as i64;
        for k in start..=end {
            let v = k as f32 * minor;
            let y = page_tl.y + v * px_per_unit;
            if y < left.min.y + RULER {
                continue;
            }
            let major = k % 5 == 0;
            let w = if major { RULER * 0.6 } else { RULER * 0.25 };
            painter.line_segment([pos2(left.max.x - w, y), pos2(left.max.x, y)], tick);
            if major {
                painter.text(
                    pos2(left.min.x + 2.0, y + 2.0),
                    Align2::LEFT_TOP,
                    trim_num(v),
                    font.clone(),
                    text,
                );
            }
        }
        painter.rect_filled(
            Rect::from_min_size(rect.min, vec2(RULER, RULER)),
            CornerRadius::ZERO,
            pal.panel,
        );
        painter.text(
            rect.min + vec2(RULER / 2.0, RULER / 2.0),
            Align2::CENTER_CENTER,
            unit.to_string(),
            FontId::proportional(8.0),
            text,
        );

        // Guides: create by dragging out of a ruler.
        let doc_at = |p: Pos2| ((p.x - page_tl.x) / self.zoom, (p.y - page_tl.y) / self.zoom);
        for (r, vertical) in [(top, false), (left, true)] {
            let id = ui.scope_id().with(("ruler", vertical));
            let resp = ui.interact(r, id, Sense::drag());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(if vertical {
                    egui::CursorIcon::ResizeHorizontal
                } else {
                    egui::CursorIcon::ResizeVertical
                });
            }
            if resp.drag_started() {
                self.guides.push(Guide { vertical, pos: 0.0 });
                self.dragging_guide = Some(self.guides.len() - 1);
            }
        }
        if let Some(i) = self.dragging_guide {
            let (down, pos) =
                ui.input(|inp| (inp.pointer.primary_down(), inp.pointer.interact_pos()));
            if let (Some(p), Some(g)) = (pos, self.guides.get_mut(i)) {
                let (x, y) = doc_at(p);
                g.pos = if g.vertical { x as f64 } else { y as f64 };
                let s = Stroke::new(1.0, pal.accent);
                if g.vertical {
                    painter.line_segment([pos2(p.x, rect.min.y), pos2(p.x, rect.max.y)], s);
                } else {
                    painter.line_segment([pos2(rect.min.x, p.y), pos2(rect.max.x, p.y)], s);
                }
                if !down {
                    // Dropped back on a ruler: delete it.
                    if top.contains(p) || left.contains(p) {
                        self.guides.remove(i);
                    }
                    self.dragging_guide = None;
                }
            } else if !down {
                self.dragging_guide = None;
            }
        }
        let _ = layout;
    }
}

fn trim_num(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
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
