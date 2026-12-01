//! Right-hand inspector: the selected block, then Design / Styles / AI tabs.

use eframe::egui::{
    self, vec2, Align, CornerRadius, DragValue, Layout, RichText, Sense, Stroke, StrokeKind, Ui,
};
use pm_model::doc::{Align as TAlign, Family, NamedStyle, ParagraphStyle, Role, StyleSheet};
use pm_model::edit::Command;
use pm_model::page::{Insets, Orientation, PageSetup, PageSize, Shape};
use pm_model::templates;
use pm_model::units::{Pt, Unit};

use crate::app::App;
use crate::theme;
use crate::widgets::*;

const ROLE_CHOICES: [(&str, Role); 13] = [
    ("Paragraph", Role::Paragraph),
    ("Heading 1", Role::Heading(1)),
    ("Heading 2", Role::Heading(2)),
    ("Heading 3", Role::Heading(3)),
    ("Heading 4", Role::Heading(4)),
    ("Heading 5", Role::Heading(5)),
    ("Heading 6", Role::Heading(6)),
    (
        "Bulleted list",
        Role::ListItem {
            level: 1,
            ordered: false,
        },
    ),
    (
        "Numbered list",
        Role::ListItem {
            level: 1,
            ordered: true,
        },
    ),
    ("Quote", Role::BlockQuote),
    ("Caption", Role::Caption),
    ("Code", Role::Code),
    ("Page break", Role::PageBreak),
];

/// Style slots shown in the Styles tab.
const STYLE_SLOTS: [&str; 14] = [
    "Body",
    "Heading 1",
    "Heading 2",
    "Heading 3",
    "Heading 4",
    "Heading 5",
    "Heading 6",
    "List",
    "Quote",
    "Caption",
    "Code",
    "Footnote",
    "Table",
    "",
];

fn slot_mut(s: &mut StyleSheet, i: usize) -> Option<&mut ParagraphStyle> {
    Some(match i {
        0 => &mut s.body,
        1..=6 => &mut s.headings[i - 1],
        7 => &mut s.list_item,
        8 => &mut s.quote,
        9 => &mut s.caption,
        10 => &mut s.code,
        11 => &mut s.footnote,
        12 => &mut s.table_cell,
        n => &mut s.custom.get_mut(n - 13)?.style,
    })
}

fn same_kind(a: Role, b: Role) -> bool {
    match (a, b) {
        (Role::ListItem { ordered: x, .. }, Role::ListItem { ordered: y, .. }) => x == y,
        _ => a == b,
    }
}

impl App {
    pub(crate) fn inspector(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
        ui.add_space(10.0);
        if let Some(t) = tabs(ui, &["Design", "Styles", "AI"], self.right_tab, &pal) {
            self.right_tab = t;
        }
        ui.add_space(8.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if self.right_tab != 2 && self.selected_item.is_some() {
                    self.item_section(ui);
                    section_gap(ui, &pal);
                } else if self.right_tab != 2 && self.selected.is_some() {
                    self.block_section(ui);
                    section_gap(ui, &pal);
                }
                match self.right_tab {
                    0 => self.design_tab(ui),
                    1 => self.styles_tab(ui),
                    _ => self.ai_tab(ui),
                }
                ui.add_space(16.0);
                ui.label(
                    RichText::new(format!(
                        "{} pages  ·  {} words  ·  layout {:.1} ms",
                        self.layout.pages.len(),
                        self.doc.word_count(),
                        self.layout_ms
                    ))
                    .small()
                    .color(pal.muted),
                );
                if let Some((msg, at)) = &self.status {
                    if at.elapsed().as_secs() < 8 {
                        ui.label(RichText::new(msg).small().color(pal.text));
                    }
                }
                ui.add_space(10.0);
            });
    }

    // ---- selected block --------------------------------------------------

    fn block_section(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
        let Some(id) = self.selected else {
            return;
        };
        let Some(block) = self.doc.block(id).cloned() else {
            return;
        };
        ui.horizontal(|ui| {
            section_title(ui, "Selection", &pal);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .small_button("×")
                    .on_hover_text("Deselect  Esc")
                    .clicked()
                {
                    self.select(None);
                }
            });
        });
        ui.add_space(2.0);
        if let Some(p) = &block.prov {
            let mut bits = Vec::new();
            if let Some(by) = &p.labelled_by {
                bits.push(format!("from {by}"));
            }
            if let Some(c) = p.confidence {
                bits.push(format!("{:.0}% sure", c * 100.0));
            }
            if let Some(pg) = p.page {
                bits.push(format!("source page {pg}"));
            }
            if !bits.is_empty() {
                hint(ui, &bits.join(" · "), &pal);
            }
        }
        if !matches!(block.role, Role::Table | Role::Figure) {
            let current = ROLE_CHOICES
                .iter()
                .find(|(_, r)| same_kind(*r, block.role))
                .map(|(n, _)| *n)
                .unwrap_or("Paragraph");
            let mut pick = None;
            egui::ComboBox::from_id_salt("role")
                .width(ui.available_width())
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for (name, role) in ROLE_CHOICES {
                        if ui
                            .selectable_label(same_kind(role, block.role), name)
                            .clicked()
                        {
                            pick = Some(role);
                        }
                    }
                });
            if let Some(mut role) = pick {
                if let (Role::ListItem { level, .. }, Role::ListItem { ordered, .. }) =
                    (block.role, role)
                {
                    role = Role::ListItem { level, ordered };
                }
                self.apply(
                    &format!("Make {}", role.label()),
                    Command::SetRole { block: id, role },
                );
                self.flagged.retain(|b| *b != id);
            }
            if let Role::ListItem { level, ordered } = block.role {
                ui.horizontal(|ui| {
                    hint(ui, &format!("Level {level}"), &pal);
                    if ui.small_button("−").clicked() && level > 1 {
                        self.apply(
                            "Outdent",
                            Command::SetRole {
                                block: id,
                                role: Role::ListItem {
                                    level: level - 1,
                                    ordered,
                                },
                            },
                        );
                    }
                    if ui.small_button("+").clicked() && level < 9 {
                        self.apply(
                            "Indent",
                            Command::SetRole {
                                block: id,
                                role: Role::ListItem {
                                    level: level + 1,
                                    ordered,
                                },
                            },
                        );
                    }
                });
            }
            // Named paragraph style (STY-01).
            if !self.doc.styles.custom.is_empty() {
                let names: Vec<String> = self
                    .doc
                    .styles
                    .custom
                    .iter()
                    .map(|s| s.name.clone())
                    .collect();
                let current = block
                    .style
                    .clone()
                    .unwrap_or_else(|| "Default for role".into());
                let mut pick: Option<Option<String>> = None;
                egui::ComboBox::from_id_salt("named-style")
                    .width(ui.available_width())
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(block.style.is_none(), "Default for role")
                            .clicked()
                        {
                            pick = Some(None);
                        }
                        for n in names {
                            if ui
                                .selectable_label(block.style.as_deref() == Some(&n), &n)
                                .clicked()
                            {
                                pick = Some(Some(n));
                            }
                        }
                    });
                if let Some(style) = pick {
                    self.apply("Apply style", Command::SetBlockStyle { block: id, style });
                }
            }
        }
        if let Some(fig) = &block.figure {
            let mut w = fig.width as f64 * 100.0;
            let resp = ui.add_sized(
                vec2(ui.available_width(), 26.0),
                DragValue::new(&mut w)
                    .range(10.0..=100.0)
                    .speed(0.5)
                    .prefix("Width  ")
                    .suffix(" %"),
            );
            if resp.changed() {
                let mut nb = block.clone();
                if let Some(f) = &mut nb.figure {
                    f.width = (w / 100.0) as f32;
                }
                self.apply_grouped(
                    "Image width",
                    &format!("figw-{}", id.0),
                    Command::ReplaceBlock {
                        block: Box::new(nb),
                    },
                );
            }
            let mut alt = fig.alt.clone();
            ui.label(RichText::new("Alt text").small().color(pal.muted));
            if ui
                .add(egui::TextEdit::singleline(&mut alt).desired_width(f32::INFINITY))
                .changed()
            {
                let mut nb = block.clone();
                if let Some(f) = &mut nb.figure {
                    f.alt = alt;
                }
                self.apply_grouped(
                    "Alt text",
                    &format!("alt-{}", id.0),
                    Command::ReplaceBlock {
                        block: Box::new(nb),
                    },
                );
            }
            if let Some(a) = self.doc.asset(fig.asset) {
                let width_in = (area_width(self, id) / 72.0).max(0.01);
                let ppi = a.width_px as f64 / width_in;
                let warn = ppi < 200.0;
                ui.label(
                    RichText::new(format!(
                        "{} × {} px · {:.0} ppi effective",
                        a.width_px, a.height_px, ppi
                    ))
                    .small()
                    .color(if warn { pal.warn } else { pal.muted }),
                )
                .on_hover_text(if warn {
                    "Below 200 ppi may print soft (IMG-04)"
                } else {
                    "Good for print"
                });
            }
        }
        if let Some(t) = &block.table {
            let mut header = t.rows.first().is_some_and(|r| r.header);
            if ui.checkbox(&mut header, "First row is a header").changed() {
                let mut nb = block.clone();
                if let Some(t) = &mut nb.table {
                    if let Some(r) = t.rows.first_mut() {
                        r.header = header;
                    }
                }
                self.apply(
                    "Table header",
                    Command::ReplaceBlock {
                        block: Box::new(nb),
                    },
                );
            }
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if !matches!(block.role, Role::Table | Role::PageBreak)
                && small_button(ui, "Edit text", &pal)
                    .on_hover_text("Enter or double-click")
                    .clicked()
            {
                self.start_edit(id);
            }
            if small_button(ui, "Add paragraph", &pal).clicked() {
                self.insert_after_selected(Role::Paragraph, "");
            }
            if small_button(ui, "Delete", &pal)
                .on_hover_text("Delete key")
                .clicked()
            {
                self.delete_selected();
            }
        });
        if self.flagged.contains(&id) {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Check this block's role")
                        .small()
                        .color(pal.warn),
                );
                if ui.link(RichText::new("Looks right").small()).clicked() {
                    self.flagged.retain(|b| *b != id);
                }
            });
        }
    }

    /// Installed families (bundled first), once the background scan is done.
    fn font_list(&self) -> Vec<String> {
        let mut v: Vec<String> = vec![
            "Source Serif 4".into(),
            "Inter".into(),
            "JetBrains Mono".into(),
        ];
        if let Ok(g) = self.system_fonts.lock() {
            if let Some(f) = g.as_ref() {
                v.extend(
                    f.iter()
                        .filter(|n| !v.contains(n))
                        .cloned()
                        .collect::<Vec<_>>(),
                );
            }
        }
        v
    }

    /// Missing-font notice with substitution (TYPO-01).
    fn missing_fonts_section(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
        if self.missing_fonts.is_empty() {
            return;
        }
        let missing = self.missing_fonts.clone();
        egui::Frame::new().fill(pal.field).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            section_title(ui, "Missing fonts", &pal);
            for name in missing {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&name).small().color(pal.warn));
                    if ui.link(RichText::new("Use the template font").small()).clicked() {
                        let mut s = self.doc.styles.clone();
                        let fix = |o: &mut Option<String>| {
                            if o.as_deref() == Some(name.as_str()) {
                                *o = None;
                            }
                        };
                        fix(&mut s.body.family_name);
                        s.headings.iter_mut().for_each(|h| fix(&mut h.family_name));
                        for p in [&mut s.list_item, &mut s.quote, &mut s.caption, &mut s.code, &mut s.footnote, &mut s.table_cell] {
                            fix(&mut p.family_name);
                        }
                        s.custom.iter_mut().for_each(|c| fix(&mut c.style.family_name));
                        s.char_styles.iter_mut().for_each(|c| fix(&mut c.family_name));
                        self.apply("Replace missing font", Command::SetStyles(Box::new(s)));
                    }
                });
            }
            hint(ui, "Text using these fonts is shown in the template's font until they are installed.", &pal);
        });
        ui.add_space(12.0);
    }

    // ---- selected page item ---------------------------------------------------

    /// Frame/shape/image properties (UI-05, IMG-03).
    fn item_section(&mut self, ui: &mut Ui) {
        use pm_model::items::{Fit, ItemKind};
        let pal = *self.palette();
        let Some(id) = self.selected_item else {
            return;
        };
        let Some(item) = self.doc.item(id).cloned() else {
            return;
        };
        ui.horizontal(|ui| {
            section_title(ui, item.label(), &pal);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .small_button("×")
                    .on_hover_text("Deselect  Esc")
                    .clicked()
                {
                    self.selected_item = None;
                }
            });
        });
        ui.add_space(4.0);
        let (pw, ph) = (self.doc.setup.size.width.0, self.doc.setup.size.height.0);
        let [x, y, w, h] = item.rect_on(pw, ph);
        // 9-point reference proxy: which point X/Y refer to.
        let (rx, ry) = self.ref_point;
        let ax = x + w * rx as f64 / 2.0;
        let ay = y + h * ry as f64 / 2.0;
        let u = self.unit;
        let mut vals = [
            u.from_pt(Pt(ax)),
            u.from_pt(Pt(ay)),
            u.from_pt(Pt(w)),
            u.from_pt(Pt(h)),
        ];
        let before = vals;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
            ui.painter().rect_stroke(
                r.shrink(6.0),
                CornerRadius::ZERO,
                Stroke::new(1.0, pal.border),
                StrokeKind::Middle,
            );
            for gy in 0..3u8 {
                for gx in 0..3u8 {
                    let c = egui::pos2(
                        r.min.x + 6.0 + gx as f32 * (r.width() - 12.0) / 2.0,
                        r.min.y + 6.0 + gy as f32 * (r.height() - 12.0) / 2.0,
                    );
                    let hit = egui::Rect::from_center_size(c, vec2(10.0, 10.0));
                    let resp =
                        ui.interact(hit, ui.scope_id().with(("ref", gx, gy)), Sense::click());
                    let on = (gx, gy) == self.ref_point;
                    ui.painter().rect_filled(
                        egui::Rect::from_center_size(c, vec2(5.0, 5.0)),
                        CornerRadius::same(1),
                        if on {
                            pal.accent
                        } else if resp.hovered() {
                            pal.text
                        } else {
                            pal.faint
                        },
                    );
                    if resp.clicked() {
                        self.ref_point = (gx, gy);
                    }
                }
            }
            ui.vertical(|ui| {
                let fw = (ui.available_width() - 8.0) / 2.0;
                ui.horizontal(|ui| {
                    field(ui, "X", &mut vals[0], u, fw);
                    field(ui, "Y", &mut vals[1], u, fw);
                });
                ui.horizontal(|ui| {
                    field(ui, "W", &mut vals[2], u, fw);
                    field(ui, "H", &mut vals[3], u, fw);
                });
            });
        });
        if vals != before && !item.locked {
            let nw = u.to_pt(vals[2]).0.max(1.0);
            let nh = u.to_pt(vals[3]).0.max(1.0);
            let nx = u.to_pt(vals[0]).0 - nw * rx as f64 / 2.0;
            let ny = u.to_pt(vals[1]).0 - nh * ry as f64 / 2.0;
            self.move_item(
                id,
                pm_layout::Rect {
                    x: nx,
                    y: ny,
                    w: nw,
                    h: nh,
                },
                false,
            );
            return;
        }
        ui.add_space(6.0);

        let mut it = item.clone();
        let mut changed = false;
        match &mut it.kind {
            ItemKind::Text {
                columns,
                gutter,
                inset,
                story,
                ..
            } => {
                let fw = (ui.available_width() - 8.0) / 2.0;
                let mut cols = *columns as f64;
                let mut g = u.from_pt(Pt(*gutter));
                let mut ins = u.from_pt(Pt(*inset));
                ui.horizontal(|ui| {
                    changed |= ui
                        .add_sized(
                            vec2(fw, 26.0),
                            DragValue::new(&mut cols)
                                .range(1.0..=6.0)
                                .speed(0.05)
                                .prefix("Columns  ")
                                .fixed_decimals(0),
                        )
                        .changed();
                    changed |= field(ui, "Gap", &mut g, u, fw).changed();
                });
                ui.horizontal(|ui| {
                    changed |= field(ui, "Inset", &mut ins, u, fw).changed();
                });
                *columns = cols.round().clamp(1.0, 6.0) as u32;
                *gutter = u.to_pt(g).0.max(0.0);
                *inset = u.to_pt(ins).0.max(0.0);
                let story = *story;
                let over = self
                    .layout
                    .story_overset
                    .iter()
                    .find(|(s, _)| *s == story)
                    .map(|(_, n)| *n);
                if let Some(n) = over {
                    ui.label(RichText::new(format!("{n} lines don't fit — click the red marker, then draw a frame to continue")).small().color(pal.danger));
                }
                if let Some(b) = self
                    .doc
                    .stories
                    .iter()
                    .find(|s| s.id == story)
                    .and_then(|s| s.blocks.first())
                    .map(|b| b.id)
                {
                    if small_button(ui, "Edit text", &pal)
                        .on_hover_text("Or double-click the frame")
                        .clicked()
                    {
                        self.start_edit(b);
                    }
                }
            }
            ItemKind::Image {
                fit,
                scale,
                offset,
                asset,
            } => {
                ui.horizontal(|ui| {
                    for (f, l) in [
                        (Fit::Fit, "Fit"),
                        (Fit::Fill, "Fill"),
                        (Fit::Center, "Actual size"),
                    ] {
                        if chip(ui, l, *fit == f, &pal).clicked() {
                            *fit = f;
                            *scale = 1.0;
                            *offset = [0.0, 0.0];
                            changed = true;
                        }
                    }
                });
                let mut sc = *scale * 100.0;
                if ui
                    .add(
                        DragValue::new(&mut sc)
                            .range(10.0..=800.0)
                            .speed(0.5)
                            .prefix("Zoom  ")
                            .suffix(" %"),
                    )
                    .changed()
                {
                    *scale = sc / 100.0;
                    changed = true;
                }
                let fw = (ui.available_width() - 8.0) / 2.0;
                let mut ox = u.from_pt(Pt(offset[0]));
                let mut oy = u.from_pt(Pt(offset[1]));
                ui.horizontal(|ui| {
                    changed |= field(ui, "Crop X", &mut ox, u, fw).changed();
                    changed |= field(ui, "Crop Y", &mut oy, u, fw).changed();
                });
                *offset = [u.to_pt(ox).0, u.to_pt(oy).0];
                if let Some(a) = self.doc.asset(*asset) {
                    let ppi = a.width_px as f64 / (w * *scale / 72.0).max(0.01);
                    ui.label(
                        RichText::new(format!(
                            "{} × {} px · about {:.0} ppi",
                            a.width_px, a.height_px, ppi
                        ))
                        .small()
                        .color(if ppi < 200.0 {
                            pal.warn
                        } else {
                            pal.muted
                        }),
                    );
                }
            }
            ItemKind::Rect { radius } => {
                let mut rr = u.from_pt(Pt(*radius));
                let fw = (ui.available_width() - 8.0) / 2.0;
                if field(ui, "Corner", &mut rr, u, fw).changed() {
                    *radius = u.to_pt(rr).0.max(0.0);
                    changed = true;
                }
            }
            ItemKind::Line { rising } => {
                if ui
                    .checkbox(rising, "Rising (bottom-left to top-right)")
                    .changed()
                {
                    changed = true;
                }
            }
            ItemKind::Ellipse => {}
        }
        // Fill and stroke.
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let mut has_fill = it.paint.fill.is_some();
            if ui.checkbox(&mut has_fill, "Fill").changed() {
                it.paint.fill = has_fill.then_some([0xe8, 0xee, 0xf6]);
                changed = true;
            }
            if let Some(c) = &mut it.paint.fill {
                let mut col = egui::Color32::from_rgb(c[0], c[1], c[2]);
                if ui.color_edit_button_srgba(&mut col).changed() {
                    *c = [col.r(), col.g(), col.b()];
                    changed = true;
                }
            }
            let mut has_stroke = it.paint.stroke.is_some();
            if ui.checkbox(&mut has_stroke, "Stroke").changed() {
                it.paint.stroke = has_stroke.then_some([0x1a, 0x1a, 0x1a]);
                if has_stroke && it.paint.stroke_width <= 0.0 {
                    it.paint.stroke_width = 1.0;
                }
                changed = true;
            }
            if let Some(c) = &mut it.paint.stroke {
                let mut col = egui::Color32::from_rgb(c[0], c[1], c[2]);
                if ui.color_edit_button_srgba(&mut col).changed() {
                    *c = [col.r(), col.g(), col.b()];
                    changed = true;
                }
                if ui
                    .add(
                        DragValue::new(&mut it.paint.stroke_width)
                            .range(0.1..=40.0)
                            .speed(0.05)
                            .suffix(" pt"),
                    )
                    .changed()
                {
                    changed = true;
                }
            }
        });
        if changed {
            self.apply_grouped(
                "Edit item",
                &format!("item-props-{}", id.0),
                Command::SetItem(Box::new(it)),
            );
        }
        ui.add_space(6.0);
        // Text wrap (LAY-20).
        if !item.is_text() {
            use pm_model::items::Wrap;
            ui.horizontal(|ui| {
                ui.label(RichText::new("Text wrap").small().color(pal.muted));
                let mut wrap = item.wrap;
                for (w, label, tip) in [
                    (
                        Wrap::Auto,
                        "Auto",
                        "Jump over for frames, images and shapes; none for lines",
                    ),
                    (
                        Wrap::Around,
                        "Around",
                        "Text flows beside the item, on its wider side",
                    ),
                    (
                        Wrap::JumpOver,
                        "Jump",
                        "Text stops above the item and continues below",
                    ),
                    (Wrap::None, "None", "Text runs under the item"),
                ] {
                    if ui
                        .selectable_label(wrap == w, RichText::new(label).small())
                        .on_hover_text(tip)
                        .clicked()
                    {
                        wrap = w;
                    }
                }
                if wrap != item.wrap {
                    let mut it = item.clone();
                    it.wrap = wrap;
                    self.apply("Text wrap", Command::SetItem(Box::new(it)));
                }
            });
            ui.add_space(4.0);
        }
        ui.horizontal_wrapped(|ui| {
            let mut locked = item.locked;
            if ui.checkbox(&mut locked, "Lock").changed() {
                let mut it = item.clone();
                it.locked = locked;
                self.apply(
                    if locked { "Lock" } else { "Unlock" },
                    Command::SetItem(Box::new(it)),
                );
            }
            let n = self.doc.items.len();
            if small_button(ui, "Bring to front", &pal).clicked() {
                self.apply("Bring to front", Command::ReorderItem { item: id, to: n });
            }
            if small_button(ui, "Send to back", &pal).clicked() {
                self.apply("Send to back", Command::ReorderItem { item: id, to: 0 });
            }
            if small_button(ui, "Delete", &pal)
                .on_hover_text("Delete key")
                .clicked()
            {
                self.delete_selected_item();
            }
        });
    }

    // ---- design ------------------------------------------------------------

    fn design_tab(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
        self.missing_fonts_section(ui);
        if primary_button(ui, "Typeset as a book…", &pal)
            .on_hover_text(
                "Detect chapters, scene breaks and front matter, then apply a house style",
            )
            .clicked()
        {
            self.open_typeset(None);
        }
        // Notes policy (MAN-24): all footnotes or all endnotes, any time.
        if !self.doc.notes.is_empty() {
            use pm_model::doc::NoteKind;
            let foot = self
                .doc
                .notes
                .iter()
                .filter(|n| n.kind == NoteKind::Footnote)
                .count();
            let end = self.doc.notes.len() - foot;
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("Notes ({})", self.doc.notes.len()))
                        .small()
                        .color(pal.muted),
                );
                if ui
                    .selectable_label(end == 0, RichText::new("Footnotes").small())
                    .on_hover_text("At the foot of the page that cites them")
                    .clicked()
                    && end > 0
                {
                    let cmd = pm_model::edit::all_notes_as(&self.doc, NoteKind::Footnote);
                    self.apply("Notes as footnotes", cmd);
                }
                if ui
                    .selectable_label(foot == 0, RichText::new("Endnotes").small())
                    .on_hover_text("Gathered under \"Notes\" at the end of the book")
                    .clicked()
                    && foot > 0
                {
                    let cmd = pm_model::edit::all_notes_as(&self.doc, NoteKind::Endnote);
                    self.apply("Notes as endnotes", cmd);
                }
            });
        }
        if self.doc.toc.is_none()
            && self
                .doc
                .stories
                .first()
                .is_some_and(|s| s.blocks.iter().filter(|b| b.role.is_heading()).count() >= 3)
            && small_button(ui, "Add table of contents", &pal).clicked()
        {
            self.add_contents();
        }
        if !self.manuscript_report.is_empty() {
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(pal.field)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    section_title(ui, "Manuscript report", &pal);
                    for l in &self.manuscript_report {
                        ui.label(RichText::new(format!("• {l}")).small());
                    }
                    if !self.glosses.is_empty() {
                        ui.add_space(6.0);
                        section_title(ui, "Suggested glosses", &pal);
                        let mut accept = None;
                        let mut skip = None;
                        for (i, g) in self.glosses.iter().enumerate() {
                            ui.label(RichText::new(&g.term).strong().small());
                            ui.label(RichText::new(&g.definition).small());
                            ui.horizontal(|ui| {
                                if small_button(ui, "Add as footnote", &pal).clicked() {
                                    accept = Some(i);
                                }
                                if small_button(ui, "Skip", &pal).clicked() {
                                    skip = Some(i);
                                }
                            });
                        }
                        if let Some(i) = accept {
                            self.accept_gloss(i);
                        } else if let Some(i) = skip {
                            self.glosses.remove(i);
                        }
                        ui.horizontal(|ui| {
                            if small_button(ui, "All as footnotes", &pal).clicked() {
                                self.accept_all_glosses();
                            }
                            if small_button(ui, "All to a glossary", &pal).clicked() {
                                self.glosses_to_glossary();
                            }
                            if small_button(ui, "Skip all", &pal).clicked() {
                                self.glosses.clear();
                            }
                        });
                    }
                    if !self.variants.is_empty() {
                        ui.add_space(6.0);
                        section_title(ui, "Written more than one way", &pal);
                        let mut action: Option<(usize, Option<String>)> = None;
                        for (i, v) in self.variants.iter().enumerate() {
                            ui.label(RichText::new(v.line()).small());
                            ui.horizontal_wrapped(|ui| {
                                for (f, _) in &v.forms {
                                    if small_button(ui, &format!("Use {f}"), &pal).clicked() {
                                        action = Some((i, Some(f.clone())));
                                    }
                                }
                                if small_button(ui, "Ignore", &pal).clicked() {
                                    action = Some((i, None));
                                }
                            });
                        }
                        match action {
                            Some((i, Some(f))) => self.unify_variant(i, f),
                            Some((i, None)) => {
                                self.variants.remove(i);
                            }
                            None => {}
                        }
                    }
                    if self.ai.is_configured()
                        && self.job.is_none()
                        && small_button(ui, "AI: read inline meaning again", &pal).clicked()
                    {
                        self.start_understanding();
                    }
                    if small_button(ui, "Polish again", &pal)
                        .on_hover_text(
                            "Pull back chapter endings left with a line or two on a page",
                        )
                        .clicked()
                    {
                        self.polish();
                    }
                    ui.horizontal(|ui| {
                        if small_button(ui, "Undo typesetting", &pal).clicked() {
                            self.undo();
                            self.manuscript_report.clear();
                        }
                        if small_button(ui, "Dismiss", &pal).clicked() {
                            self.manuscript_report.clear();
                        }
                    });
                });
        }
        ui.add_space(12.0);
        self.review_section(ui);

        section_title(ui, "Template", &pal);
        ui.add_space(2.0);
        let current = self.doc.styles.template.clone();
        let w = (ui.available_width() - 8.0) / 2.0;
        let mut pick = None;
        egui::Grid::new("templates")
            .num_columns(2)
            .spacing(vec2(8.0, 8.0))
            .show(ui, |ui| {
                for (i, t) in templates::TEMPLATES.iter().enumerate() {
                    let on = current == *t;
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 54.0), Sense::click());
                    ui.painter().rect_filled(
                        r,
                        CornerRadius::same(8),
                        if on {
                            pal.accent_soft
                        } else if resp.hovered() {
                            pal.hover
                        } else {
                            pal.field
                        },
                    );
                    if on {
                        ui.painter().rect_stroke(
                            r,
                            CornerRadius::same(8),
                            Stroke::new(1.0, pal.accent),
                            StrokeKind::Inside,
                        );
                    }
                    template_glyph(ui, r, t, if on { pal.accent } else { pal.muted });
                    ui.painter().text(
                        r.left_bottom() + vec2(8.0, -8.0),
                        egui::Align2::LEFT_BOTTOM,
                        *t,
                        theme::medium(11.0),
                        if on { pal.accent } else { pal.text },
                    );
                    resp.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, on, *t)
                    });
                    let resp = resp.on_hover_text(templates::describe(t));
                    if resp.clicked() {
                        pick = Some(*t);
                    }
                    if i % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
        if let Some(t) = pick {
            let (setup, mut styles) = templates::apply(t, &self.doc.setup);
            styles.custom = self.doc.styles.custom.clone();
            styles.char_styles = self.doc.styles.char_styles.clone();
            self.apply(
                &format!("Template {t}"),
                Command::Batch(vec![
                    Command::SetSetup(Box::new(setup)),
                    Command::SetStyles(Box::new(styles)),
                ]),
            );
        }

        section_gap(ui, &pal);
        self.page_section(ui);
        section_gap(ui, &pal);
        self.margins_section(ui);
        section_gap(ui, &pal);
        self.columns_section(ui);
        section_gap(ui, &pal);

        section_title(ui, "Text", &pal);
        ui.add_space(2.0);
        let mut size = self.doc.styles.body.font_size.0;
        let before = size;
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
            if small_button(ui, "Fit to page", &pal)
                .on_hover_text("Choose the size for a comfortable line length")
                .clicked()
            {
                let (_, s) = templates::apply(&self.doc.styles.template, &self.doc.setup);
                size = s.body.font_size.0;
            }
        });
        if size != before && before > 0.0 {
            let styles = templates::scaled(&self.doc.styles, size / before);
            self.set_styles("Text size", "body-size", styles);
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let current = self.doc.meta.language.clone();
            let label = pm_text::lang::HYPHENATION_LANGUAGES
                .iter()
                .find(|(t, _)| current.starts_with(*t))
                .map(|(_, n)| n.to_string())
                .unwrap_or_else(|| "English".into());
            let mut pick = None;
            egui::ComboBox::from_id_salt("doc-lang")
                .width(ui.available_width())
                .selected_text(format!("Language: {label}"))
                .show_ui(ui, |ui| {
                    for (tag, name) in pm_text::lang::HYPHENATION_LANGUAGES {
                        if ui
                            .selectable_label(current.starts_with(*tag), *name)
                            .clicked()
                        {
                            pick = Some(tag.to_string());
                        }
                    }
                });
            if let Some(tag) = pick {
                let mut m = self.doc.meta.clone();
                m.language = tag;
                self.apply("Language", Command::SetMeta(Box::new(m)));
            }
        });
        if ui
            .checkbox(
                &mut self.settings.smart_quotes,
                "Smart quotes and dashes while typing",
            )
            .changed()
        {
            self.settings.save();
        }
        if ui
            .checkbox(&mut self.settings.smart_quotes_on_import, "…and on import")
            .changed()
        {
            self.settings.save();
        }
    }

    fn review_section(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
        if self.flagged.is_empty() && self.review_notes.is_empty() {
            return;
        }
        egui::Frame::new()
            .fill(pal.field)
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                section_title(ui, "Review import", &pal);
                if !self.flagged.is_empty() {
                    ui.label(
                        RichText::new(format!(
                            "{} blocks may have the wrong role — marked in amber.",
                            self.flagged.len()
                        ))
                        .small()
                        .color(pal.text),
                    );
                    ui.horizontal(|ui| {
                        if small_button(ui, "Next", &pal).clicked() {
                            let next = self.next_flagged();
                            if let Some(b) = next {
                                if let Some((p, _)) = self.layout.find_block(b) {
                                    self.canvas.scroll_to_page = Some(p);
                                }
                                self.select(Some(b));
                            }
                        }
                        if small_button(ui, "All look right", &pal).clicked() {
                            self.flagged.clear();
                        }
                    });
                }
                for n in self.review_notes.iter().take(4) {
                    ui.label(RichText::new(format!("• {n}")).small().color(pal.muted));
                }
                if !self.review_notes.is_empty()
                    && small_button(ui, "Dismiss notes", &pal).clicked()
                {
                    self.review_notes.clear();
                }
            });
        ui.add_space(12.0);
    }

    fn next_flagged(&self) -> Option<pm_model::doc::BlockId> {
        let order: Vec<_> = self
            .doc
            .stories
            .iter()
            .flat_map(|s| s.blocks.iter().map(|b| b.id))
            .filter(|b| self.flagged.contains(b))
            .collect();
        let cur = self
            .selected
            .and_then(|s| order.iter().position(|b| *b == s));
        match cur {
            Some(i) => order.get(i + 1).or(order.first()).copied(),
            None => order.first().copied(),
        }
    }

    fn page_section(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
        section_title(ui, "Page", &pal);
        ui.add_space(2.0);
        // Try another size (PAGE-11).
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for name in ["A4", "A5", "Letter", "6 × 9 in", "5 × 8 in", "A6"] {
                if let Some(p) = self.presets.iter().find(|p| p.name == name).cloned() {
                    let on = (self.doc.setup.size.width.0 - p.size().width.0).abs() < 0.5
                        && (self.doc.setup.size.height.0 - p.size().height.0).abs() < 0.5;
                    if chip(ui, name.trim_end_matches(" in"), on, &pal).clicked() && !on {
                        self.resize_to(p.size(), Some(&p));
                    }
                }
            }
        });
        ui.add_space(4.0);
        let size = self.doc.setup.size;
        let current = self
            .presets
            .iter()
            .find(|p| {
                let s = p.size();
                ((s.width.0 - size.width.0).abs() < 0.5 && (s.height.0 - size.height.0).abs() < 0.5)
                    || ((s.width.0 - size.height.0).abs() < 0.5
                        && (s.height.0 - size.width.0).abs() < 0.5)
            })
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
                    if ui
                        .selectable_label(false, format!("{}    {}", p.name, dims))
                        .clicked()
                    {
                        pick = Some(i);
                    }
                }
            });
        if let Some(i) = pick {
            let p = self.presets[i].clone();
            let landscape = size.width > size.height;
            let mut ns = p.size();
            if landscape && p.shape() == Shape::Portrait {
                ns = ns.oriented(Orientation::Landscape);
            }
            self.unit = if p.unit == Unit::In {
                Unit::In
            } else {
                Unit::Mm
            };
            self.resize_to(ns, Some(&p));
        }
        ui.add_space(4.0);
        let mut w = self.unit.from_pt(size.width);
        let mut h = self.unit.from_pt(size.height);
        let (cw, ch) = (w, h);
        ui.horizontal(|ui| {
            let fw = (ui.available_width() - 8.0) / 2.0;
            field(ui, "W", &mut w, self.unit, fw);
            field(ui, "H", &mut h, self.unit, fw);
        });
        if w != cw || h != ch {
            if let Ok(s) = PageSize::new(self.unit.to_pt(w), self.unit.to_pt(h)) {
                let mut setup = self.doc.setup.clone();
                setup.size = s;
                self.set_setup("Page size", "page-size", setup);
                self.canvas.fit_requested = true;
            }
        }
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            let portrait = size.width <= size.height;
            ui.spacing_mut().item_spacing.x = 2.0;
            if icon_button(ui, Icon::Portrait, portrait, &pal)
                .on_hover_text("Portrait")
                .clicked()
                && !portrait
            {
                self.resize_to(size.oriented(Orientation::Portrait), None);
            }
            if icon_button(
                ui,
                Icon::Landscape,
                !portrait && size.width != size.height,
                &pal,
            )
            .on_hover_text("Landscape")
            .clicked()
                && portrait
                && size.width != size.height
            {
                self.resize_to(size.oriented(Orientation::Landscape), None);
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
            let mut s = self.doc.setup.clone();
            s.facing_pages = facing;
            self.set_setup("Facing pages", "facing", s);
            self.history.close_group();
            self.canvas.fit_requested = true;
        }
        if self.doc.setup.facing_pages {
            ui.horizontal(|ui| {
                hint(ui, "Binding", &pal);
                use pm_model::page::Binding;
                for (b, l) in [
                    (Binding::Left, "Left (most books)"),
                    (Binding::Right, "Right"),
                ] {
                    if chip(ui, l, self.doc.setup.binding == b, &pal).clicked()
                        && self.doc.setup.binding != b
                    {
                        let mut s = self.doc.setup.clone();
                        s.binding = b;
                        self.set_setup("Binding", "binding", s);
                        self.history.close_group();
                    }
                }
            });
        }
        // Save the current size as a custom preset (PAGE-09).
        let size = self.doc.setup.size;
        let is_preset = self.presets.iter().any(|p| {
            let s = p.size();
            (s.width.0 - size.width.0).abs() < 0.5 && (s.height.0 - size.height.0).abs() < 0.5
        });
        if !is_preset {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.preset_name)
                        .hint_text("Name this size")
                        .desired_width(140.0),
                );
                if small_button(ui, "Save size", &pal).clicked()
                    && !self.preset_name.trim().is_empty()
                {
                    self.save_custom_preset();
                }
            });
        }
    }

    /// Change the page size and re-fit the template's margins and text size (LAY-11, LAY-13).
    fn resize_to(&mut self, size: PageSize, preset: Option<&pm_model::page::Preset>) {
        let mut base = self.doc.setup.clone();
        base.size = size;
        if let Some(p) = preset {
            base.bleed = PageSetup::for_preset(p).bleed;
        }
        let template = self.doc.styles.template.clone();
        let (mut setup, fresh) = templates::apply(&template, &base);
        setup.facing_pages = self.doc.setup.facing_pages;
        let factor = fresh.body.font_size.0 / self.doc.styles.body.font_size.0.max(1.0);
        let styles = templates::scaled(&self.doc.styles, factor);
        self.history.close_group();
        self.apply(
            "Page size",
            Command::Batch(vec![
                Command::SetSetup(Box::new(setup)),
                Command::SetStyles(Box::new(styles)),
            ]),
        );
        self.canvas.fit_requested = true;
    }

    fn margins_section(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
        section_title(ui, "Margins", &pal);
        ui.add_space(2.0);
        let facing = self.doc.setup.facing_pages;
        let m = self.doc.setup.margins;
        let mut vals = [m.top, m.bottom, m.left, m.right].map(|v| self.unit.from_pt(v));
        let before = vals;
        let labels = if facing {
            ["Top", "Bottom", "Inside", "Outside"]
        } else {
            ["Top", "Bottom", "Left", "Right"]
        };
        ui.horizontal(|ui| {
            if chip(ui, "Link all four", self.margins_linked, &pal)
                .on_hover_text("Change all margins together")
                .clicked()
            {
                self.margins_linked = !self.margins_linked;
            }
        });
        egui::Grid::new("margins")
            .num_columns(2)
            .spacing(vec2(8.0, 6.0))
            .show(ui, |ui| {
                let fw = (ui.available_width() - 8.0) / 2.0;
                for k in 0..4 {
                    field(ui, labels[k], &mut vals[k], self.unit, fw);
                    if k % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
        if vals != before {
            if self.margins_linked {
                if let Some(k) = (0..4).find(|&k| vals[k] != before[k]) {
                    vals = [vals[k]; 4];
                }
            }
            let [t, b, l, r] = vals.map(|v| self.unit.to_pt(v.max(0.0)));
            let mut s = self.doc.setup.clone();
            s.margins = Insets {
                top: t,
                bottom: b,
                left: l,
                right: r,
            };
            self.set_setup("Margins", "margins", s);
        }
    }

    fn columns_section(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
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
            field(ui, "Gap", &mut gutter, self.unit, fw);
        });
        if cols != c0 || gutter != g0 {
            let mut s = self.doc.setup.clone();
            s.columns = cols.round().clamp(1.0, 8.0) as u32;
            s.gutter = self.unit.to_pt(gutter.max(0.0));
            self.set_setup("Columns", "columns", s);
        }
        ui.add_space(8.0);
        section_title(ui, "Bleed", &pal);
        ui.add_space(2.0);
        let bl = self.doc.setup.bleed;
        let uniform = bl.top == bl.bottom && bl.top == bl.left && bl.top == bl.right;
        let mut per_side = self.bleed_per_side || !uniform;
        ui.horizontal(|ui| {
            if chip(ui, "Per side", per_side, &pal).clicked() {
                self.bleed_per_side = !per_side;
                per_side = !per_side;
            }
        });
        let mut vals = [bl.top, bl.bottom, bl.left, bl.right].map(|v| self.unit.from_pt(v));
        let before = vals;
        let fw = (ui.available_width() - 8.0) / 2.0;
        if per_side {
            egui::Grid::new("bleed")
                .num_columns(2)
                .spacing(vec2(8.0, 6.0))
                .show(ui, |ui| {
                    for (k, l) in ["Top", "Bottom", "Inside", "Outside"].iter().enumerate() {
                        field(ui, l, &mut vals[k], self.unit, fw);
                        if k % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
        } else {
            ui.horizontal(|ui| {
                if field(ui, "All", &mut vals[0], self.unit, fw).changed() {
                    vals = [vals[0]; 4];
                }
            });
        }
        if vals != before {
            let [t, b, l, r] = vals.map(|v| self.unit.to_pt(v.max(0.0)));
            let mut s = self.doc.setup.clone();
            s.bleed = Insets {
                top: t,
                bottom: b,
                left: l,
                right: r,
            };
            self.set_setup("Bleed", "bleed", s);
        }
        ui.add_space(6.0);
        section_title(ui, "Slug", &pal);
        hint(
            ui,
            "Space outside the bleed for printer notes; exported with crop marks.",
            &pal,
        );
        let mut slug = self.unit.from_pt(self.doc.setup.slug.top);
        let s0 = slug;
        ui.horizontal(|ui| {
            field(ui, "All", &mut slug, self.unit, fw);
        });
        if slug != s0 {
            let mut s = self.doc.setup.clone();
            s.slug = Insets::uniform(self.unit.to_pt(slug.max(0.0)));
            self.set_setup("Slug", "slug", s);
        }
    }

    // ---- styles ------------------------------------------------------------

    fn styles_tab(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
        section_title(ui, "Paragraph styles", &pal);
        hint(
            ui,
            "Change a style and every paragraph using it updates.",
            &pal,
        );
        ui.add_space(4.0);
        let customs: Vec<String> = self
            .doc
            .styles
            .custom
            .iter()
            .map(|s| s.name.clone())
            .collect();
        let n = 13 + customs.len();
        if self.style_target >= n {
            self.style_target = 0;
        }
        for i in 0..n {
            let name = if i < 13 {
                STYLE_SLOTS[i].to_string()
            } else {
                customs[i - 13].clone()
            };
            let on = self.style_target == i;
            let (r, resp) =
                ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
            if on {
                ui.painter()
                    .rect_filled(r, CornerRadius::same(5), pal.accent_soft);
            } else if resp.hovered() {
                ui.painter()
                    .rect_filled(r, CornerRadius::same(5), pal.hover);
            }
            let st = {
                let mut s = self.doc.styles.clone();
                slot_mut(&mut s, i).cloned()
            };
            ui.painter().text(
                r.left_center() + vec2(8.0, 0.0),
                egui::Align2::LEFT_CENTER,
                &name,
                if on {
                    theme::medium(11.5)
                } else {
                    egui::FontId::proportional(11.5)
                },
                if on { pal.accent } else { pal.text },
            );
            if let Some(st) = st {
                ui.painter().text(
                    r.right_center() - vec2(8.0, 0.0),
                    egui::Align2::RIGHT_CENTER,
                    format!("{:.1} / {:.1}", st.font_size.0, st.leading.0),
                    egui::FontId::proportional(10.5),
                    pal.muted,
                );
            }
            if resp.clicked() {
                self.style_target = i;
            }
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if small_button(ui, "New style", &pal)
                .on_hover_text("A named style based on the selected paragraph")
                .clicked()
            {
                let base = self
                    .selected
                    .and_then(|id| self.doc.block(id))
                    .map(|b| self.doc.styles.for_block(b).clone())
                    .unwrap_or_else(|| self.doc.styles.body.clone());
                let mut s = self.doc.styles.clone();
                let mut k = s.custom.len() + 1;
                while s.custom.iter().any(|c| c.name == format!("Style {k}")) {
                    k += 1;
                }
                s.custom.push(NamedStyle {
                    name: format!("Style {k}"),
                    based_on: None,
                    next: None,
                    style: base,
                });
                self.style_target = 13 + s.custom.len() - 1;
                self.apply("New style", Command::SetStyles(Box::new(s)));
            }
            if self.style_target >= 13 && small_button(ui, "Delete style", &pal).clicked() {
                let mut s = self.doc.styles.clone();
                let name = s.custom.remove(self.style_target - 13).name;
                let mut cmds = vec![Command::SetStyles(Box::new(s))];
                for b in self.doc.stories.iter().flat_map(|st| st.blocks.iter()) {
                    if b.style.as_deref() == Some(&name) {
                        cmds.push(Command::SetBlockStyle {
                            block: b.id,
                            style: None,
                        });
                    }
                }
                self.style_target = 0;
                self.apply("Delete style", Command::Batch(cmds));
            }
        });
        section_gap(ui, &pal);
        self.char_styles_section(ui);
        section_gap(ui, &pal);
        section_title(
            ui,
            &format!(
                "Edit “{}”",
                if self.style_target < 13 {
                    STYLE_SLOTS[self.style_target].to_string()
                } else {
                    customs
                        .get(self.style_target - 13)
                        .cloned()
                        .unwrap_or_default()
                }
            ),
            &pal,
        );
        ui.add_space(4.0);
        let mut sheet = self.doc.styles.clone();
        let target = self.style_target;
        if target >= 13 {
            let mut name = sheet.custom[target - 13].name.clone();
            if ui
                .add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY))
                .changed()
                && !name.trim().is_empty()
            {
                let old = sheet.custom[target - 13].name.clone();
                sheet.custom[target - 13].name = name.clone();
                let mut cmds = vec![Command::SetStyles(Box::new(sheet.clone()))];
                for b in self.doc.stories.iter().flat_map(|st| st.blocks.iter()) {
                    if b.style.as_deref() == Some(&old) {
                        cmds.push(Command::SetBlockStyle {
                            block: b.id,
                            style: Some(name.clone()),
                        });
                    }
                }
                self.apply_grouped(
                    "Rename style",
                    &format!("rename-{target}"),
                    Command::Batch(cmds),
                );
                return;
            }
        }
        let Some(st) = slot_mut(&mut sheet, target) else {
            return;
        };
        let before = st.clone();
        let fonts = self.font_list();
        let mut search = std::mem::take(&mut self.font_search);
        style_editor(ui, st, &pal, &fonts, &mut search);
        self.font_search = search;
        if *st != before {
            self.set_styles("Edit style", &format!("style-{target}"), sheet);
        }
    }

    /// Character styles (STY-01): applied to selected text in the editor.
    fn char_styles_section(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
        section_title(ui, "Character styles", &pal);
        hint(
            ui,
            "Select text while editing and pick a character style in the editor bar.",
            &pal,
        );
        ui.add_space(4.0);
        let mut sheet = self.doc.styles.clone();
        let mut changed = false;
        let mut remove = None;
        let fonts = self.font_list();
        let mut search = std::mem::take(&mut self.font_search);
        for (i, cs) in sheet.char_styles.iter_mut().enumerate() {
            let before_font = cs.family_name.clone();
            egui::Frame::new()
                .fill(pal.field)
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let mut name = cs.name.clone();
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut name)
                                    .desired_width(ui.available_width() - 30.0),
                            )
                            .changed()
                            && !name.trim().is_empty()
                        {
                            cs.name = name;
                            changed = true;
                        }
                        if ui.small_button("×").on_hover_text("Delete style").clicked() {
                            remove = Some(i);
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        let mut tri = |ui: &mut Ui, label: &str, v: &mut Option<bool>| {
                            let on = *v == Some(true);
                            if chip(ui, label, on, &pal)
                                .on_hover_text("Click to toggle; style leaves it alone when off")
                                .clicked()
                            {
                                *v = if on { None } else { Some(true) };
                                changed = true;
                            }
                        };
                        tri(ui, "Bold", &mut cs.bold);
                        tri(ui, "Italic", &mut cs.italic);
                        tri(ui, "Small caps", &mut cs.small_caps);
                        for (f, l) in [
                            (Family::Serif, "Serif"),
                            (Family::Sans, "Sans"),
                            (Family::Mono, "Mono"),
                        ] {
                            let on = cs.family == Some(f);
                            if chip(ui, l, on, &pal).clicked() {
                                cs.family = if on { None } else { Some(f) };
                                changed = true;
                            }
                        }
                    });
                    font_picker(
                        ui,
                        &format!("cs-font-{i}"),
                        &mut cs.family_name,
                        &fonts,
                        &mut search,
                        &pal,
                    );
                    if cs.family_name != before_font {
                        changed = true;
                    }
                    ui.horizontal(|ui| {
                        let mut has_color = cs.color.is_some();
                        if ui.checkbox(&mut has_color, "Colour").changed() {
                            cs.color = has_color.then_some([0x1a, 0x5f, 0xb4]);
                            changed = true;
                        }
                        if let Some(c) = &mut cs.color {
                            let mut col = egui::Color32::from_rgb(c[0], c[1], c[2]);
                            if ui.color_edit_button_srgba(&mut col).changed() {
                                *c = [col.r(), col.g(), col.b()];
                                changed = true;
                            }
                        }
                        let mut tr = cs.tracking.unwrap_or(0.0) as f64;
                        if ui
                            .add(
                                DragValue::new(&mut tr)
                                    .range(-200.0..=1000.0)
                                    .speed(1.0)
                                    .prefix("Track ")
                                    .suffix("‰"),
                            )
                            .on_hover_text("Tracking in thousandths of an em")
                            .changed()
                        {
                            cs.tracking = (tr.abs() > 0.01).then_some(tr as f32);
                            changed = true;
                        }
                        let mut bs = cs.baseline_shift.unwrap_or(0.0) as f64;
                        if ui
                            .add(
                                DragValue::new(&mut bs)
                                    .range(-50.0..=50.0)
                                    .speed(0.1)
                                    .prefix("Shift ")
                                    .suffix(" pt"),
                            )
                            .on_hover_text("Baseline shift")
                            .changed()
                        {
                            cs.baseline_shift = (bs.abs() > 0.001).then_some(bs as f32);
                            changed = true;
                        }
                        let mut scale = cs.scale.unwrap_or(1.0) as f64 * 100.0;
                        if ui
                            .add(
                                DragValue::new(&mut scale)
                                    .range(30.0..=300.0)
                                    .speed(0.5)
                                    .prefix("Size ")
                                    .suffix(" %"),
                            )
                            .changed()
                        {
                            cs.scale =
                                ((scale - 100.0).abs() > 0.01).then_some((scale / 100.0) as f32);
                            changed = true;
                        }
                    });
                });
            ui.add_space(4.0);
        }
        self.font_search = search;
        if let Some(i) = remove {
            let name = sheet.char_styles.remove(i).name;
            let mut cmds = vec![Command::SetStyles(Box::new(sheet.clone()))];
            for b in self.doc.stories.iter().flat_map(|st| st.blocks.iter()) {
                if b.runs
                    .iter()
                    .any(|r| r.char_style.as_deref() == Some(&name))
                {
                    let mut nb = b.clone();
                    for r in &mut nb.runs {
                        if r.char_style.as_deref() == Some(&name) {
                            r.char_style = None;
                        }
                    }
                    cmds.push(Command::ReplaceBlock {
                        block: Box::new(nb),
                    });
                }
            }
            self.apply("Delete character style", Command::Batch(cmds));
            return;
        }
        if changed {
            self.set_styles("Edit character style", "char-style", sheet);
        }
        if small_button(ui, "New character style", &pal).clicked() {
            let mut s = self.doc.styles.clone();
            let mut k = s.char_styles.len() + 1;
            while s
                .char_styles
                .iter()
                .any(|c| c.name == format!("Character {k}"))
            {
                k += 1;
            }
            s.char_styles.push(pm_model::doc::CharStyle {
                name: format!("Character {k}"),
                italic: Some(true),
                ..Default::default()
            });
            self.apply("New character style", Command::SetStyles(Box::new(s)));
        }
    }

    // ---- AI ------------------------------------------------------------------

    fn ai_tab(&mut self, ui: &mut Ui) {
        let pal = *self.palette();
        if !self.ai.is_configured() {
            section_title(ui, "Connect Claude", &pal);
            hint(ui, "AI understands imported documents (headings, lists, reading order, captions) and edits layouts on request. Paste an Anthropic API key — it is stored in your system's credential manager, never in files.", &pal);
            ui.add_space(6.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.key_input)
                    .password(true)
                    .hint_text("sk-ant-…")
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(4.0);
            if primary_button(ui, "Save key", &pal).clicked() && !self.key_input.trim().is_empty() {
                let key = pm_ai::ApiKey::new(self.key_input.trim());
                match pm_ai::keys::store_api_key(&key) {
                    Ok(()) => self.notify("API key saved to the credential manager"),
                    Err(e) => self.notify(format!(
                        "Could not store the key ({e}); using it for this session only"
                    )),
                }
                self.ai.api_key = Some(key);
                self.key_input.clear();
            }
            section_gap(ui, &pal);
            hint(ui, "Without a key, imports use rules only (good for Word and Markdown, less accurate for complex PDFs). Layout suggestions still work.", &pal);
            section_gap(ui, &pal);
            self.ai_actions(ui, false);
            return;
        }

        // Proposed changes waiting for review (AI-02).
        if let Some(turn) = &self.proposal {
            let changes = turn.changes.clone();
            egui::Frame::new()
                .fill(pal.accent_soft)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    section_title(ui, "Proposed changes", &pal);
                    for c in changes.iter().take(12) {
                        ui.label(RichText::new(format!("• {c}")).small());
                    }
                    if changes.len() > 12 {
                        hint(ui, &format!("…and {} more", changes.len() - 12), &pal);
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if primary_button(ui, "Apply", &pal).clicked() {
                            self.accept_proposal();
                        }
                        if small_button(ui, "Discard", &pal).clicked() {
                            self.reject_proposal();
                        }
                    });
                    hint(ui, "Applied changes are one undo step.", &pal);
                });
            ui.add_space(10.0);
        }

        section_title(ui, "Assistant", &pal);
        ui.add_space(4.0);
        let transcript = self.conversation.transcript();
        if transcript.is_empty() {
            hint(ui, "Ask for anything: “make this a 6×9 novel”, “turn the bold one-liners into headings”, “fix the widows on page 4”.", &pal);
        }
        for (user, text) in transcript.iter().rev().take(10).rev() {
            let fill = if *user { pal.field } else { pal.panel };
            egui::Frame::new()
                .fill(fill)
                .stroke(Stroke::new(1.0, pal.border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(if *user { "You" } else { "Claude" })
                            .small()
                            .color(pal.muted),
                    );
                    ui.label(RichText::new(text).size(11.5));
                });
            ui.add_space(4.0);
        }
        let busy = self.job.is_some();
        let resp = ui.add(
            egui::TextEdit::multiline(&mut self.chat_input)
                .hint_text("Message the assistant…")
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );
        let enter =
            resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
        ui.horizontal(|ui| {
            if (primary_button(ui, "Send", &pal).clicked() || enter) && !busy {
                let msg = std::mem::take(&mut self.chat_input);
                self.send_to_assistant(msg.trim().to_string());
            }
            if !transcript.is_empty() && small_button(ui, "New chat", &pal).clicked() {
                self.conversation.clear();
            }
            if busy {
                ui.add(egui::Spinner::new().size(14.0).color(pal.accent));
                if let Some(j) = &self.job {
                    if small_button(ui, "Stop", &pal).clicked() {
                        j.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            }
        });
        section_gap(ui, &pal);
        self.ai_actions(ui, true);
        section_gap(ui, &pal);
        section_title(ui, "Settings", &pal);
        if ui
            .checkbox(
                &mut self.settings.ai_on_import,
                "Understand structure on import",
            )
            .changed()
        {
            self.settings.save();
        }
        if ui
            .checkbox(&mut self.settings.ask_before_sending, "Ask before sending")
            .on_hover_text("Show exactly what will be sent before each AI structure pass")
            .changed()
        {
            self.ai.ask_before_sending = self.settings.ask_before_sending;
            self.settings.save();
        }
        let mut cap = self.settings.monthly_cap_usd.unwrap_or(0.0);
        if ui
            .add(
                DragValue::new(&mut cap)
                    .range(0.0..=1000.0)
                    .prefix("Monthly cap  $")
                    .speed(0.5),
            )
            .changed()
        {
            self.settings.monthly_cap_usd = (cap > 0.0).then_some(cap);
            self.ai.monthly_cap_usd = self.settings.monthly_cap_usd;
            self.settings.save();
        }
        hint(
            ui,
            &format!(
                "This month: ${:.2} over {} calls",
                self.spend.usd, self.spend.calls
            ),
            &pal,
        );
        if let Some(masked) = self.ai.api_key.as_ref().map(|k| k.masked()) {
            ui.horizontal(|ui| {
                hint(ui, &format!("Key {masked}"), &pal);
                if ui.link(RichText::new("Remove").small()).clicked() {
                    let _ = pm_ai::keys::delete_api_key();
                    self.ai.api_key = None;
                }
            });
        }
    }

    fn ai_actions(&mut self, ui: &mut Ui, with_ai: bool) {
        let pal = *self.palette();
        section_title(ui, "Quick actions", &pal);
        ui.add_space(2.0);
        if small_button(ui, "Suggest a layout for this page size", &pal)
            .on_hover_text("Template, text size, margins and columns (AI-04)")
            .clicked()
        {
            self.suggest_layout();
        }
        if !with_ai {
            return;
        }
        if small_button(ui, "Re-detect structure with AI", &pal).clicked() {
            if self.ai.ask_before_sending {
                let p = pm_ai::privacy_summary(
                    &self.doc,
                    &self.report.clone().unwrap_or_default(),
                    &self.ai,
                );
                let est = pm_ai::estimate(
                    &self.doc,
                    &self.report.clone().unwrap_or_default(),
                    &self.ai,
                );
                let ok = matches!(
                    rfd::MessageDialog::new()
                        .set_title("Send to Claude?")
                        .set_description(format!("{}\n\nEstimated cost: ${:.3}", p.text, est.usd))
                        .set_buttons(rfd::MessageButtons::OkCancel)
                        .show(),
                    rfd::MessageDialogResult::Ok
                );
                if ok {
                    self.run_semantic_pass();
                }
            } else {
                self.run_semantic_pass();
            }
        }
        ui.horizontal(|ui| {
            if small_button(ui, "Fix overset", &pal).clicked() {
                self.send_to_assistant("Text is overflowing or close to it. Adjust the layout so all text fits nicely, preferring style changes over deleting content.".into());
            }
            if small_button(ui, "Tidy widows", &pal).clicked() {
                self.send_to_assistant("Find widows, orphans and stranded headings and fix them with the smallest style or spacing changes.".into());
            }
        });
        if let Some(id) = self.selected {
            if small_button(ui, "Check the selected block's role", &pal).clicked() {
                self.send_to_assistant(format!("Look at block {} and its neighbours. Is its role right? Fix the heading level or role if not.", id.0));
            }
        }
    }
}

fn area_width(app: &App, id: pm_model::doc::BlockId) -> f64 {
    app.layout
        .pages
        .iter()
        .flat_map(|p| p.images.iter().zip(std::iter::repeat(p)))
        .find(|(im, p)| {
            p.blocks
                .iter()
                .any(|b| b.block == id && b.rect.contains(im.rect.x + 1.0, im.rect.y + 1.0))
        })
        .map(|(im, _)| im.rect.w)
        .unwrap_or(300.0)
}

/// A tiny schematic of each template for the picker.
fn template_glyph(ui: &Ui, r: egui::Rect, name: &str, c: egui::Color32) {
    let p = ui.painter();
    let page = egui::Rect::from_min_size(r.right_top() + vec2(-30.0, 8.0), vec2(22.0, 30.0));
    p.rect_stroke(
        page,
        CornerRadius::same(2),
        Stroke::new(1.0, c),
        StrokeKind::Inside,
    );
    let s = Stroke::new(1.0, c.gamma_multiply(0.7));
    let inner = page.shrink(4.0);
    let cols = match name {
        "Newsletter" => 2,
        _ => 1,
    };
    let cw = (inner.width() - (cols - 1) as f32 * 2.0) / cols as f32;
    for k in 0..cols {
        let x0 = inner.min.x + k as f32 * (cw + 2.0);
        let mut y = inner.min.y + if name == "Report" { 4.0 } else { 2.0 };
        if k == 0 && name != "Book" {
            p.line_segment(
                [
                    egui::pos2(x0, inner.min.y + 1.0),
                    egui::pos2(x0 + cw * 0.7, inner.min.y + 1.0),
                ],
                Stroke::new(2.0, c),
            );
        }
        while y < inner.max.y {
            p.line_segment([egui::pos2(x0, y), egui::pos2(x0 + cw, y)], s);
            y += 3.0;
        }
    }
}

fn style_editor(
    ui: &mut Ui,
    st: &mut ParagraphStyle,
    pal: &crate::theme::Palette,
    fonts: &[String],
    search: &mut String,
) {
    font_picker(ui, "para-font", &mut st.family_name, fonts, search, pal);
    ui.horizontal(|ui| {
        for (f, l) in [
            (Family::Serif, "Serif"),
            (Family::Sans, "Sans"),
            (Family::Mono, "Mono"),
        ] {
            if chip(ui, l, st.family == f, pal).clicked() {
                st.family = f;
            }
        }
    });
    ui.add_space(4.0);
    let fw = (ui.available_width() - 8.0) / 2.0;
    egui::Grid::new("style-fields")
        .num_columns(2)
        .spacing(vec2(8.0, 6.0))
        .show(ui, |ui| {
            let old = st.font_size.0;
            pt_field(ui, "Size", &mut st.font_size, fw, 144.0);
            if st.font_size.0 != old && old > 0.0 {
                st.leading = Pt(st.leading.0 * st.font_size.0 / old);
            }
            pt_field(ui, "Leading", &mut st.leading, fw, 200.0);
            ui.end_row();
            pt_field(ui, "Before", &mut st.space_before, fw, 200.0);
            pt_field(ui, "After", &mut st.space_after, fw, 200.0);
            ui.end_row();
            pt_field(ui, "Indent", &mut st.first_line_indent, fw, 200.0);
            pt_field(ui, "Left", &mut st.left_indent, fw, 400.0);
            ui.end_row();
        });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        for (a, l) in [
            (TAlign::Left, "Left"),
            (TAlign::Justify, "Justify"),
            (TAlign::Center, "Centre"),
            (TAlign::Right, "Right"),
        ] {
            if chip(ui, l, st.align == a, pal).clicked() {
                st.align = a;
            }
        }
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut st.bold, "Bold");
        ui.checkbox(&mut st.italic, "Italic");
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut st.hyphenate, "Hyphenate");
        ui.checkbox(&mut st.keep_with_next, "Keep with next");
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut st.keep_together, "Keep lines together");
        ui.checkbox(&mut st.break_before, "New page");
    });
    ui.horizontal(|ui| {
        let mut tr = st.tracking as f64;
        if ui
            .add(
                DragValue::new(&mut tr)
                    .range(-200.0..=1000.0)
                    .speed(1.0)
                    .prefix("Tracking  ")
                    .suffix(" /1000 em"),
            )
            .on_hover_text("Letter spacing (TYPO-02)")
            .changed()
        {
            st.tracking = tr as f32;
        }
    });
    ui.horizontal(|ui| {
        let current = st.language.clone().unwrap_or_default();
        let label = if current.is_empty() {
            "Document language".to_string()
        } else {
            pm_text::lang::HYPHENATION_LANGUAGES
                .iter()
                .find(|(t, _)| *t == current)
                .map(|(_, n)| n.to_string())
                .unwrap_or(current.clone())
        };
        egui::ComboBox::from_id_salt("para-lang")
            .width(150.0)
            .selected_text(label)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(current.is_empty(), "Document language")
                    .clicked()
                {
                    st.language = None;
                }
                for (tag, name) in pm_text::lang::HYPHENATION_LANGUAGES {
                    if ui.selectable_label(current == *tag, *name).clicked() {
                        st.language = Some(tag.to_string());
                    }
                }
            });
        ui.checkbox(&mut st.oldstyle_figures, "Old-style figures");
    });
    tab_editor(ui, st, pal);
    let mut c = egui::Color32::from_rgb(st.color[0], st.color[1], st.color[2]);
    ui.horizontal(|ui| {
        if ui.color_edit_button_srgba(&mut c).changed() {
            st.color = [c.r(), c.g(), c.b()];
        }
        hint(ui, "Colour", pal);
    });
}

/// Searchable font family picker; `None` = the style's generic family.
fn font_picker(
    ui: &mut Ui,
    id: &str,
    value: &mut Option<String>,
    fonts: &[String],
    search: &mut String,
    pal: &crate::theme::Palette,
) {
    let label = value.clone().unwrap_or_else(|| "Template font".into());
    egui::ComboBox::from_id_salt(id)
        .width(ui.available_width())
        .height(360.0)
        .selected_text(label)
        .show_ui(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(search)
                    .hint_text("Search fonts")
                    .desired_width(f32::INFINITY),
            );
            if ui
                .selectable_label(value.is_none(), "Template font")
                .clicked()
            {
                *value = None;
            }
            let q = search.to_lowercase();
            let mut shown = 0;
            for f in fonts
                .iter()
                .filter(|f| q.is_empty() || f.to_lowercase().contains(&q))
            {
                if ui
                    .selectable_label(value.as_deref() == Some(f.as_str()), f)
                    .clicked()
                {
                    *value = Some(f.clone());
                }
                shown += 1;
                if shown > 300 {
                    break;
                }
            }
            if fonts.len() <= 3 {
                ui.label(
                    RichText::new("Scanning installed fonts…")
                        .small()
                        .color(pal.muted),
                );
            }
        });
}

/// Tab stops with alignment and leaders (TYPO-06).
fn tab_editor(ui: &mut Ui, st: &mut ParagraphStyle, pal: &crate::theme::Palette) {
    use pm_model::doc::{TabAlign, TabLeader, TabStop};
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Tabs").small().color(pal.muted));
        if ui.small_button("+ Add").clicked() {
            let next = st.tabs.last().map(|t| t.position.0 + 72.0).unwrap_or(72.0);
            st.tabs.push(TabStop {
                position: Pt(next),
                align: TabAlign::Left,
                leader: TabLeader::None,
                decimal: None,
            });
        }
        if st.tabs.is_empty() {
            ui.label(RichText::new("every ½ in").small().color(pal.faint));
        }
    });
    let mut remove = None;
    for (i, t) in st.tabs.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let mut p = t.position.0;
            if ui
                .add(
                    DragValue::new(&mut p)
                        .range(0.0..=2000.0)
                        .speed(0.5)
                        .suffix(" pt"),
                )
                .changed()
            {
                t.position = Pt(p);
            }
            for (a, l) in [
                (TabAlign::Left, "L"),
                (TabAlign::Center, "C"),
                (TabAlign::Right, "R"),
                (TabAlign::Decimal, "."),
            ] {
                if chip(ui, l, t.align == a, pal)
                    .on_hover_text(format!("{a:?} tab"))
                    .clicked()
                {
                    t.align = a;
                }
            }
            for (ld, l) in [
                (TabLeader::None, "—"),
                (TabLeader::Dots, "…"),
                (TabLeader::Dashes, "--"),
                (TabLeader::Underline, "_"),
            ] {
                if chip(ui, l, t.leader == ld, pal)
                    .on_hover_text(format!("Leader: {ld:?}"))
                    .clicked()
                {
                    t.leader = ld;
                }
            }
            if ui.small_button("×").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        st.tabs.remove(i);
    }
}
