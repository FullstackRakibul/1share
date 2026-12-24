// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! The tray / menu-bar icon and its menu.

use super::theme::{icon_rgba, ACCENT, MUTED, OK};
use crate::{log, APP_NAME};
use eframe::egui::Color32;
#[cfg(target_os = "linux")]
use std::sync::mpsc::{self, Sender};

#[derive(Clone, PartialEq)]
pub(crate) struct TrayState {
    pub(crate) status: String,
    pub(crate) controlling: bool,
    pub(crate) paused: bool,
    pub(crate) clipboard: bool,
    #[cfg(feature = "remote")]
    pub(crate) remote_sessions: usize,
}

pub(crate) mod ids {
    pub const PAUSE: &str = "pause";
    pub const CLIPBOARD: &str = "clipboard";
    pub const OPEN: &str = "open";
    #[cfg(feature = "remote")]
    pub const REMOTE_LINK: &str = "remote-link";
    pub const QUIT: &str = "quit";
}

pub(crate) struct TrayParts {
    icon: tray_icon::TrayIcon,
    status: tray_icon::menu::MenuItem,
    pause: tray_icon::menu::CheckMenuItem,
    clipboard: tray_icon::menu::CheckMenuItem,
    #[cfg(feature = "remote")]
    remote: tray_icon::menu::MenuItem,
}

/// "Remote: 2 active sessions" for the tray menu.
#[cfg(feature = "remote")]
fn remote_text(n: usize) -> String {
    match n {
        0 => "Remote: no sessions".into(),
        1 => "Remote: 1 active session".into(),
        n => format!("Remote: {n} active sessions"),
    }
}

fn tray_icon_image(color: Color32) -> Option<tray_icon::Icon> {
    tray_icon::Icon::from_rgba(icon_rgba(32, color), 32, 32).ok()
}

impl TrayParts {
    fn build() -> Result<TrayParts, String> {
        use tray_icon::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
        let status = MenuItem::new("Stopped", false, None);
        let pause = CheckMenuItem::with_id(ids::PAUSE, "Pause sharing", true, false, None);
        let clipboard = CheckMenuItem::with_id(ids::CLIPBOARD, "Share clipboard", true, true, None);
        let open = MenuItem::with_id(ids::OPEN, format!("Open {APP_NAME}…"), true, None);
        let quit = MenuItem::with_id(ids::QUIT, "Quit", true, None);
        let menu = Menu::with_items(&[
            &status,
            &PredefinedMenuItem::separator(),
            &pause,
            &clipboard,
            &PredefinedMenuItem::separator(),
        ])
        .map_err(|e| e.to_string())?;
        #[cfg(feature = "remote")]
        let remote = {
            let remote = MenuItem::new(remote_text(0), false, None);
            let link = MenuItem::with_id(ids::REMOTE_LINK, "Create remote link", true, None);
            menu.append_items(&[&remote, &link, &PredefinedMenuItem::separator()]).map_err(|e| e.to_string())?;
            remote
        };
        menu.append_items(&[&open, &quit]).map_err(|e| e.to_string())?;
        let icon = tray_icon::TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(APP_NAME)
            .with_icon(tray_icon_image(ACCENT).ok_or("bad icon")?)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(TrayParts {
            icon,
            status,
            pause,
            clipboard,
            #[cfg(feature = "remote")]
            remote,
        })
    }

    fn apply(&self, s: &TrayState) {
        self.status.set_text(&s.status);
        self.pause.set_checked(s.paused);
        self.clipboard.set_checked(s.clipboard);
        #[cfg(feature = "remote")]
        self.remote.set_text(remote_text(s.remote_sessions));
        let color = if s.paused {
            MUTED
        } else if s.controlling {
            OK
        } else {
            ACCENT
        };
        let _ = self.icon.set_icon(tray_icon_image(color));
        let _ = self.icon.set_tooltip(Some(format!("{APP_NAME}: {}", s.status)));
    }
}

/// The tray, wherever it lives. On Linux it needs a GTK main loop on its own thread.
pub(crate) enum Tray {
    #[cfg(not(target_os = "linux"))]
    Here(TrayParts),
    #[cfg(target_os = "linux")]
    Gtk(Sender<TrayState>),
}

impl Tray {
    pub(crate) fn update(&self, s: &TrayState) {
        match self {
            #[cfg(not(target_os = "linux"))]
            Tray::Here(t) => t.apply(s),
            #[cfg(target_os = "linux")]
            Tray::Gtk(tx) => {
                let _ = tx.send(s.clone());
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn start_tray() -> Option<Tray> {
    match TrayParts::build() {
        Ok(t) => Some(Tray::Here(t)),
        Err(e) => {
            log!("No tray icon: {e}");
            None
        }
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn start_tray() -> Option<Tray> {
    let (tx, rx) = mpsc::channel::<TrayState>();
    let (ok_tx, ok_rx) = mpsc::channel::<bool>();
    std::thread::Builder::new()
        .name("gtk-tray".into())
        .spawn(move || {
            if gtk::init().is_err() {
                let _ = ok_tx.send(false);
                return;
            }
            let tray = match TrayParts::build() {
                Ok(t) => t,
                Err(e) => {
                    log!("No tray icon: {e}");
                    let _ = ok_tx.send(false);
                    return;
                }
            };
            let _ = ok_tx.send(true);
            gtk::glib::timeout_add_local(std::time::Duration::from_millis(200), move || {
                let mut last = None;
                while let Ok(s) = rx.try_recv() {
                    last = Some(s);
                }
                if let Some(s) = last {
                    tray.apply(&s);
                }
                gtk::glib::ControlFlow::Continue
            });
            gtk::main();
        })
        .ok()?;
    match ok_rx.recv() {
        Ok(true) => Some(Tray::Gtk(tx)),
        _ => None,
    }
}
