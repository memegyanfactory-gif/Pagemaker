//! Small, quiet widgets shared by the panels.

use eframe::egui::{
    self, pos2, vec2, Color32, CornerRadius, DragValue, RichText, Sense, Stroke, StrokeKind, Ui,
};
use pm_model::units::{Pt, Unit};

use crate::theme::{self, Palette};

pub fn section_title(ui: &mut Ui, text: &str, pal: &Palette) {
    ui.label(
        RichText::new(text)
            .font(theme::medium(11.5))
            .color(pal.text),
    );
}

pub fn hint(ui: &mut Ui, text: &str, pal: &Palette) {
    ui.label(RichText::new(text).small().color(pal.muted));
}

pub fn divider(ui: &mut Ui, pal: &Palette) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().line_segment(
        [r.left_center(), r.right_center()],
        Stroke::new(1.0, pal.border),
    );
}

/// Section spacing: air, hairline, air.
pub fn section_gap(ui: &mut Ui, pal: &Palette) {
    ui.add_space(14.0);
    divider(ui, pal);
    ui.add_space(10.0);
}

/// A compact numeric field with a muted label inside, like a design tool.
pub fn field(ui: &mut Ui, label: &str, value: &mut f64, unit: Unit, width: f32) -> egui::Response {
    let decimals = match unit {
        Unit::In => 3,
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
            .suffix(format!(" {unit}"))
            // Type any unit: "6in", "148 mm", "36p0", "2cm" (PAGE-04).
            .custom_parser(move |t| {
                let t = t.trim();
                if let Ok(v) = t.parse::<f64>() {
                    return Some(v);
                }
                pm_model::units::parse_length(t, unit)
                    .ok()
                    .map(|p| unit.from_pt(p))
            }),
    )
}

/// A points field (type sizes, spacing).
pub fn pt_field(ui: &mut Ui, label: &str, value: &mut Pt, width: f32, max: f64) -> egui::Response {
    let mut v = value.0;
    let r = ui.add_sized(
        vec2(width, 26.0),
        DragValue::new(&mut v)
            .speed(0.1)
            .range(0.0..=max)
            .max_decimals(2)
            .prefix(format!("{label}  "))
            .suffix(" pt"),
    );
    if v != value.0 {
        *value = Pt(v);
    }
    r
}

pub fn describe_size(w: Pt, h: Pt, unit: Unit) -> String {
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

pub fn trim(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

pub fn primary_button(ui: &mut Ui, text: &str, pal: &Palette) -> egui::Response {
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

/// Neutral button sized to its text.
pub fn small_button(ui: &mut Ui, text: &str, pal: &Palette) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(text).color(pal.text))
            .fill(pal.field)
            .corner_radius(CornerRadius::same(6))
            .min_size(vec2(0.0, 26.0)),
    )
}

pub fn chip(ui: &mut Ui, text: &str, on: bool, pal: &Palette) -> egui::Response {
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

/// Segmented tab strip; returns the clicked index.
pub fn tabs(ui: &mut Ui, labels: &[&str], current: usize, pal: &Palette) -> Option<usize> {
    let mut clicked = None;
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(7), pal.field);
    let n = labels.len() as f32;
    let tw = (w - 4.0) / n;
    for (i, l) in labels.iter().enumerate() {
        let r = egui::Rect::from_min_size(
            pos2(rect.min.x + 2.0 + i as f32 * tw, rect.min.y + 2.0),
            vec2(tw, 24.0),
        );
        let resp = ui.interact(r, ui.scope_id().with(("tab", l)), Sense::click());
        if i == current {
            ui.painter()
                .rect_filled(r, CornerRadius::same(6), pal.panel);
            ui.painter().rect_stroke(
                r,
                CornerRadius::same(6),
                Stroke::new(1.0, pal.border),
                StrokeKind::Inside,
            );
        } else if resp.hovered() {
            ui.painter()
                .rect_filled(r, CornerRadius::same(6), pal.hover);
        }
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            *l,
            theme::medium(11.5),
            if i == current { pal.text } else { pal.muted },
        );
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, i == current, *l));
        if resp.clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

#[derive(Debug, Clone, Copy)]
pub enum Icon {
    Pointer,
    Text,
    Hand,
    Portrait,
    Landscape,
    Undo,
    Redo,
    Sparkle,
    Frame,
    Square,
    Circle,
    Slash,
}

pub fn icon_button(ui: &mut Ui, icon: Icon, on: bool, pal: &Palette) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(32.0, 28.0), Sense::click());
    let p = ui.painter();
    if on {
        p.rect_filled(rect, CornerRadius::same(6), pal.accent_soft);
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(6), pal.hover);
    }
    let c = if on { pal.accent } else { pal.text };
    draw_icon(p, icon, rect.center(), c);
    resp
}

pub fn draw_icon(p: &egui::Painter, icon: Icon, m: egui::Pos2, c: Color32) {
    let s = Stroke::new(1.3, c);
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
        Icon::Undo | Icon::Redo => {
            let dir = if matches!(icon, Icon::Undo) {
                1.0
            } else {
                -1.0
            };
            let pts: Vec<egui::Pos2> = (0..=12)
                .map(|i| {
                    let a = std::f32::consts::PI * (i as f32 / 12.0);
                    pos2(m.x + dir * 5.0 * a.cos(), m.y + 1.0 - 4.5 * a.sin())
                })
                .collect();
            p.add(egui::Shape::line(pts, s));
            let tip = pos2(m.x - dir * 5.0, m.y + 1.0);
            p.line_segment([tip, pos2(tip.x - dir * 2.5, tip.y - 2.5)], s);
            p.line_segment([tip, pos2(tip.x + dir * 2.5, tip.y - 2.5)], s);
        }
        Icon::Frame => {
            let r = egui::Rect::from_center_size(m, vec2(14.0, 12.0));
            p.rect_stroke(r, CornerRadius::same(1), s, StrokeKind::Middle);
            p.line_segment([pos2(m.x - 3.5, m.y - 2.5), pos2(m.x + 3.5, m.y - 2.5)], s);
            p.line_segment([pos2(m.x, m.y - 2.5), pos2(m.x, m.y + 3.5)], s);
        }
        Icon::Square => {
            let r = egui::Rect::from_center_size(m, vec2(12.0, 12.0));
            p.rect_stroke(r, CornerRadius::same(1), s, StrokeKind::Middle);
        }
        Icon::Circle => {
            p.circle_stroke(m, 6.5, s);
        }
        Icon::Slash => {
            p.line_segment([pos2(m.x - 6.0, m.y + 6.0), pos2(m.x + 6.0, m.y - 6.0)], s);
        }
        Icon::Sparkle => {
            let star = |cx: f32, cy: f32, r: f32| {
                let pts = vec![
                    pos2(cx, cy - r),
                    pos2(cx + r * 0.28, cy - r * 0.28),
                    pos2(cx + r, cy),
                    pos2(cx + r * 0.28, cy + r * 0.28),
                    pos2(cx, cy + r),
                    pos2(cx - r * 0.28, cy + r * 0.28),
                    pos2(cx - r, cy),
                    pos2(cx - r * 0.28, cy - r * 0.28),
                ];
                egui::Shape::convex_polygon(pts, c, Stroke::NONE)
            };
            p.add(star(m.x - 1.0, m.y + 1.0, 6.0));
            p.add(star(m.x + 5.0, m.y - 5.0, 2.6));
        }
    }
}
