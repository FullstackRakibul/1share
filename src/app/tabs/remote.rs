// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Remote tab: create a one-time link, see who connected, open their screen.
//! The server on port 24810 starts with the first link, not before.

use super::super::theme::*;
use crate::features::remote::server::{Link, LinkState, Server};
use crate::features::remote::session::Session;
use crate::features::remote::viewer::Viewer;
use crate::log;
use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) struct Remote {
    /// `--address`: what goes into links instead of this computer's main address.
    address: Option<String>,
    server: Option<Server>,
    error: Option<String>,
    link: Option<Link>,
    copied: Option<Instant>,
    viewers: Vec<Viewer>,
}

fn duration_text(d: Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        format!("{s} s")
    } else {
        format!("{} min", s / 60)
    }
}

impl Remote {
    pub(crate) fn new(address: Option<String>) -> Remote {
        Remote { address, server: None, error: None, link: None, copied: None, viewers: Vec::new() }
    }

    fn server(&mut self) -> Option<&Server> {
        if self.server.is_none() {
            match Server::start(self.address.clone()) {
                Ok(s) => {
                    self.server = Some(s);
                    self.error = None;
                }
                Err(e) => {
                    log!("[remote] {e}");
                    self.error = Some(e.to_string());
                }
            }
        }
        self.server.as_ref()
    }

    /// Make a new one-time link (starting the server if needed). Returns its URL.
    pub(crate) fn create_link(&mut self) -> Option<String> {
        let link = self.server()?.create_link();
        log!("[remote] new link {} (works once, for 10 minutes)", link.url);
        let url = link.url.clone();
        self.link = Some(link);
        self.copied = None;
        Some(url)
    }

    pub(crate) fn sessions(&self) -> Vec<Arc<Session>> {
        self.server.as_ref().map(Server::sessions).unwrap_or_default()
    }

    fn open(&mut self, ctx: &egui::Context, s: &Arc<Session>) {
        if let Some(v) = self.viewers.iter().find(|v| v.session_id() == s.id) {
            v.focus(ctx);
        } else {
            self.viewers.push(Viewer::new(s.clone()));
        }
    }

    /// Keep the viewer windows on screen (every frame, whichever tab is shown).
    pub(crate) fn show_viewers(&mut self, ctx: &egui::Context) {
        self.viewers.retain(|v| v.show(ctx));
    }

    pub(crate) fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        card(ui, |ui| {
            ui.label(RichText::new("Help someone with their computer").strong());
            ui.label(
                RichText::new("Send them a link. They open it, run the 1share it downloads and click Allow; their screen shows up below.")
                    .small()
                    .color(MUTED),
            );
            ui.add_space(4.0);
            let label = if self.link.is_some() { "Create another link" } else { "Create link" };
            if big_button(ui, label, ACCENT, true) {
                self.create_link();
            }
            if let Some(e) = &self.error {
                ui.label(RichText::new(format!("Can't start Remote: {e}")).small().color(ERR));
            }
            if let (Some(link), Some(server)) = (self.link.clone(), self.server.clone()) {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let w = ui.available_width() - 70.0;
                    let mut url = link.url.clone();
                    ui.add(egui::TextEdit::singleline(&mut url).font(egui::TextStyle::Monospace).desired_width(w));
                    let copied = self.copied.is_some_and(|t| t.elapsed() < Duration::from_millis(1500));
                    if ui.button(if copied { "Copied" } else { "Copy" }).clicked() {
                        ctx.copy_text(link.url.clone());
                        self.copied = Some(Instant::now());
                    }
                    if copied {
                        ctx.request_repaint_after(Duration::from_millis(300));
                    }
                });
                let (text, color) = match server.link_state(&link.token) {
                    LinkState::Waiting(left) => {
                        ctx.request_repaint_after(Duration::from_secs(1));
                        let s = left.as_secs();
                        (format!("Works once · expires in {}:{:02}", s / 60, s % 60), MUTED)
                    }
                    LinkState::Used => ("Used: the computer connected (see Sessions)".to_string(), OK),
                    LinkState::Expired => ("Expired: create a new link".to_string(), WARN),
                };
                ui.label(RichText::new(text).small().color(color));
            }
            let (addr, port) = match &self.server {
                Some(s) => (s.address().to_string(), s.port()),
                None => (self.address.clone().unwrap_or_else(crate::features::remote::server::lan_ip), crate::features::remote::PORT),
            };
            ui.label(RichText::new(format!("Links use {addr}:{port} · same office network or Tailscale")).small().color(MUTED));
        });

        let sessions = self.sessions();
        card(ui, |ui| {
            ui.label(RichText::new("Sessions").strong());
            if sessions.is_empty() {
                ui.label(RichText::new("No one connected yet.").color(MUTED));
            }
            for s in &sessions {
                egui::Frame::new()
                    .fill(FIELD)
                    .stroke(Stroke::new(1.0, PANEL_HI))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&s.name).strong());
                                let line = format!(
                                    "{} · {} · {} · {}",
                                    s.peer,
                                    s.os,
                                    s.mode.label(),
                                    duration_text(s.started.elapsed())
                                );
                                ui.label(RichText::new(line).small().color(MUTED));
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.button("End").clicked() {
                                    s.end();
                                }
                                if ui.button("Open").clicked() {
                                    self.open(&ctx, s);
                                }
                            });
                        });
                    });
            }
            if !sessions.is_empty() {
                // Keep the durations current.
                ctx.request_repaint_after(Duration::from_secs(10));
            }
        });

        egui::Frame::new()
            .fill(WARN.gamma_multiply(0.10))
            .stroke(Stroke::new(1.0, WARN.gamma_multiply(0.6)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(
                        "Preview: the connection is not encrypted yet. Use Remote only between your own computers.",
                    )
                    .small()
                    .color(TEXT),
                );
            });
    }
}
