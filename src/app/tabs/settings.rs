// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Settings tab: start at login, and the log.

use super::super::theme::*;
use super::super::{App, View};
use crate::{log, APP_NAME};
use eframe::egui::{self, RichText};

pub(crate) fn auto_launch() -> Option<auto_launch::AutoLaunch> {
    let exe = std::env::current_exe().ok()?;
    let mut b = auto_launch::AutoLaunchBuilder::new();
    b.set_app_name(APP_NAME).set_app_path(&exe.to_string_lossy()).set_args(&["--tray"]);
    #[cfg(target_os = "macos")]
    b.set_macos_launch_mode(auto_launch::MacOSLaunchMode::LaunchAgent);
    // HKCU\...\Run, the same value the installer's "Start 1share with Windows" task writes.
    #[cfg(windows)]
    b.set_windows_enable_mode(auto_launch::WindowsEnableMode::CurrentUser);
    b.build().ok()
}

impl App {
    /// Start at login (the whole app: Share and Remote).
    pub(crate) fn startup_card(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            let mut on = self.autostart_on;
            if switch_row(ui, "Start at login", "Opens 1share hidden in the tray.", &mut on) {
                if let Some(a) = &self.autostart {
                    let r = if on { a.enable() } else { a.disable() };
                    match r {
                        Ok(()) => self.autostart_on = on,
                        Err(e) => log!("Start at login: {e}"),
                    }
                }
            }
        });
    }

    pub(crate) fn log_panel(&mut self, ui: &mut egui::Ui, v: &View) {
        egui::CollapsingHeader::new(RichText::new("Log").color(MUTED)).default_open(false).show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("log")
                .max_height(150.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for line in &v.log {
                        ui.label(RichText::new(line).monospace().size(13.0).color(MUTED));
                    }
                });
        });
    }
}
