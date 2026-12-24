// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! The look of the app: Dracula colours, text sizes, the icon and small widgets.

use eframe::egui::{self, Align, Align2, Color32, CornerRadius, FontId, Layout, Margin, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextStyle, Vec2};

pub(crate) const BG: Color32 = Color32::from_rgb(0x28, 0x2a, 0x36);
pub(crate) const PANEL: Color32 = Color32::from_rgb(0x34, 0x37, 0x46);
pub(crate) const PANEL_HI: Color32 = Color32::from_rgb(0x44, 0x47, 0x5a);
pub(crate) const FIELD: Color32 = Color32::from_rgb(0x21, 0x22, 0x2c);
pub(crate) const TEXT: Color32 = Color32::from_rgb(0xf8, 0xf8, 0xf2);
pub(crate) const MUTED: Color32 = Color32::from_rgb(0x9e, 0xa4, 0xc4);
pub(crate) const ACCENT: Color32 = Color32::from_rgb(0xbd, 0x93, 0xf9);
pub(crate) const OK: Color32 = Color32::from_rgb(0x50, 0xfa, 0x7b);
pub(crate) const ERR: Color32 = Color32::from_rgb(0xff, 0x55, 0x55);
pub(crate) const WARN: Color32 = Color32::from_rgb(0xf1, 0xfa, 0x8c);

pub(crate) fn apply_theme(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = BG;
    v.faint_bg_color = PANEL;
    v.extreme_bg_color = FIELD;
    v.text_edit_bg_color = Some(FIELD);
    v.override_text_color = Some(TEXT);
    v.hyperlink_color = ACCENT;
    v.error_fg_color = ERR;
    v.warn_fg_color = WARN;
    v.selection.bg_fill = ACCENT.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0, TEXT);
    let r = CornerRadius::same(8);
    v.widgets.noninteractive.bg_fill = PANEL;
    v.widgets.noninteractive.weak_bg_fill = PANEL;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, PANEL_HI);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.noninteractive.corner_radius = r;
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = r;
        w.fg_stroke = Stroke::new(1.5, TEXT);
    }
    v.widgets.inactive.bg_fill = PANEL_HI;
    v.widgets.inactive.weak_bg_fill = PANEL_HI;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.hovered.bg_fill = Color32::from_rgb(0x52, 0x55, 0x6c);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x52, 0x55, 0x6c);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
    v.widgets.active.bg_fill = ACCENT.gamma_multiply(0.6);
    v.widgets.active.weak_bg_fill = ACCENT.gamma_multiply(0.6);
    v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    ctx.all_styles_mut(|s| {
        s.visuals = v.clone();
        s.text_styles = [
            (TextStyle::Small, FontId::proportional(13.0)),
            (TextStyle::Body, FontId::proportional(15.0)),
            (TextStyle::Button, FontId::proportional(15.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
            (TextStyle::Heading, FontId::proportional(22.0)),
        ]
        .into();
        s.spacing.item_spacing = Vec2::new(8.0, 7.0);
        s.spacing.button_padding = Vec2::new(12.0, 6.0);
        s.spacing.interact_size.y = 30.0;
    });
    ctx.set_theme(egui::ThemePreference::Dark);
}

// ---------------------------------------------------------------- icon

/// The app icon (two screens, a cursor crossing between them), drawn in code
/// so the tray can recolour it. Same shapes as assets/icon.svg (32x32 grid).
pub fn icon_rgba(size: u32, screens: Color32) -> Vec<u8> {
    let dark = [0x28u8, 0x2a, 0x36];
    let light = [0xf8u8, 0xf8, 0xf2];
    let sc = [screens.r(), screens.g(), screens.b()];
    let cursor: [(f32, f32); 7] = [(13.0, 8.0), (13.0, 25.0), (17.0, 21.0), (19.5, 27.0), (22.5, 26.0), (20.0, 20.0), (25.5, 20.0)];
    let centroid = (16.5, 20.0);
    let inner: Vec<(f32, f32)> = cursor
        .iter()
        .map(|&(x, y)| (centroid.0 + (x - centroid.0) * 0.72, centroid.1 + (y - centroid.1) * 0.72))
        .collect();
    let rrect = |x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        let cx = x.clamp(x0 + r, x1 - r);
        let cy = y.clamp(y0 + r, y1 - r);
        (x - cx).powi(2) + (y - cy).powi(2) <= r * r && x >= x0 && x <= x1 && y >= y0 && y <= y1
    };
    let in_poly = |x: f32, y: f32, p: &[(f32, f32)]| {
        let mut inside = false;
        let mut j = p.len() - 1;
        for i in 0..p.len() {
            let (xi, yi) = p[i];
            let (xj, yj) = p[j];
            if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
                inside = !inside;
            }
            j = i;
        }
        inside
    };
    // Colour at a point of the 32x32 grid (None = transparent).
    let shade = |x: f32, y: f32| -> Option<[u8; 3]> {
        if in_poly(x, y, &inner) {
            return Some(light);
        }
        if in_poly(x, y, &cursor) {
            return Some(dark);
        }
        for ox in [0.0, 16.0] {
            if rrect(x, y, 1.0 + ox, 5.0, 15.0 + ox, 19.0, 2.0) {
                let screen = rrect(x, y, 3.0 + ox, 7.0, 13.0 + ox, 17.0, 0.5);
                return Some(if screen { dark } else { sc });
            }
            if (x >= 7.0 + ox && x <= 9.0 + ox && y >= 19.0 && y <= 23.0)
                || rrect(x, y, 4.5 + ox, 22.5, 11.5 + ox, 25.0, 1.0)
            {
                return Some(sc);
            }
        }
        None
    };
    let n = 4; // 4x4 samples per pixel
    let mut out = vec![0u8; (size * size * 4) as usize];
    for py in 0..size {
        for px in 0..size {
            let (mut r, mut g, mut b, mut a) = (0u32, 0u32, 0u32, 0u32);
            for sy in 0..n {
                for sx in 0..n {
                    let x = (px as f32 + (sx as f32 + 0.5) / n as f32) * 32.0 / size as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / n as f32) * 32.0 / size as f32;
                    if let Some(c) = shade(x, y) {
                        r += c[0] as u32;
                        g += c[1] as u32;
                        b += c[2] as u32;
                        a += 1;
                    }
                }
            }
            let i = ((py * size + px) * 4) as usize;
            if a > 0 {
                out[i] = (r / a) as u8;
                out[i + 1] = (g / a) as u8;
                out[i + 2] = (b / a) as u8;
                out[i + 3] = (a * 255 / (n * n)) as u8;
            }
        }
    }
    out
}

/// A rounded panel.
pub(crate) fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(PANEL)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// An on/off switch.
pub(crate) fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let size = Vec2::new(46.0, 26.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let bg = if *on { ACCENT } else { PANEL_HI };
    ui.painter().rect_filled(rect, CornerRadius::same(13), bg);
    let r = rect.height() / 2.0 - 3.0;
    let x = egui::lerp((rect.left() + r + 3.0)..=(rect.right() - r - 3.0), t);
    ui.painter().circle_filled(Pos2::new(x, rect.center().y), r, if *on { BG } else { TEXT });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Label on the left, switch on the right. Returns true when flipped.
pub(crate) fn switch_row(ui: &mut egui::Ui, label: &str, hint: &str, on: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(label);
            if !hint.is_empty() {
                ui.label(RichText::new(hint).small().color(MUTED));
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            changed = toggle(ui, on).changed();
        });
    });
    changed
}

/// A big full-width button.
pub(crate) fn big_button(ui: &mut egui::Ui, text: &str, fill: Color32, enabled: bool) -> bool {
    let b = egui::Button::new(RichText::new(text).size(17.0).strong().color(BG))
        .fill(if enabled { fill } else { PANEL_HI })
        .corner_radius(CornerRadius::same(10))
        .min_size(Vec2::new(ui.available_width(), 44.0));
    ui.add_enabled(enabled, b).clicked()
}

/// One monitor of the side picker.
pub(crate) fn draw_monitor(p: &egui::Painter, r: Rect, fill: Color32, stroke: Stroke, label: &str, label_color: Color32) {
    p.rect_filled(r, CornerRadius::same(6), fill);
    p.rect_stroke(r, CornerRadius::same(6), stroke, StrokeKind::Inside);
    let stand = Rect::from_center_size(Pos2::new(r.center().x, r.bottom() + 6.0), Vec2::new(10.0, 12.0));
    let base = Rect::from_center_size(Pos2::new(r.center().x, r.bottom() + 13.0), Vec2::new(36.0, 4.0));
    p.rect_filled(stand, CornerRadius::ZERO, stroke.color);
    p.rect_filled(base, CornerRadius::same(2), stroke.color);
    let lines: Vec<&str> = label.lines().collect();
    let h = 16.0;
    let top = r.center().y - (lines.len() as f32 - 1.0) * h / 2.0;
    for (i, l) in lines.iter().enumerate() {
        p.text(Pos2::new(r.center().x, top + i as f32 * h), Align2::CENTER_CENTER, l, FontId::proportional(13.0), label_color);
    }
}
