// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Share tab: host or guest, where the guest is, the password, the clipboard.

use super::super::theme::*;
use super::super::{App, View};
use crate::core::proto::Side;
use crate::features::share::clipboard::ClipMode;
use crate::features::share::status;
use crate::platform as plat;
use eframe::egui::{self, CornerRadius, Margin, Rect, RichText, Sense, Stroke, Vec2};

impl App {
    pub(crate) fn mode_switch(&mut self, ui: &mut egui::Ui, running: bool) {
        let w = (ui.available_width() - 8.0) / 2.0;
        ui.add_enabled_ui(!running, |ui| {
            ui.horizontal(|ui| {
                for (mode, label) in [("host", "Host"), ("guest", "Guest")] {
                    let selected = self.cfg.mode == mode;
                    let b = egui::Button::new(RichText::new(label).size(16.0).color(if selected { BG } else { TEXT }))
                        .fill(if selected { ACCENT } else { PANEL })
                        .corner_radius(CornerRadius::same(8))
                        .min_size(Vec2::new(w, 36.0));
                    if ui.add(b).clicked() && !selected {
                        self.cfg.mode = mode.into();
                        let host_mode = mode == "host";
                        status::update(|s| s.help = plat::check_access(host_mode));
                    }
                }
            });
        });
        let hint = if self.cfg.is_guest() {
            "This computer is controlled by another one."
        } else {
            "This computer's keyboard and mouse control the other one."
        };
        ui.label(RichText::new(hint).small().color(MUTED));
    }

    pub(crate) fn host_panel(&mut self, ui: &mut egui::Ui) {
        ui.label("Where is the guest screen?");
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 96.0), Sense::hover());
        let size = Vec2::new(92.0, 58.0);
        let this = Rect::from_center_size(rect.center() - Vec2::new(0.0, 10.0), size);
        let gap = size.x + 12.0;
        let p = ui.painter().clone();
        let mut changed = false;
        for (side, r) in [(Side::Left, this.translate(Vec2::new(-gap, 0.0))), (Side::Right, this.translate(Vec2::new(gap, 0.0)))] {
            let resp = ui
                .interact(r.expand(4.0), ui.make_persistent_id(("side-picker", side == Side::Left)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if self.cfg.side == side {
                draw_monitor(&p, r, ACCENT.gamma_multiply(0.25), Stroke::new(2.0, ACCENT), "Guest", TEXT);
            } else {
                let stroke = Stroke::new(1.5, if resp.hovered() { ACCENT } else { PANEL_HI });
                draw_monitor(&p, r, PANEL, stroke, "Click to put\nthe guest here", MUTED);
            }
            if resp.clicked() && self.cfg.side != side {
                self.cfg.side = side;
                changed = true;
            }
        }
        draw_monitor(&p, this, FIELD, Stroke::new(2.0, TEXT), "This\ncomputer", TEXT);
        if changed {
            self.apply();
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("This computer's address:").color(MUTED));
            ui.label(RichText::new(&self.my_address).strong());
        });
        if let Some(why) = plat::host_blocker() {
            ui.label(RichText::new(why).small().color(ERR));
        }
    }

    pub(crate) fn guest_panel(&mut self, ui: &mut egui::Ui, v: &View) {
        ui.label("Host to connect to");
        let auto = self.cfg.host_is_auto();
        let mut clicked: Option<String> = None;
        if v.hosts.is_empty() {
            ui.horizontal(|ui| {
                if v.running {
                    ui.spinner();
                }
                ui.label(RichText::new("No host found on the network yet.").color(MUTED));
            });
        }
        for h in &v.hosts {
            let selected = (!auto && (self.cfg.host.eq_ignore_ascii_case(&h.name) || self.cfg.host == h.address()))
                || (auto && v.hosts.len() == 1);
            let resp = egui::Frame::new()
                .fill(if selected { ACCENT.gamma_multiply(0.22) } else { FIELD })
                .stroke(Stroke::new(1.0, if selected { ACCENT } else { PANEL_HI }))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(&h.name).strong());
                    ui.label(RichText::new(format!("{}  ·  {}", h.address(), h.os)).small().color(MUTED));
                })
                .response
                .interact(Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.clicked() {
                clicked = Some(h.name.clone());
            }
        }
        if let Some(name) = clicked {
            self.cfg.host = name;
            self.typed.clear();
            self.apply();
        }
        if !v.hosts.is_empty() && !auto {
            if ui.small_button("Find the host automatically").clicked() {
                self.cfg.host.clear();
                self.typed.clear();
                self.apply();
            }
        }
        let resp = ui.add(
            egui::TextEdit::singleline(&mut self.typed)
                .hint_text("Or type an address, e.g. 192.168.1.20")
                .desired_width(f32::INFINITY),
        );
        if resp.changed() {
            self.cfg.host = self.typed.trim().to_string();
        }
        if resp.lost_focus() && v.running {
            self.apply();
        }
        #[cfg(target_os = "linux")]
        if crate::platform::linux::wayland_session() {
            ui.label(RichText::new("Screen size (only needed on Wayland without XWayland)").small().color(MUTED));
            let r = ui.add(egui::TextEdit::singleline(&mut self.cfg.screen).hint_text("e.g. 1920x1080"));
            if r.lost_focus() && v.running {
                self.apply();
            }
        }
    }

    pub(crate) fn password_row(&mut self, ui: &mut egui::Ui, running: bool) {
        ui.label("Shared password");
        ui.add_enabled_ui(!running, |ui| {
            ui.horizontal(|ui| {
                let w = ui.available_width() - 70.0;
                ui.add(
                    egui::TextEdit::singleline(&mut self.cfg.password)
                        .password(!self.show_password)
                        .hint_text("The same on both computers")
                        .desired_width(w),
                );
                if ui.button(if self.show_password { "Hide" } else { "Show" }).clicked() {
                    self.show_password = !self.show_password;
                }
            });
        });
        let n = self.cfg.password.chars().count();
        if n < 8 {
            ui.label(RichText::new("At least 8 characters: it protects everything you type.").small().color(MUTED));
        } else if running {
            ui.label(RichText::new("Stop sharing to change the mode or password.").small().color(MUTED));
        }
    }

    pub(crate) fn clipboard_card(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            let mut clip = self.cfg.clipboard != ClipMode::Off;
            if switch_row(ui, "Share clipboard", "", &mut clip) {
                self.set_clipboard(clip);
            }
        });
    }

    /// What the user must do before input works (permissions).
    pub(crate) fn help_box(&self, ui: &mut egui::Ui, v: &View) {
        if let Some(help) = &v.help {
            egui::Frame::new()
                .fill(ERR.gamma_multiply(0.15))
                .stroke(Stroke::new(1.0, ERR))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(help).color(TEXT));
                    #[cfg(target_os = "macos")]
                    if ui.button("Open System Settings").clicked() {
                        crate::platform::macos::open_access_settings(!self.cfg.is_guest());
                    }
                });
        }
    }
}
