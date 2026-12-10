//! Chrome: top bar with the file menu, pages/outline panel, start screen,
//! in-place text editor and dialogs.

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, Layout, RichText, Sense, Stroke,
    StrokeKind, Ui,
};

use crate::app::{App, Fmt};
use crate::canvas::Tool;
use crate::theme;
use crate::widgets::*;

impl App {
    pub(crate) fn top_bar(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
        ui.horizontal_centered(|ui| {
            // Logo mark doubles as the file menu.
            egui::containers::menu::MenuButton::from_button(
                egui::Button::new(
                    RichText::new("P")
                        .font(theme::medium(12.0))
                        .color(pal.panel),
                )
                .fill(pal.text)
                .corner_radius(CornerRadius::same(6))
                .min_size(vec2(24.0, 24.0)),
            )
            .ui(ui, |ui| {
                ui.set_min_width(230.0);
                let item = |ui: &mut Ui, label: &str, keys: &str| {
                    ui.add(
                        egui::Button::new(label)
                            .shortcut_text(keys)
                            .min_size(vec2(220.0, 0.0)),
                    )
                    .clicked()
                };
                if item(ui, "New", "Ctrl N") {
                    self.new_document();
                }
                if item(ui, "Open or import…", "Ctrl O") {
                    self.open_dialog();
                }
                let recent = self.settings.recent.clone();
                if !recent.is_empty() {
                    ui.menu_button("Open recent", |ui| {
                        for p in recent {
                            let label = p
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            if ui
                                .button(label)
                                .on_hover_text(p.display().to_string())
                                .clicked()
                            {
                                self.open_path(&p);
                            }
                        }
                    });
                }
                ui.separator();
                if item(ui, "Save", "Ctrl S") {
                    self.save();
                }
                if item(ui, "Save as…", "Ctrl Shift S") {
                    self.save_as();
                }
                ui.separator();
                if item(ui, "Place image…", "") {
                    self.place_image_dialog(false);
                }
                if item(ui, "Insert image into text…", "") {
                    self.place_image_dialog(true);
                }
                if item(ui, "Export PDF…", "Ctrl E") {
                    self.open_export_dialog();
                }
                if item(ui, "Print…", "Ctrl P") {
                    self.print();
                }
                if item(ui, "Package for print shop…", "") {
                    self.package_for_handoff();
                }
                ui.separator();
                if item(ui, "Undo", "Ctrl Z") {
                    self.undo();
                }
                if item(ui, "Redo", "Ctrl Shift Z") {
                    self.redo();
                }
                ui.separator();
                let mut dark = self.dark;
                if ui.checkbox(&mut dark, "Dark interface").changed() {
                    self.set_dark(ui.ctx(), dark);
                }
                if ui
                    .checkbox(&mut self.canvas.show_guides, "Show guides")
                    .changed()
                {
                    self.settings.show_guides = self.canvas.show_guides;
                    self.settings.save();
                }
            });
            ui.add_space(6.0);
            let title = self.title();
            ui.label(RichText::new(title).font(theme::medium(12.5)));
            let state = if self.dirty {
                "Edited"
            } else if self.path.is_some() {
                "Saved"
            } else {
                "Draft"
            };
            ui.label(RichText::new(format!("—  {state}")).color(pal.muted));

            // Tools, centred.
            let tools_w = 9.0 * 32.0 + 8.0 * 2.0 + 14.0;
            let center = ui.max_rect().center().x;
            let gap = (center - tools_w / 2.0 - ui.cursor().min.x).max(8.0);
            ui.add_space(gap);
            ui.spacing_mut().item_spacing.x = 2.0;
            for (tool, icon, tip) in [
                (Tool::Select, Icon::Pointer, "Select  V"),
                (
                    Tool::Text,
                    Icon::Text,
                    "Text  T  (click a paragraph to edit)",
                ),
                (Tool::Frame, Icon::Frame, "Text frame  F  (drag on a page)"),
                (Tool::Rect, Icon::Square, "Rectangle  R"),
                (Tool::Ellipse, Icon::Circle, "Ellipse  E"),
                (Tool::Line, Icon::Slash, "Line  L"),
                (Tool::Hand, Icon::Hand, "Hand  H  (or hold Space)"),
            ] {
                if icon_button(ui, icon, self.canvas.tool == tool, &pal)
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.canvas.tool = tool;
                }
            }
            ui.add_space(14.0);
            let can_undo = self.history.can_undo();
            let can_redo = self.history.can_redo();
            if ui
                .add_enabled_ui(can_undo, |ui| icon_button(ui, Icon::Undo, false, &pal))
                .inner
                .on_hover_text("Undo  Ctrl Z")
                .clicked()
            {
                self.undo();
            }
            if ui
                .add_enabled_ui(can_redo, |ui| icon_button(ui, Icon::Redo, false, &pal))
                .inner
                .on_hover_text("Redo  Ctrl Shift Z")
                .clicked()
            {
                self.redo();
            }
            ui.spacing_mut().item_spacing.x = 8.0;

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary_button(ui, "Export PDF", &pal).clicked() {
                    self.open_export_dialog();
                }
                ui.add_space(2.0);
                let ai_on = self.right_tab == 2;
                if icon_button(ui, Icon::Sparkle, ai_on, &pal)
                    .on_hover_text("AI assistant")
                    .clicked()
                {
                    self.right_tab = if ai_on { 0 } else { 2 };
                }
                ui.add_space(2.0);
                let zoom_label = format!("{:.0}%", self.canvas.zoom * 100.0);
                egui::containers::menu::MenuButton::new(RichText::new(zoom_label).color(pal.text))
                    .ui(ui, |ui| {
                        ui.set_min_width(170.0);
                        let view = ui.ctx().content_rect().size();
                        if ui
                            .add(egui::Button::new("Zoom to fit").shortcut_text("Ctrl 0"))
                            .clicked()
                        {
                            self.canvas.fit_requested = true;
                        }
                        if ui
                            .add(egui::Button::new("100%").shortcut_text("Ctrl 1"))
                            .clicked()
                        {
                            self.canvas.set_zoom_centered(1.0, view);
                        }
                        if ui
                            .add(egui::Button::new("Zoom in").shortcut_text("Ctrl +"))
                            .clicked()
                        {
                            self.canvas.zoom_by(1.25, view);
                        }
                        if ui
                            .add(egui::Button::new("Zoom out").shortcut_text("Ctrl −"))
                            .clicked()
                        {
                            self.canvas.zoom_by(0.8, view);
                        }
                        ui.separator();
                        ui.checkbox(&mut self.canvas.preview, "Preview  (W)");
                        ui.checkbox(&mut self.canvas.show_rulers, "Rulers");
                        if !self.canvas.guides.is_empty() && ui.button("Clear guides").clicked() {
                            self.canvas.guides.clear();
                        }
                    });
                if let Some(job) = &self.job {
                    ui.add_space(6.0);
                    let mut msg = job.progress.lock().map(|m| m.clone()).unwrap_or_default();
                    let secs = job.started.elapsed().as_secs();
                    if secs >= 3 {
                        msg = format!("{msg}  {secs}s");
                    }
                    ui.add(egui::Spinner::new().size(14.0).color(pal.accent));
                    ui.label(RichText::new(msg).small().color(pal.muted));
                }
            });
        });
    }

    pub(crate) fn left_panel(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
        ui.add_space(10.0);
        if let Some(t) = tabs(ui, &["Pages", "Outline", "History"], self.left_tab, &pal) {
            self.left_tab = t;
        }
        ui.add_space(8.0);
        if self.left_tab == 1 {
            self.outline_list(ui);
            return;
        }
        if self.left_tab == 2 {
            self.history_list(ui);
            return;
        }
        hint(ui, &format!("{} pages", self.layout.pages.len()), &pal);
        ui.add_space(2.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let w = ui.available_width();
                let facing = self.doc.setup.facing_pages;
                let pages = &self.layout.pages;
                let thumb_h = 72.0;
                let mut i = 0;
                let mut go: Option<usize> = None;
                while i < pages.len() {
                    let row: Vec<usize> = if facing && i > 0 {
                        (i..(i + 2).min(pages.len())).collect()
                    } else {
                        vec![i]
                    };
                    let (row_rect, resp) =
                        ui.allocate_exact_size(vec2(w, thumb_h + 22.0), Sense::click());
                    if !ui.is_rect_visible(row_rect) {
                        i += row.len();
                        continue;
                    }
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
                            pos2(x, row_rect.min.y + 6.0),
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
                        let p = &pages[pi];
                        // Miniature: text lines as hairlines, images as grey boxes.
                        let mut last_y = -10.0f32;
                        let ink = Color32::from_gray(150);
                        for g in &p.runs {
                            let yy = r.min.y + g.y as f32 * scale;
                            if (yy - last_y).abs() < 1.6 {
                                continue;
                            }
                            last_y = yy;
                            let f = p
                                .frames
                                .iter()
                                .find(|f| g.x >= f.rect.x - 1.0 && g.x <= f.rect.right())
                                .map(|f| f.rect)
                                .unwrap_or(p.margins);
                            let x0 = r.min.x + f.x as f32 * scale;
                            let x1 = r.min.x + f.right() as f32 * scale;
                            ui.painter().line_segment(
                                [pos2(x0, yy), pos2(x1, yy)],
                                Stroke::new((g.size as f32 * scale * 0.5).clamp(0.4, 2.0), ink),
                            );
                        }
                        for im in &p.images {
                            let ir = egui::Rect::from_min_size(
                                r.min + vec2(im.rect.x as f32, im.rect.y as f32) * scale,
                                vec2(im.rect.w as f32, im.rect.h as f32) * scale,
                            );
                            ui.painter().rect_filled(
                                ir,
                                CornerRadius::ZERO,
                                Color32::from_gray(205),
                            );
                        }
                        x += pw;
                    }
                    let label = if row.len() == 2 {
                        format!("{}–{}", row[0] + 1, row[1] + 1)
                    } else {
                        format!("{}", row[0] + 1)
                    };
                    ui.painter().text(
                        pos2(row_rect.center().x, row_rect.max.y - 7.0),
                        Align2::CENTER_CENTER,
                        label,
                        egui::FontId::proportional(10.5),
                        if selected { pal.accent } else { pal.muted },
                    );
                    if resp.clicked() {
                        go = Some(row[0]);
                    }
                    i += row.len();
                }
                if let Some(p) = go {
                    self.canvas.scroll_to_page = Some(p);
                    self.canvas.current_page = p;
                }
            });
    }

    /// History panel (UI-10): every step; click one to go back to just before it.
    fn history_list(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
        let labels: Vec<String> = self.history.labels().map(str::to_string).collect();
        if labels.is_empty() {
            hint(
                ui,
                "Every change you make appears here. Click a step to go back to just before it.",
                &pal,
            );
            return;
        }
        let mut go = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
                ui.painter().text(
                    pos2(r.min.x + 6.0, r.center().y),
                    Align2::LEFT_CENTER,
                    "Opened",
                    egui::FontId::proportional(11.5),
                    pal.muted,
                );
                for (i, l) in labels.iter().enumerate() {
                    let last = i + 1 == labels.len();
                    let (r, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
                    if last {
                        ui.painter()
                            .rect_filled(r, CornerRadius::same(5), pal.accent_soft);
                    } else if resp.hovered() {
                        ui.painter()
                            .rect_filled(r, CornerRadius::same(5), pal.hover);
                    }
                    ui.painter().text(
                        pos2(r.min.x + 6.0, r.center().y),
                        Align2::LEFT_CENTER,
                        l,
                        egui::FontId::proportional(11.5),
                        if last { pal.accent } else { pal.text },
                    );
                    let resp = resp.on_hover_text("Go back to before this step");
                    if resp.clicked() {
                        go = Some(i);
                    }
                }
            });
        if self.history.can_redo() {
            hint(ui, "Ctrl Shift Z re-does undone steps.", &pal);
        }
        if let Some(i) = go {
            self.undo_to(i);
        }
    }

    fn outline_list(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
        if self.layout.outline.is_empty() {
            hint(ui, "No headings yet. Mark paragraphs as headings in the inspector, or let AI find them.", &pal);
            return;
        }
        let mut go = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for o in &self.layout.outline {
                    let indent = (o.level.saturating_sub(1) as f32) * 12.0;
                    let selected = self.selected == Some(o.block);
                    let (r, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
                    if selected {
                        ui.painter()
                            .rect_filled(r, CornerRadius::same(5), pal.accent_soft);
                    } else if resp.hovered() {
                        ui.painter()
                            .rect_filled(r, CornerRadius::same(5), pal.hover);
                    }
                    let font = if o.level <= 1 {
                        theme::medium(11.5)
                    } else {
                        egui::FontId::proportional(11.5)
                    };
                    let mut title = o.title.clone();
                    if title.chars().count() > 30 {
                        title = title.chars().take(29).collect::<String>() + "…";
                    }
                    ui.painter().text(
                        pos2(r.min.x + 6.0 + indent, r.center().y),
                        Align2::LEFT_CENTER,
                        title,
                        font,
                        if selected { pal.accent } else { pal.text },
                    );
                    ui.painter().text(
                        pos2(r.max.x - 6.0, r.center().y),
                        Align2::RIGHT_CENTER,
                        (o.page + 1).to_string(),
                        egui::FontId::proportional(10.5),
                        pal.muted,
                    );
                    if resp.clicked() {
                        go = Some((o.page, o.block));
                    }
                }
            });
        if let Some((page, block)) = go {
            self.canvas.scroll_to_page = Some(page);
            self.select(Some(block));
        }
    }

    pub(crate) fn start_screen(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
        let rect = ui.max_rect();
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, pal.canvas);
        let hovering_file = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        let card = egui::Rect::from_center_size(rect.center(), vec2(520.0, 440.0));
        ui.painter()
            .rect_filled(card, CornerRadius::same(14), pal.panel);
        ui.painter().rect_stroke(
            card,
            CornerRadius::same(14),
            Stroke::new(1.0, pal.border),
            StrokeKind::Inside,
        );
        let drop = egui::Rect::from_min_size(card.min + vec2(28.0, 116.0), vec2(464.0, 150.0));
        ui.painter().rect_filled(
            drop,
            CornerRadius::same(10),
            if hovering_file {
                pal.accent_soft
            } else {
                pal.field
            },
        );
        ui.painter().rect_stroke(
            drop,
            CornerRadius::same(10),
            Stroke::new(
                1.0,
                if hovering_file {
                    pal.accent
                } else {
                    pal.border
                },
            ),
            StrokeKind::Inside,
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(card.shrink(28.0))
                .layout(Layout::top_down(Align::Min)),
        );
        let ui = &mut child;
        ui.add_space(4.0);
        ui.label(RichText::new("Page maker").font(theme::medium(20.0)));
        ui.add_space(2.0);
        ui.label(
            RichText::new("Drop in a document. It comes back as a beautifully set book, report or newsletter — at any page size.")
                .color(pal.muted),
        );
        ui.add_space(50.0);
        ui.vertical_centered(|ui| {
            ui.add_space(26.0);
            draw_icon(
                ui.painter(),
                Icon::Sparkle,
                ui.cursor().center_top() + vec2(0.0, 8.0),
                pal.accent,
            );
            ui.add_space(26.0);
            ui.label(
                RichText::new("Drop a PDF, Word, Markdown or text file").font(theme::medium(13.0)),
            );
            ui.label(
                RichText::new(".docx  .pdf  .md  .txt  .odt  .rtf  .html  — or a saved document")
                    .small()
                    .color(pal.muted),
            );
        });
        ui.add_space(44.0);
        ui.horizontal(|ui| {
            if primary_button(ui, "Import a file…", &pal).clicked() {
                self.open_dialog();
            }
            if small_button(ui, "New blank document", &pal).clicked() {
                self.new_document();
            }
            if small_button(ui, "Try the sample", &pal).clicked() {
                self.load_sample();
            }
        });
        ui.add_space(12.0);
        if let Some(p) = self.recover.first().cloned() {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("An unsaved document was found.")
                        .small()
                        .color(pal.warn),
                );
                if ui.link(RichText::new("Recover").small()).clicked() {
                    self.recover_from(&p);
                }
                if ui.link(RichText::new("Discard").small()).clicked() {
                    self.discard_recovery();
                }
            });
        } else if !self.settings.recent.is_empty() {
            ui.label(RichText::new("Recent").small().color(pal.muted));
            let recent: Vec<_> = self.settings.recent.iter().take(3).cloned().collect();
            ui.horizontal_wrapped(|ui| {
                for p in recent {
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    if ui.link(RichText::new(name).small()).clicked() {
                        self.open_path(&p);
                    }
                }
            });
        }
        if let Some(job) = &self.job {
            let msg = job.progress.lock().map(|m| m.clone()).unwrap_or_default();
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0).color(pal.accent));
                ui.label(
                    RichText::new(format!("{} — {msg}", job.label))
                        .small()
                        .color(pal.muted),
                );
            });
        }
    }

    /// Text editing on the page (UI-06). The caret and selection are drawn on
    /// the canvas; a hidden text field kept at the caret takes the keyboard
    /// (typing, IME, clipboard, word moves); Up/Down/Home/End follow the lines
    /// on the page; a small formatting bar floats above the block.
    pub(crate) fn text_editor(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
        let Some(edit) = &self.editing else {
            return;
        };
        let block = edit.block;
        let Some((page, area)) = self.layout.find_block(block) else {
            return;
        };
        let Some(r) = self.canvas.screen_rect(page, area) else {
            return;
        };
        self.refresh_caret_map();
        let ctx = ui.ctx().clone();
        let id = egui::Id::unique(("block-editor", block.0));
        let runs = self
            .doc
            .block(block)
            .map(|b| b.runs.clone())
            .unwrap_or_default();
        let char_styles: Vec<String> = self
            .doc
            .styles
            .char_styles
            .iter()
            .map(|c| c.name.clone())
            .collect();

        // Line-wise caret moves on the page.
        if ctx.memory(|m| m.has_focus(id)) {
            let keys = ctx.input_mut(|i| {
                let plain = !i.modifiers.command && !i.modifiers.ctrl && !i.modifiers.alt;
                let mut take = |k: egui::Key| {
                    if !plain {
                        return None;
                    }
                    if i.consume_key(egui::Modifiers::NONE, k) {
                        Some(false)
                    } else if i.consume_key(egui::Modifiers::SHIFT, k) {
                        Some(true)
                    } else {
                        None
                    }
                };
                [
                    (0, take(egui::Key::ArrowUp)),
                    (1, take(egui::Key::ArrowDown)),
                    (2, take(egui::Key::Home)),
                    (3, take(egui::Key::End)),
                ]
            });
            for (k, shift) in keys {
                let Some(shift) = shift else { continue };
                let map = &self.caret;
                if let Some(e) = &mut self.editing {
                    let (anchor, head) = e.pending.unwrap_or((e.anchor, e.head));
                    let to = match k {
                        0 => map.vertical(head, -1),
                        1 => map.vertical(head, 1),
                        2 => map.line_edge(head, false),
                        _ => map.line_edge(head, true),
                    }
                    .min(e.buffer.len());
                    e.pending = Some((if shift { anchor } else { to }, to));
                }
            }
        }

        let Some(edit) = &self.editing else {
            return;
        };
        let mut buffer = edit.buffer.clone();
        let sel = edit.selection;
        let pending = edit.pending;
        let ime_shift = edit.ime_shift;
        let (head_now, anchor_now) = (edit.head, edit.anchor);
        let mut new_sel = sel;
        let mut new_head = (head_now, anchor_now);
        let mut new_shift = ime_shift;
        let mut done = false;
        let mut action: Option<Fmt> = None;

        // Push a selection made on the page into the text field — on a frame
        // without a button press or release, which the field would answer by
        // giving up focus and collapsing the selection.
        let pointer_event = ctx.input(|i| i.pointer.any_pressed() || i.pointer.any_released());
        let apply_now = pending.is_some() && !pointer_event;
        if pointer_event && pending.is_some() {
            ctx.request_repaint();
        }
        if let Some((a, h)) = pending.filter(|_| apply_now) {
            let to_char = |b: usize| buffer[..b.min(buffer.len())].chars().count();
            let mut st = egui::text_edit::TextEditState::load(&ctx, id).unwrap_or_default();
            st.cursor.set_char_range(Some(egui::text::CCursorRange {
                primary: egui::text::CCursor::new(to_char(h)),
                secondary: egui::text::CCursor::new(to_char(a)),
                h_pos: None,
            }));
            st.store(&ctx, id);
            // A click on the page took the focus; take it back before the field
            // runs, or it collapses the selection.
            ctx.memory_mut(|m| m.request_focus(id));
        }

        // Formatting bar above the block.
        let bar_pos = pos2(
            r.min.x,
            (r.min.y - 40.0).max(self.canvas.last_origin.y + 4.0),
        );
        egui::Area::new(id.with("bar"))
            .fixed_pos(bar_pos)
            .order(egui::Order::Foreground)
            .show(&ctx, |ui| {
                egui::Frame::new()
                    .fill(pal.panel)
                    .stroke(Stroke::new(1.0, pal.border))
                    .corner_radius(CornerRadius::same(8))
                    .shadow(egui::Shadow {
                        offset: [0, 3],
                        blur: 12,
                        spread: 0,
                        color: Color32::from_black_alpha(30),
                    })
                    .inner_margin(egui::Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let has_sel = sel.is_some_and(|(a, b)| a != b);
                            let on = |pred: fn(&pm_model::doc::Run) -> bool| {
                                sel.is_some_and(|(a, b)| {
                                    a != b && pm_model::edit::range_all(&runs, a, b, pred)
                                })
                            };
                            let buttons = [
                                ("B", "Bold  Ctrl B", Fmt::Bold, on(|r| r.emphasis.bold)),
                                (
                                    "I",
                                    "Italic  Ctrl I",
                                    Fmt::Italic,
                                    on(|r| r.emphasis.italic),
                                ),
                                (
                                    "U",
                                    "Underline  Ctrl U",
                                    Fmt::Underline,
                                    on(|r| r.emphasis.underline),
                                ),
                                ("S", "Strikethrough", Fmt::Strike, on(|r| r.emphasis.strike)),
                                (
                                    "x²",
                                    "Superscript",
                                    Fmt::Super,
                                    on(|r| r.emphasis.superscript),
                                ),
                            ];
                            for (label, tip, f, active) in buttons {
                                let mut text = RichText::new(label).font(theme::medium(12.0));
                                match f {
                                    Fmt::Italic => text = text.italics(),
                                    Fmt::Underline => text = text.underline(),
                                    Fmt::Strike => text = text.strikethrough(),
                                    _ => {}
                                }
                                let b = egui::Button::new(text.color(if active {
                                    pal.accent
                                } else {
                                    pal.text
                                }))
                                .fill(if active {
                                    pal.accent_soft
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .min_size(vec2(26.0, 24.0));
                                if ui.add_enabled(has_sel, b).on_hover_text(tip).clicked() {
                                    action = Some(f);
                                }
                            }
                            if !char_styles.is_empty() {
                                ui.add_space(6.0);
                                egui::ComboBox::from_id_salt("char-style")
                                    .width(120.0)
                                    .selected_text(RichText::new("Character style").small())
                                    .show_ui(ui, |ui| {
                                        if ui.selectable_label(false, "None").clicked() {
                                            action = Some(Fmt::CharStyle(None));
                                        }
                                        for n in &char_styles {
                                            if ui.selectable_label(false, n).clicked() {
                                                action = Some(Fmt::CharStyle(Some(n.clone())));
                                            }
                                        }
                                    });
                            }
                            ui.add_space(6.0);
                            if ui.small_button("Done").on_hover_text("Esc").clicked() {
                                done = true;
                            }
                        });
                    });
            });

        // The hidden text field, kept at the caret so the IME window opens there.
        let caret_screen = self
            .caret
            .at(head_now)
            .and_then(|s| {
                self.canvas.screen_rect(
                    s.page,
                    pm_layout::Rect {
                        x: s.x,
                        y: s.y - s.size,
                        w: 0.0,
                        h: s.size,
                    },
                )
            })
            .map_or(r.min, |c| c.min);
        let field_pos = caret_screen - ime_shift;
        egui::Area::new(id.with("field"))
            .fixed_pos(field_pos)
            .order(egui::Order::Background)
            .interactable(false)
            .show(&ctx, |ui| {
                let v = ui.visuals_mut();
                v.selection.bg_fill = Color32::TRANSPARENT;
                v.selection.stroke = Stroke::NONE;
                v.text_cursor.stroke = Stroke::NONE;
                // One unwrapped row per paragraph line: Ctrl+Home/End and word
                // moves act on the text; visual lines come from the page.
                let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, _wrap: f32| {
                    let mut job = egui::text::LayoutJob::simple(
                        text.as_str().to_owned(),
                        egui::FontId::proportional(13.0),
                        Color32::TRANSPARENT,
                        f32::INFINITY,
                    );
                    job.wrap.max_width = f32::INFINITY;
                    ui.fonts_mut(|f| f.layout_job(job))
                };
                let out = egui::TextEdit::multiline(&mut buffer)
                    .id(id)
                    .layouter(&mut layouter)
                    .desired_width(40.0)
                    .desired_rows(1)
                    .frame(egui::Frame::NONE)
                    .text_color(Color32::TRANSPARENT)
                    .show(ui);
                if let Some(cr) = out.cursor_range {
                    let to_byte = |ci: usize| {
                        buffer
                            .char_indices()
                            .nth(ci)
                            .map(|(b, _)| b)
                            .unwrap_or(buffer.len())
                    };
                    let (h, a) = (to_byte(cr.primary.index.0), to_byte(cr.secondary.index.0));
                    new_sel = Some((a.min(h), a.max(h)));
                    new_head = (h, a);
                    let c = out.galley.pos_from_cursor(cr.primary);
                    new_shift = (out.galley_pos + c.min.to_vec2()) - field_pos;
                }
                let resp = out.response;
                if apply_now || pointer_event || (!resp.has_focus() && !resp.lost_focus()) {
                    // A click on the page made this selection: the field gave up
                    // focus while handling that click; take it back so the
                    // selection is kept.
                    resp.request_focus();
                }
                if resp.has_focus() {
                    let (b, i, u) = ui.input(|inp| {
                        let c = inp.modifiers.command;
                        (
                            c && inp.key_pressed(egui::Key::B),
                            c && inp.key_pressed(egui::Key::I),
                            c && inp.key_pressed(egui::Key::U),
                        )
                    });
                    if b {
                        action = Some(Fmt::Bold);
                    } else if i {
                        action = Some(Fmt::Italic);
                    } else if u {
                        action = Some(Fmt::Underline);
                    }
                }
            });
        let released = ctx.input(|i| i.pointer.any_released());
        // The page was painted before this field ran: anything it changed (the
        // text, the caret, the selection) needs one more frame to show.
        if apply_now
            || action.is_some()
            || done
            || new_sel != sel
            || new_head != (head_now, anchor_now)
            || self.editing.as_ref().is_some_and(|e| e.buffer != buffer)
        {
            ctx.request_repaint();
        }
        if let Some(e) = &mut self.editing {
            e.selection = new_sel;
            e.head = new_head.0;
            e.anchor = new_head.1;
            e.ime_shift = new_shift;
            if apply_now && !(e.dragging && !released) {
                e.pending = None;
            }
            if released {
                e.dragging = false;
            }
            if e.buffer != buffer {
                e.buffer = buffer;
                self.update_edit();
            }
        }
        if let (Some(f), Some((a, b))) = (action, new_sel.or(sel)) {
            if a != b {
                self.format_selection(block, a, b, f);
            }
        }
        if done {
            self.finish_edit();
        }
    }

    pub(crate) fn dialogs(&mut self, ctx: &egui::Context) {
        let pal = *self.palette();
        if let Some(mut d) = self.typeset.clone() {
            let packs = self.all_packs();
            let mut save: Option<(pm_model::stylepack::StylePack, bool)> = None;
            let mut load = false;
            let mut open = true;
            let mut go = false;
            let mut suggest_style = false;
            egui::Window::new("Typeset this manuscript")
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_width(460.0);
                    let max_h = (ctx.content_rect().height() * 0.55).max(220.0);
                    egui::ScrollArea::vertical().max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
                        hint(ui, "Pick a house style. Chapters, scene breaks, front and back matter and notes to the editor are detected automatically; everything is one undo step.", &pal);
                        ui.add_space(8.0);
                        egui::Grid::new("packs").num_columns(2).spacing(vec2(8.0, 8.0)).show(ui, |ui| {
                            for (i, p) in packs.iter().enumerate() {
                                let on = d.pack == i;
                                let (r, resp) = ui.allocate_exact_size(vec2(222.0, 58.0), Sense::click());
                                ui.painter().rect_filled(r, CornerRadius::same(8), if on { pal.accent_soft } else if resp.hovered() { pal.hover } else { pal.field });
                                if on {
                                    ui.painter().rect_stroke(r, CornerRadius::same(8), Stroke::new(1.0, pal.accent), StrokeKind::Inside);
                                }
                                ui.painter().text(r.left_top() + vec2(10.0, 9.0), Align2::LEFT_TOP, &p.name, theme::medium(12.0), if on { pal.accent } else { pal.text });
                                let sum = pm_model::stylepack::summary(p);
                                ui.painter().text(r.left_top() + vec2(10.0, 30.0), Align2::LEFT_TOP, sum.chars().take(42).collect::<String>(), egui::FontId::proportional(10.0), pal.muted);
                                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &p.name));
                                let resp = resp.on_hover_text(&p.description);
                                if resp.clicked() {
                                    d.pack = i;
                                    d.custom = None;
                                }
                                if i % 2 == 1 {
                                    ui.end_row();
                                }
                            }
                        });
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label("Trim");
                            let label = d.trim.clone().unwrap_or_else(|| packs[d.pack].trim.clone().unwrap_or_else(|| "Current size".into()));
                            egui::ComboBox::from_id_salt("typeset-trim").selected_text(label).show_ui(ui, |ui| {
                                if ui.selectable_label(d.trim.is_none(), "Style's own").clicked() {
                                    d.trim = None;
                                }
                                for t in ["5 × 8 in", "5.25 × 8 in", "5.5 × 8.5 in", "6 × 9 in", "8 × 10 in", "A5", "A4", "Letter"] {
                                    if ui.selectable_label(d.trim.as_deref() == Some(t), t).clicked() {
                                        d.trim = Some(t.to_string());
                                    }
                                }
                            });
                        });
                        ui.checkbox(&mut d.smart_quotes, "Curly quotes, proper dashes and ellipses");
                        ui.checkbox(&mut d.contents, "Table of contents with live page numbers");
                        ui.horizontal(|ui| {
                            let label = if d.editing { "Hide style editor" } else { "Edit style…" };
                            if small_button(ui, label, &pal).clicked() {
                                d.editing = !d.editing;
                                if d.editing && d.custom.is_none() {
                                    d.custom = Some(packs[d.pack.min(packs.len() - 1)].clone());
                                }
                            }
                            if small_button(ui, "Load style…", &pal).clicked() {
                                load = true;
                            }
                            if let Some(c) = &d.custom {
                                hint(ui, &format!("Using: {}", c.name), &pal);
                            }
                        });
                        if d.editing {
                            if let Some(c) = d.custom.as_mut() {
                                pack_editor(ui, c, &pal);
                                ui.horizontal(|ui| {
                                    if small_button(ui, "Save to my styles", &pal).clicked() {
                                        save = Some((c.clone(), false));
                                    }
                                    if small_button(ui, "Export…", &pal).clicked() {
                                        save = Some((c.clone(), true));
                                    }
                                });
                            }
                        }
                        let ai_on = self.ai.is_configured();
                        ui.add_enabled_ui(ai_on, |ui| {
                            ui.checkbox(&mut d.understand, "AI: mark foreign words, titles, thoughts and terms; suggest glosses")
                                .on_hover_text("Claude reads the text chapter by chapter. It only labels words; it never changes them. Glosses wait for your review.");
                            ui.checkbox(&mut d.consistency, "AI: check names and numbers written more than one way")
                                .on_hover_text("Only a list of names and numbers is sent, not the text. Fixes wait for your review.");
                            ui.checkbox(&mut d.research, "AI: research how this kind of book is set (web search)");
                            ui.horizontal(|ui| {
                                if small_button(ui, "AI: suggest a style", &pal)
                                    .on_hover_text("Claude reads the opening and the book's outline and picks a house style and trim")
                                    .clicked()
                                {
                                    suggest_style = true;
                                }
                                if !d.genre_reason.is_empty() {
                                    hint(ui, &d.genre_reason, &pal);
                                }
                            });
                            if d.research {
                                ui.horizontal(|ui| {
                                    ui.label("Kind of book");
                                    ui.add(egui::TextEdit::singleline(&mut d.topic).hint_text("e.g. cosy mystery, YA fantasy").desired_width(240.0));
                                });
                            }
                        });
                        if !ai_on {
                            hint(ui, "Add a Claude API key in the AI tab to use the AI options.", &pal);
                        } else if d.understand || d.consistency {
                            // What leaves the machine, before anything is sent (MAN-53).
                            let mut tasks = Vec::new();
                            if d.understand {
                                tasks.push(crate::manuscript_ui::AiTask::Read);
                            }
                            if d.consistency {
                                tasks.push(crate::manuscript_ui::AiTask::Consistency);
                            }
                            tasks.push(crate::manuscript_ui::AiTask::Polish(1));
                            for l in self.privacy_lines(&tasks) {
                                hint(ui, &format!("• {l}"), &pal);
                            }
                        }
                    });
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if primary_button(ui, "Typeset", &pal).clicked() {
                            go = true;
                        }
                        hint(ui, &packs[d.pack.min(packs.len() - 1)].description.chars().take(80).collect::<String>(), &pal);
                    });
                });
            if let Some((p, export)) = save {
                self.save_pack(&p, export);
            }
            if load {
                if let Some(p) = self.load_pack_file() {
                    d.custom = Some(p);
                    d.editing = true;
                }
            }
            if suggest_style {
                self.typeset = Some(d.clone());
                self.ask_ai(vec![crate::manuscript_ui::AiTask::Genre]);
            } else if go {
                self.typeset = None;
                self.run_typeset(&d);
            } else if !open {
                self.typeset = None;
            } else {
                self.typeset = Some(d);
            }
        }
        if self.confirm_close {
            egui::Window::new("Save changes?")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.label(format!(
                        "Do you want to save the changes to “{}”?",
                        self.title()
                    ));
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if primary_button(ui, "Save", &pal).clicked() && self.save() {
                            self.close_now();
                        }
                        if small_button(ui, "Don't save", &pal).clicked() {
                            self.close_now();
                        }
                        if small_button(ui, "Cancel", &pal).clicked() {
                            self.confirm_close = false;
                        }
                    });
                });
        }
        if let Some(mut d) = self.export_dialog.clone() {
            let mut open = true;
            let mut go = false;
            egui::Window::new("Export PDF")
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_width(320.0);
                    hint(ui, "Preset", &pal);
                    ui.horizontal(|ui| {
                        for (i, name) in ["Screen", "Home print", "Print shop"].iter().enumerate() {
                            if chip(ui, name, d.preset == i, &pal).clicked() {
                                d.preset = i;
                                d.bleed = i == 2;
                                d.crop_marks = i == 2;
                            }
                        }
                    });
                    ui.add_space(6.0);
                    hint(
                        ui,
                        match d.preset {
                            0 => "Trimmed pages, bookmarks and live links — for reading on screen.",
                            1 => "Trimmed pages for your own printer.",
                            _ => "PDF/X-4 in CMYK with bleed and printer's marks, for a commercial printer.",
                        },
                        &pal,
                    );
                    ui.add_space(8.0);
                    ui.checkbox(&mut d.bleed, "Include bleed");
                    ui.checkbox(&mut d.crop_marks, "Printer's marks");
                    ui.checkbox(&mut d.all_pages, "All pages");
                    if !d.all_pages {
                        let n = self.layout.pages.len().max(1);
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut d.from).range(1..=n).prefix("From "));
                            ui.add(egui::DragValue::new(&mut d.to).range(1..=n).prefix("To "));
                        });
                    }
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if primary_button(ui, "Export…", &pal).clicked() {
                            go = true;
                        }
                        hint(ui, &format!("{} pages", self.layout.pages.len()), &pal);
                    });
                });
            if go {
                self.export_dialog = None;
                self.export_pdf(&d);
            } else if !open {
                self.export_dialog = None;
            } else {
                self.export_dialog = Some(d);
            }
        }
    }
}

/// Every rule of a house style, editable (MAN-22).
fn pack_editor(ui: &mut egui::Ui, c: &mut pm_model::stylepack::StylePack, pal: &theme::Palette) {
    use pm_model::doc::Align;
    egui::Frame::new()
        .fill(pal.field)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::Grid::new("pack-editor")
                .num_columns(2)
                .spacing(vec2(10.0, 6.0))
                .show(ui, |ui| {
                    ui.label("Name");
                    ui.add(egui::TextEdit::singleline(&mut c.name).desired_width(220.0));
                    ui.end_row();
                    ui.label("Chapters");
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut c.chapter_recto, "start on right-hand pages");
                        egui::ComboBox::from_id_salt("pack-align")
                            .selected_text(if c.chapter_align == Align::Left {
                                "Left"
                            } else {
                                "Centred"
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut c.chapter_align, Align::Center, "Centred");
                                ui.selectable_value(&mut c.chapter_align, Align::Left, "Left");
                            });
                    });
                    ui.end_row();
                    ui.label("Sink");
                    let mut pct = (c.chapter_sink * 100.0).round() as i32;
                    if ui
                        .add(egui::Slider::new(&mut pct, 0..=60).suffix("% of page"))
                        .changed()
                    {
                        c.chapter_sink = pct as f64 / 100.0;
                    }
                    ui.end_row();
                    ui.label("Drop cap");
                    ui.add(
                        egui::DragValue::new(&mut c.drop_cap_lines)
                            .range(0..=4)
                            .suffix(" lines"),
                    );
                    ui.end_row();
                    ui.label("Small-caps lead-in");
                    ui.add(
                        egui::DragValue::new(&mut c.lead_in_words)
                            .range(0..=8)
                            .suffix(" words"),
                    );
                    ui.end_row();
                    ui.label("Scene break");
                    ui.add(egui::TextEdit::singleline(&mut c.scene_break).desired_width(120.0));
                    ui.end_row();
                    ui.label("Body");
                    ui.horizontal(|ui| {
                        let mut justify = c.body_align == Align::Justify;
                        if ui.checkbox(&mut justify, "justified").changed() {
                            c.body_align = if justify { Align::Justify } else { Align::Left };
                        }
                        ui.checkbox(&mut c.indent_paragraphs, "indented paragraphs");
                    });
                    ui.end_row();
                    ui.label("Front matter");
                    ui.checkbox(&mut c.front_roman, "roman page numbers (i, ii, iii)");
                    ui.end_row();
                    for kind in ["Foreign", "Title", "Term", "Thought"] {
                        ui.label(kind);
                        let i = match c.inline.iter().position(|s| s.name == kind) {
                            Some(i) => i,
                            None => {
                                c.inline.push(pm_model::doc::CharStyle {
                                    name: kind.into(),
                                    ..Default::default()
                                });
                                c.inline.len() - 1
                            }
                        };
                        let st = &mut c.inline[i];
                        let current = if st.small_caps == Some(true) {
                            "Small caps"
                        } else if st.bold == Some(true) {
                            "Bold"
                        } else if st.italic == Some(true) {
                            "Italic"
                        } else {
                            "Roman"
                        };
                        egui::ComboBox::from_id_salt(("pack-inline", kind))
                            .selected_text(current)
                            .show_ui(ui, |ui| {
                                for opt in ["Italic", "Roman", "Small caps", "Bold"] {
                                    if ui.selectable_label(current == opt, opt).clicked() {
                                        st.italic = Some(opt == "Italic");
                                        st.small_caps = (opt == "Small caps").then_some(true);
                                        st.bold = (opt == "Bold").then_some(true);
                                    }
                                }
                            });
                        ui.end_row();
                    }
                });
            if !c.sources.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new("Sources").small().strong());
                for s in &c.sources {
                    ui.hyperlink_to(RichText::new(s).small(), s);
                }
            }
        });
}
