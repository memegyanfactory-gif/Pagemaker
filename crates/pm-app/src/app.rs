//! Application state and chrome: top bar, pages panel, inspector.

use std::path::PathBuf;
use std::time::Instant;

use eframe::egui::{
    self, vec2, Align, Align2, Color32, CornerRadius, DragValue, Frame, Layout, Margin, RichText,
    Sense, Stroke, StrokeKind, Ui, Vec2,
};
use pm_layout::{layout, FlowOptions, Fonts, LayoutCache, LayoutResult};
use pm_model::doc::{Document, StyleSheet};
use pm_model::page::{builtin_presets, Insets, Orientation, PageSetup, PageSize, Preset};
use pm_model::units::{Pt, Unit};
use pm_text::font::{load_bundled_serif, FontBook};

use crate::canvas::{Canvas, Tool};
use crate::theme::{self, Palette};

const SAMPLE: &str = include_str!("../../../assets/samples/welcome.md");

pub struct App {
    book: FontBook,
    fonts: Fonts,
    doc: Document,
    source: String,
    title: String,
    cache: LayoutCache,
    layout: LayoutResult,
    generation: u64,
    layout_ms: f64,
    presets: Vec<Preset>,
    preset: Option<usize>,
    unit: Unit,
    body_size: f64,
    canvas: Canvas,
    dark: bool,
    status: Option<(String, Instant)>,
    /// Set after the first frame has asked the OS to show and focus the window.
    shown: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> App {
        theme::install_fonts(&cc.egui_ctx);
        let dark = cc.egui_ctx.global_style().visuals.dark_mode;
        theme::apply(
            &cc.egui_ctx,
            if dark { &theme::DARK } else { &theme::LIGHT },
            dark,
        );

        let mut book = FontBook::default();
        let fonts = Fonts {
            text: load_bundled_serif(&mut book).expect("bundled fonts"),
        };
        let presets = builtin_presets();
        let preset = presets.iter().position(|p| p.name == "A5");
        let mut setup = PageSetup::for_preset(&presets[preset.unwrap_or(0)]);
        setup.facing_pages = true;
        setup.margins = Insets {
            top: Pt::from_mm(18.0),
            bottom: Pt::from_mm(20.0),
            left: Pt::from_mm(20.0),
            right: Pt::from_mm(15.0),
        };
        let body_size = 10.5;
        let doc = Document::from_simple_markdown(setup, StyleSheet::book(Pt(body_size)), SAMPLE);
        let mut app = App {
            book,
            fonts,
            doc,
            source: SAMPLE.to_string(),
            title: "The Art of the Page".into(),
            cache: LayoutCache::default(),
            layout: LayoutResult::default(),
            generation: 0,
            layout_ms: 0.0,
            presets,
            preset,
            unit: Unit::Mm,
            body_size,
            canvas: Canvas::default(),
            dark,
            status: None,
            shown: false,
        };
        app.relayout();
        app
    }

    fn palette(&self) -> &'static Palette {
        if self.dark {
            &theme::DARK
        } else {
            &theme::LIGHT
        }
    }

    fn relayout(&mut self) {
        let t = Instant::now();
        self.layout = layout(
            &self.doc,
            &self.book,
            &self.fonts,
            &mut self.cache,
            &FlowOptions::default(),
        );
        self.layout_ms = t.elapsed().as_secs_f64() * 1000.0;
        self.generation += 1;
        self.canvas.invalidate();
        self.canvas.current_page = self
            .canvas
            .current_page
            .min(self.layout.pages.len().saturating_sub(1));
    }

    fn rebuild_document(&mut self) {
        let setup = self.doc.setup.clone();
        self.doc = Document::from_simple_markdown(
            setup,
            StyleSheet::book(Pt(self.body_size)),
            &self.source,
        );
        self.relayout();
    }

    fn notify(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), Instant::now()));
    }

    fn import(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Text", &["md", "markdown", "txt"])
            .pick_file()
        else {
            return;
        };
        match std::fs::read(&path) {
            Ok(bytes) => {
                self.source = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
                self.title = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.rebuild_document();
                self.canvas.fit_requested = true;
                self.notify(format!("Imported {}", path.display()));
            }
            Err(e) => self.notify(format!("Could not open file: {e}")),
        }
    }

    fn export_pdf(&mut self) {
        let name = format!(
            "{}.pdf",
            if self.title.is_empty() {
                "Untitled"
            } else {
                &self.title
            }
        );
        let Some(path): Option<PathBuf> = rfd::FileDialog::new()
            .add_filter("PDF", &["pdf"])
            .set_file_name(name)
            .save_file()
        else {
            return;
        };
        let bytes = pm_pdf::export(
            &self.layout,
            &self.book,
            &pm_pdf::PdfOptions {
                title: self.title.clone(),
                include_bleed: true,
            },
        );
        match std::fs::write(&path, bytes) {
            Ok(()) => self.notify(format!("Exported {} pages", self.layout.pages.len())),
            Err(e) => self.notify(format!("Export failed: {e}")),
        }
    }

    fn set_size(&mut self, size: PageSize) {
        self.doc.setup.size = size;
        self.relayout();
        self.canvas.fit_requested = true;
    }

    // ---- chrome -------------------------------------------------------------

    fn top_bar(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
        ui.horizontal_centered(|ui| {
            // Logo mark.
            let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
            ui.painter().rect_filled(r, CornerRadius::same(6), pal.text);
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                "P",
                theme::medium(12.0),
                pal.panel,
            );
            ui.add_space(6.0);
            ui.label(RichText::new(&self.title).font(theme::medium(12.5)));
            ui.label(RichText::new("—  Draft").color(pal.muted));

            // Tools, centred.
            let tools_w = 3.0 * 32.0 + 2.0 * 2.0;
            let center = ui.max_rect().center().x;
            let gap = (center - tools_w / 2.0 - ui.cursor().min.x).max(8.0);
            ui.add_space(gap);
            ui.spacing_mut().item_spacing.x = 2.0;
            for (tool, icon, tip) in [
                (Tool::Select, Icon::Pointer, "Select  V"),
                (Tool::Text, Icon::Text, "Text  T"),
                (Tool::Hand, Icon::Hand, "Hand  H  (or hold Space)"),
            ] {
                if icon_button(ui, icon, self.canvas.tool == tool, &pal)
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.canvas.tool = tool;
                }
            }
            ui.spacing_mut().item_spacing.x = 8.0;

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary_button(ui, "Export PDF", &pal).clicked() {
                    self.export_pdf();
                }
                ui.add_space(4.0);
                let zoom_label = format!("{:.0}%", self.canvas.zoom * 100.0);
                egui::containers::menu::MenuButton::new(RichText::new(zoom_label).color(pal.text))
                    .ui(ui, |ui| {
                        ui.set_min_width(160.0);
                        let view = ui.ctx().content_rect().size();
                        if ui.button("Zoom to fit        Ctrl 0").clicked() {
                            self.canvas.fit_requested = true;
                        }
                        if ui.button("100%                  Ctrl 1").clicked() {
                            self.canvas.set_zoom_centered(1.0, view);
                        }
                        if ui.button("Zoom in              Ctrl +").clicked() {
                            self.canvas.zoom_by(1.25, view);
                        }
                        if ui.button("Zoom out            Ctrl −").clicked() {
                            self.canvas.zoom_by(0.8, view);
                        }
                        ui.separator();
                        ui.checkbox(&mut self.canvas.show_guides, "Show guides");
                        let mut dark = self.dark;
                        if ui.checkbox(&mut dark, "Dark interface").changed() {
                            self.dark = dark;
                            theme::apply(ui.ctx(), self.palette(), dark);
                        }
                    });
            });
        });
    }

    fn pages_panel(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
        ui.add_space(12.0);
        section_title(ui, "Document", &pal);
        ui.add_space(2.0);
        if subtle_button(ui, "Import text…", &pal)
            .on_hover_text("Markdown or plain text (.md, .txt)")
            .clicked()
        {
            self.import();
        }
        if subtle_button(ui, "Load sample", &pal).clicked() {
            self.source = SAMPLE.to_string();
            self.title = "The Art of the Page".into();
            self.rebuild_document();
            self.canvas.fit_requested = true;
        }
        ui.add_space(14.0);
        divider(ui, &pal);
        ui.add_space(10.0);
        section_title(ui, &format!("Pages  ·  {}", self.layout.pages.len()), &pal);
        ui.add_space(4.0);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let w = ui.available_width();
                let facing = self.doc.setup.facing_pages;
                let pages = &self.layout.pages;
                let thumb_h = 64.0;
                let mut i = 0;
                while i < pages.len() {
                    // One row per spread (facing) or per page.
                    let row: Vec<usize> = if facing && i > 0 {
                        (i..(i + 2).min(pages.len())).collect()
                    } else {
                        vec![i]
                    };
                    let (row_rect, resp) =
                        ui.allocate_exact_size(vec2(w, thumb_h + 22.0), Sense::click());
                    let selected = row.contains(&self.canvas.current_page);
                    if selected {
                        ui.painter().rect_filled(
                            row_rect.shrink2(vec2(4.0, 1.0)),
                            CornerRadius::same(6),
                            pal.accent_soft,
                        );
                    } else if resp.hovered() {
                        ui.painter().rect_filled(
                            row_rect.shrink2(vec2(4.0, 1.0)),
                            CornerRadius::same(6),
                            pal.hover,
                        );
                    }
                    let p0 = &pages[row[0]];
                    let scale = thumb_h / p0.height as f32;
                    let pw = p0.width as f32 * scale;
                    let total = pw * if facing { 2.0 } else { 1.0 };
                    let mut x = row_rect.center().x - total / 2.0;
                    if facing && i == 0 {
                        x += pw;
                    }
                    for &pi in &row {
                        let r = egui::Rect::from_min_size(
                            egui::pos2(x, row_rect.min.y + 6.0),
                            vec2(pw, thumb_h),
                        );
                        ui.painter()
                            .rect_filled(r, CornerRadius::same(1), Color32::WHITE);
                        ui.painter().rect_stroke(
                            r,
                            CornerRadius::same(1),
                            Stroke::new(1.0, pal.border),
                            StrokeKind::Inside,
                        );
                        // Suggest text lines.
                        let p = &pages[pi];
                        for f in &p.frames {
                            let fr = egui::Rect::from_min_size(
                                r.min + vec2(f.rect.x as f32, f.rect.y as f32) * scale,
                                vec2(f.rect.w as f32, f.rect.h as f32) * scale,
                            );
                            let lines = p
                                .runs
                                .iter()
                                .filter(|g| {
                                    (g.x as f32) >= f.rect.x as f32
                                        && (g.x as f32) < (f.rect.x + f.rect.w) as f32
                                })
                                .map(|g| g.y as i64)
                                .collect::<std::collections::BTreeSet<_>>();
                            for y in lines.iter().step_by(2) {
                                let yy = r.min.y + *y as f32 * scale;
                                ui.painter().line_segment(
                                    [egui::pos2(fr.min.x, yy), egui::pos2(fr.max.x, yy)],
                                    Stroke::new(0.6, pal.faint.gamma_multiply(0.7)),
                                );
                            }
                        }
                        x += pw;
                    }
                    let label = if row.len() == 2 {
                        format!("{}–{}", row[0] + 1, row[1] + 1)
                    } else {
                        format!("{}", row[0] + 1)
                    };
                    ui.painter().text(
                        egui::pos2(row_rect.center().x, row_rect.max.y - 7.0),
                        Align2::CENTER_CENTER,
                        label,
                        egui::FontId::proportional(10.5),
                        if selected { pal.accent } else { pal.muted },
                    );
                    if resp.clicked() {
                        self.canvas.scroll_to_page = Some(row[0]);
                        self.canvas.current_page = row[0];
                    }
                    i += row.len();
                }
            });
    }

    fn inspector(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
        let mut changed = false;
        ui.add_space(12.0);

        // ---- Page size
        section_title(ui, "Page", &pal);
        ui.add_space(2.0);
        let current = self
            .preset
            .and_then(|i| self.presets.get(i))
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "Custom".into());
        let mut pick: Option<usize> = None;
        egui::ComboBox::from_id_salt("preset")
            .width(ui.available_width())
            .height(420.0)
            .selected_text(current)
            .show_ui(ui, |ui| {
                let mut last_group = String::new();
                for (i, p) in self.presets.iter().enumerate() {
                    if p.group != last_group {
                        ui.add_space(4.0);
                        ui.label(RichText::new(&p.group).small().color(pal.muted));
                        last_group = p.group.clone();
                    }
                    let dims = describe_size(p.width_pt(), p.height_pt(), p.unit);
                    let text = format!("{}    {}", p.name, dims);
                    if ui.selectable_label(self.preset == Some(i), text).clicked() {
                        pick = Some(i);
                    }
                }
            });
        if let Some(i) = pick {
            let p = self.presets[i].clone();
            self.preset = Some(i);
            let landscape = self.doc.setup.size.width > self.doc.setup.size.height;
            let mut size = p.size();
            if landscape && p.shape() == pm_model::page::Shape::Portrait {
                size = size.oriented(Orientation::Landscape);
            }
            self.unit = if p.unit == Unit::In {
                Unit::In
            } else {
                Unit::Mm
            };
            let fresh = PageSetup::for_preset(&p);
            self.doc.setup.bleed = fresh.bleed;
            self.set_size(size);
        }

        ui.add_space(4.0);
        let mut w = self.unit.from_pt(self.doc.setup.size.width);
        let mut h = self.unit.from_pt(self.doc.setup.size.height);
        let (cw, ch) = (w, h);
        ui.horizontal(|ui| {
            let fw = (ui.available_width() - 8.0) / 2.0;
            field(ui, "W", &mut w, self.unit, fw, &pal);
            field(ui, "H", &mut h, self.unit, fw, &pal);
        });
        if w != cw || h != ch {
            if let Ok(size) = PageSize::new(self.unit.to_pt(w), self.unit.to_pt(h)) {
                self.preset = None;
                self.set_size(size);
            }
        }

        ui.add_space(2.0);
        ui.horizontal(|ui| {
            let s = self.doc.setup.size;
            let portrait = s.width <= s.height;
            ui.spacing_mut().item_spacing.x = 2.0;
            if icon_button(ui, Icon::Portrait, portrait, &pal)
                .on_hover_text("Portrait")
                .clicked()
                && !portrait
            {
                self.set_size(s.oriented(Orientation::Portrait));
            }
            if icon_button(ui, Icon::Landscape, !portrait && s.width != s.height, &pal)
                .on_hover_text("Landscape")
                .clicked()
                && portrait
            {
                self.set_size(s.oriented(Orientation::Landscape));
            }
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.add_space(6.0);
            for (u, label) in [(Unit::Mm, "mm"), (Unit::In, "in"), (Unit::Pt, "pt")] {
                if chip(ui, label, self.unit == u, &pal).clicked() {
                    self.unit = u;
                }
            }
        });
        ui.add_space(4.0);
        let mut facing = self.doc.setup.facing_pages;
        if ui.checkbox(&mut facing, "Facing pages").changed() {
            self.doc.setup.facing_pages = facing;
            changed = true;
            self.canvas.fit_requested = true;
        }

        ui.add_space(14.0);
        divider(ui, &pal);
        ui.add_space(10.0);

        // ---- Margins
        section_title(ui, "Margins", &pal);
        ui.add_space(2.0);
        let facing = self.doc.setup.facing_pages;
        let m = &mut self.doc.setup.margins;
        let mut vals = [m.top, m.bottom, m.left, m.right].map(|v| self.unit.from_pt(v));
        let before = vals;
        let labels = if facing {
            ["Top", "Bottom", "Inside", "Outside"]
        } else {
            ["Top", "Bottom", "Left", "Right"]
        };
        egui::Grid::new("margins")
            .num_columns(2)
            .spacing(vec2(8.0, 6.0))
            .show(ui, |ui| {
                let fw = (ui.available_width() - 8.0) / 2.0;
                for k in 0..4 {
                    field(ui, labels[k], &mut vals[k], self.unit, fw, &pal);
                    if k % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
        if vals != before {
            let [t, b, l, r] = vals.map(|v| self.unit.to_pt(v.max(0.0)));
            *m = Insets {
                top: t,
                bottom: b,
                left: l,
                right: r,
            };
            changed = true;
        }

        ui.add_space(14.0);
        divider(ui, &pal);
        ui.add_space(10.0);

        // ---- Columns & bleed
        section_title(ui, "Columns", &pal);
        ui.add_space(2.0);
        let mut cols = self.doc.setup.columns as f64;
        let mut gutter = self.unit.from_pt(self.doc.setup.gutter);
        let (c0, g0) = (cols, gutter);
        ui.horizontal(|ui| {
            let fw = (ui.available_width() - 8.0) / 2.0;
            ui.add_sized(
                vec2(fw, 26.0),
                DragValue::new(&mut cols)
                    .range(1.0..=8.0)
                    .speed(0.05)
                    .prefix("Count  ")
                    .fixed_decimals(0),
            );
            field(ui, "Gap", &mut gutter, self.unit, fw, &pal);
        });
        if cols != c0 || gutter != g0 {
            self.doc.setup.columns = cols.round().clamp(1.0, 8.0) as u32;
            self.doc.setup.gutter = self.unit.to_pt(gutter.max(0.0));
            changed = true;
        }
        ui.add_space(8.0);
        section_title(ui, "Bleed", &pal);
        ui.add_space(2.0);
        let mut bleed = self.unit.from_pt(self.doc.setup.bleed.top);
        let b0 = bleed;
        ui.horizontal(|ui| {
            let fw = (ui.available_width() - 8.0) / 2.0;
            field(ui, "All", &mut bleed, self.unit, fw, &pal);
        });
        if bleed != b0 {
            self.doc.setup.bleed = Insets::uniform(self.unit.to_pt(bleed.max(0.0)));
            changed = true;
        }

        ui.add_space(14.0);
        divider(ui, &pal);
        ui.add_space(10.0);

        // ---- Type
        section_title(ui, "Text", &pal);
        ui.add_space(2.0);
        let mut size = self.body_size;
        ui.horizontal(|ui| {
            let fw = (ui.available_width() - 8.0) / 2.0;
            ui.add_sized(
                vec2(fw, 26.0),
                DragValue::new(&mut size)
                    .range(6.0..=24.0)
                    .speed(0.05)
                    .prefix("Size  ")
                    .suffix(" pt")
                    .max_decimals(1),
            );
        });
        if size != self.body_size {
            self.body_size = size;
            self.doc.styles = StyleSheet::book(Pt(size));
            changed = true;
        }

        if changed {
            self.relayout();
        }

        // ---- Footer: stats
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(10.0);
            let words: usize = self
                .doc
                .stories
                .iter()
                .flat_map(|s| &s.blocks)
                .map(|b| b.text().split_whitespace().count())
                .sum();
            ui.label(
                RichText::new(format!(
                    "{} pages  ·  {} words  ·  layout {:.1} ms",
                    self.layout.pages.len(),
                    words,
                    self.layout_ms
                ))
                .small()
                .color(pal.muted),
            );
            if let Some((msg, at)) = &self.status {
                if at.elapsed().as_secs() < 6 {
                    ui.label(RichText::new(msg).small().color(pal.text));
                }
            }
        });
    }

    fn shortcuts(&mut self, ctx: &egui::Context, view: Vec2) {
        // Read focus before `input`: egui's context locks must not be nested.
        let typing = ctx.memory(|m| m.focused().is_some());
        let (fit, one, zin, zout, v, t, h, export, open) = ctx.input(|i| {
            let c = i.modifiers.command;
            (
                c && i.key_pressed(egui::Key::Num0),
                c && i.key_pressed(egui::Key::Num1),
                c && (i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals)),
                c && i.key_pressed(egui::Key::Minus),
                !c && !typing && i.key_pressed(egui::Key::V),
                !c && !typing && i.key_pressed(egui::Key::T),
                !c && !typing && i.key_pressed(egui::Key::H),
                c && i.key_pressed(egui::Key::E),
                c && i.key_pressed(egui::Key::O),
            )
        });
        if fit {
            self.canvas.fit_requested = true;
        }
        if one {
            self.canvas.set_zoom_centered(1.0, view);
        }
        if zin {
            self.canvas.zoom_by(1.25, view);
        }
        if zout {
            self.canvas.zoom_by(0.8, view);
        }
        if v {
            self.canvas.tool = Tool::Select;
        }
        if t {
            self.canvas.tool = Tool::Text;
        }
        if h {
            self.canvas.tool = Tool::Hand;
        }
        if export {
            self.export_pdf();
        }
        if open {
            self.import();
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        if !self.shown {
            // Some launchers start GUI processes minimised or behind other windows;
            // always come up restored and focused.
            self.shown = true;
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        let pal = *self.palette();
        let view = ui.ctx().content_rect().size();
        self.shortcuts(&ui.ctx().clone(), view);

        let bar = Frame::new()
            .fill(pal.panel)
            .inner_margin(Margin::symmetric(12, 0))
            .stroke(Stroke::NONE);
        egui::Panel::top("top")
            .exact_size(44.0)
            .frame(bar)
            .show(ui, |ui| self.top_bar(ui));

        let side = Frame::new()
            .fill(pal.panel)
            .inner_margin(Margin::symmetric(12, 0));
        egui::Panel::left("pages")
            .exact_size(208.0)
            .resizable(false)
            .frame(side)
            .show(ui, |ui| self.pages_panel(ui));
        egui::Panel::right("inspector")
            .exact_size(248.0)
            .resizable(false)
            .frame(side)
            .show(ui, |ui| self.inspector(ui));

        egui::CentralPanel::no_frame().show(ui, |ui| {
            let facing = self.doc.setup.facing_pages;
            self.canvas
                .show(ui, &self.layout, self.generation, facing, &self.book, &pal);
        });
    }
}

// ---- small widgets -------------------------------------------------------------

fn section_title(ui: &mut Ui, text: &str, pal: &Palette) {
    ui.label(
        RichText::new(text)
            .font(theme::medium(11.5))
            .color(pal.text),
    );
}

fn divider(ui: &mut Ui, pal: &Palette) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().line_segment(
        [r.left_center(), r.right_center()],
        Stroke::new(1.0, pal.border),
    );
}

/// A compact numeric field with a muted label inside, like a design tool.
fn field(ui: &mut Ui, label: &str, value: &mut f64, unit: Unit, width: f32, pal: &Palette) {
    let _ = pal;
    let decimals = match unit {
        Unit::In => 3,
        Unit::Mm | Unit::Cm => 1,
        _ => 1,
    };
    let speed = match unit {
        Unit::In => 0.01,
        _ => 0.25,
    };
    ui.add_sized(
        vec2(width, 26.0),
        DragValue::new(value)
            .speed(speed)
            .range(0.0..=5080.0)
            .max_decimals(decimals)
            .prefix(format!("{label}  "))
            .suffix(format!(" {unit}")),
    );
}

fn describe_size(w: Pt, h: Pt, unit: Unit) -> String {
    match unit {
        Unit::In => format!("{} × {} in", trim(w.to_in()), trim(h.to_in())),
        Unit::Px => format!(
            "{} × {} px",
            trim(Unit::Px.from_pt(w)),
            trim(Unit::Px.from_pt(h))
        ),
        _ => format!("{} × {} mm", trim(w.to_mm()), trim(h.to_mm())),
    }
}

fn trim(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn primary_button(ui: &mut Ui, text: &str, pal: &Palette) -> egui::Response {
    ui.add(
        egui::Button::new(
            RichText::new(text)
                .color(Color32::WHITE)
                .font(theme::medium(12.0)),
        )
        .fill(pal.accent)
        .corner_radius(CornerRadius::same(6))
        .min_size(vec2(0.0, 28.0)),
    )
}

fn subtle_button(ui: &mut Ui, text: &str, pal: &Palette) -> egui::Response {
    ui.add_sized(
        vec2(ui.available_width(), 28.0),
        egui::Button::new(RichText::new(text).color(pal.text))
            .fill(pal.field)
            .corner_radius(CornerRadius::same(6)),
    )
}

fn chip(ui: &mut Ui, text: &str, on: bool, pal: &Palette) -> egui::Response {
    let (fill, color) = if on {
        (pal.accent_soft, pal.accent)
    } else {
        (Color32::TRANSPARENT, pal.muted)
    };
    ui.add(
        egui::Button::new(RichText::new(text).small().color(color))
            .fill(fill)
            .corner_radius(CornerRadius::same(5)),
    )
}

#[derive(Debug, Clone, Copy)]
enum Icon {
    Pointer,
    Text,
    Hand,
    Portrait,
    Landscape,
}

fn icon_button(ui: &mut Ui, icon: Icon, on: bool, pal: &Palette) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(32.0, 28.0), Sense::click());
    let p = ui.painter();
    if on {
        p.rect_filled(rect, CornerRadius::same(6), pal.accent_soft);
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(6), pal.hover);
    }
    let c = if on { pal.accent } else { pal.text };
    let s = Stroke::new(1.3, c);
    let m = rect.center();
    use egui::pos2;
    match icon {
        Icon::Pointer => {
            let pts = vec![
                pos2(m.x - 4.0, m.y - 7.0),
                pos2(m.x + 5.0, m.y + 1.5),
                pos2(m.x + 0.5, m.y + 2.0),
                pos2(m.x - 1.5, m.y + 6.5),
                pos2(m.x - 3.0, m.y + 6.0),
                pos2(m.x - 1.0, m.y + 1.5),
                pos2(m.x - 4.0, m.y + 4.0),
            ];
            p.add(egui::Shape::closed_line(pts, s));
        }
        Icon::Text => {
            p.line_segment([pos2(m.x - 5.5, m.y - 6.0), pos2(m.x + 5.5, m.y - 6.0)], s);
            p.line_segment([pos2(m.x, m.y - 6.0), pos2(m.x, m.y + 6.5)], s);
            p.line_segment([pos2(m.x - 2.5, m.y + 6.5), pos2(m.x + 2.5, m.y + 6.5)], s);
        }
        Icon::Hand => {
            // Four fingers and a palm.
            for (k, len) in [(-4.5f32, 5.0f32), (-1.5, 7.0), (1.5, 7.0), (4.5, 5.0)] {
                p.line_segment([pos2(m.x + k, m.y), pos2(m.x + k, m.y - len)], s);
            }
            let palm =
                egui::Rect::from_min_max(pos2(m.x - 5.5, m.y - 1.0), pos2(m.x + 5.5, m.y + 6.5));
            p.rect_stroke(palm, CornerRadius::same(3), s, StrokeKind::Middle);
        }
        Icon::Portrait => {
            let r = egui::Rect::from_center_size(m, vec2(10.0, 14.0));
            p.rect_stroke(r, CornerRadius::same(1), s, StrokeKind::Middle);
        }
        Icon::Landscape => {
            let r = egui::Rect::from_center_size(m, vec2(14.0, 10.0));
            p.rect_stroke(r, CornerRadius::same(1), s, StrokeKind::Middle);
        }
    }
    resp
}
