// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! The app: one small window (egui) with a tab per feature, plus a tray / menu-bar icon.
//!
//!   Share     keyboard and mouse sharing (runs in the background, `features::share`)
//!   Remote    one-time links, sessions, remote screens (`features::remote`)
//!   Settings  start at login, the log
//!
//! The GUI owns the main thread; the features run on their own threads and the
//! window reads their state.

pub(crate) mod theme;
mod tray;
mod tabs {
    #[cfg(feature = "remote")]
    pub mod remote;
    pub mod settings;
    pub mod share;
}

use crate::core::config::{self as settings, Config};
use crate::core::log as applog;
use crate::features::share::clipboard::ClipMode;
use crate::features::share::status::{self, Phase};
use crate::features::share::{host, Cmd, Core};
use crate::platform as plat;
use crate::{APP_NAME, VERSION};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Sense, Stroke, Vec2};
use std::io;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use theme::*;
use tray::{ids, Tray, TrayState};

// ---------------------------------------------------------------- the app

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Share,
    #[cfg(feature = "remote")]
    Remote,
    Settings,
}

impl Tab {
    const ALL: &'static [(Tab, &'static str)] = &[
        (Tab::Share, "Share"),
        #[cfg(feature = "remote")]
        (Tab::Remote, "Remote"),
        (Tab::Settings, "Settings"),
    ];
}

struct App {
    tab: Tab,
    #[cfg(feature = "remote")]
    remote: tabs::remote::Remote,
    core: Core,
    cfg: Config,
    typed: String,
    show_password: bool,
    autostart: Option<auto_launch::AutoLaunch>,
    autostart_on: bool,
    tray: Option<Tray>,
    tray_state: Option<TrayState>,
    events: Receiver<String>,
    quitting: bool,
    my_address: String,
}

struct View {
    phase: Phase,
    running: bool,
    encrypted: bool,
    paused: bool,
    hosts: Vec<crate::core::discovery::Found>,
    help: Option<String>,
    log: Vec<String>,
}

fn phase_text(p: &Phase) -> (String, Color32) {
    match p {
        Phase::Stopped => ("Stopped".into(), MUTED),
        Phase::Starting => ("Starting…".into(), MUTED),
        Phase::Searching => ("Looking for a host on the network…".into(), WARN),
        Phase::ChooseHost => ("Several hosts found: pick one below".into(), WARN),
        Phase::Connecting(n) => (format!("Connecting to {n}…"), WARN),
        Phase::Waiting => ("Waiting for the guest".into(), WARN),
        Phase::Connected(n) => (format!("Connected to {n}"), OK),
        Phase::Controlling(n) => (format!("Controlling {n}"), OK),
        Phase::Error(e) => (e.clone(), ERR),
    }
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, start_hidden: bool, remote_address: Option<String>) -> App {
        let ctx = cc.egui_ctx.clone();
        apply_theme(&ctx);
        {
            let ctx = ctx.clone();
            applog::set_on_change(Arc::new(move || ctx.request_repaint()));
        }

        let cfg = settings::load().unwrap_or_default();
        let core = Core::spawn();
        let (tx, events) = mpsc::channel::<String>();
        let tray = tray::start_tray();
        if tray.is_some() {
            let (tx1, ctx1) = (tx.clone(), ctx.clone());
            tray_icon::menu::MenuEvent::set_event_handler(Some(Arc::new(move |e: tray_icon::menu::MenuEvent| {
                let _ = tx1.send(e.id.0.clone());
                ctx1.request_repaint();
            })));
            let (tx, ctx2) = (tx.clone(), ctx.clone());
            tray_icon::TrayIconEvent::set_event_handler(Some(move |e: tray_icon::TrayIconEvent| {
                if let tray_icon::TrayIconEvent::Click {
                    button: tray_icon::MouseButton::Left,
                    button_state: tray_icon::MouseButtonState::Up,
                    ..
                } = e
                {
                    if !cfg!(target_os = "macos") {
                        let _ = tx.send(ids::OPEN.to_string());
                        ctx2.request_repaint();
                    }
                }
            }));
        }
        drop(tx);

        let autostart = tabs::settings::auto_launch();
        let autostart_on = autostart.as_ref().and_then(|a| a.is_enabled().ok()).unwrap_or(false);
        let host_mode = !cfg.is_guest();
        status::update(|s| s.help = plat::check_access(host_mode));

        #[cfg(target_os = "macos")]
        if plat::check_access(false).is_some() {
            // First run: show where to turn on Accessibility.
            crate::platform::macos::open_access_settings(host_mode);
        }

        let typed = if cfg.host_is_auto() { String::new() } else { cfg.host.clone() };
        if cfg.running && cfg.password.chars().count() >= 8 {
            core.send(Cmd::Start(cfg.clone()));
        }
        if start_hidden && tray.is_none() {
            // Nowhere to come back from: show the window after all.
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        } else if start_hidden && cfg!(target_os = "linux") {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        #[cfg(not(feature = "remote"))]
        let _ = remote_address;
        App {
            tab: Tab::Share,
            #[cfg(feature = "remote")]
            remote: tabs::remote::Remote::new(remote_address),
            core,
            cfg,
            typed,
            show_password: false,
            autostart,
            autostart_on,
            tray,
            tray_state: None,
            events,
            quitting: false,
            my_address: host::local_ip_hint(),
        }
    }

    fn view(&self) -> View {
        let s = status::lock();
        View {
            phase: s.phase.clone(),
            running: s.running,
            encrypted: s.encrypted,
            paused: s.paused,
            hosts: s.hosts.clone(),
            help: s.help.clone(),
            log: applog::lines(),
        }
    }

    fn show_window(ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    /// Save and use changed settings (restarts sharing if needed).
    fn apply(&self) {
        self.core.send(Cmd::Apply(self.cfg.clone()));
    }

    fn set_clipboard(&mut self, on: bool) {
        self.cfg.clipboard = match (on, self.cfg.clipboard) {
            (false, _) => ClipMode::Off,
            (true, ClipMode::Off) => ClipMode::TextImages,
            (true, m) => m,
        };
        self.apply();
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(APP_NAME).heading().strong().color(ACCENT));
            ui.label(RichText::new(format!("v{VERSION}")).small().color(MUTED));
        });
        let w = (ui.available_width() - 8.0 * (Tab::ALL.len() as f32 - 1.0)) / Tab::ALL.len() as f32;
        ui.horizontal(|ui| {
            for &(tab, label) in Tab::ALL {
                let selected = self.tab == tab;
                let b = egui::Button::new(RichText::new(label).size(15.0).color(if selected { BG } else { TEXT }))
                    .fill(if selected { ACCENT } else { PANEL })
                    .corner_radius(CornerRadius::same(8))
                    .min_size(Vec2::new(w, 32.0));
                if ui.add(b).clicked() {
                    self.tab = tab;
                }
            }
        });
    }

    /// Sharing's state: a coloured dot and a line of text.
    fn status_row(&self, ui: &mut egui::Ui, v: &View) {
        let (text, color) = phase_text(&v.phase);
        ui.horizontal_wrapped(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::new(10.0, 18.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 5.0, color);
            ui.label(RichText::new(text).color(if color == MUTED { MUTED } else { TEXT }));
            if v.encrypted {
                egui::Frame::new()
                    .fill(OK.gamma_multiply(0.18))
                    .stroke(Stroke::new(1.0, OK))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(Margin::symmetric(8, 1))
                    .show(ui, |ui| ui.label(RichText::new("encrypted").small().color(OK)));
            }
            if v.paused {
                ui.label(RichText::new("paused").small().color(WARN));
            }
        });
    }

    fn handle_events(&mut self, ctx: &egui::Context) {
        while let Ok(id) = self.events.try_recv() {
            match id.as_str() {
                ids::PAUSE => {
                    let paused = !status::lock().paused;
                    self.core.send(Cmd::Pause(paused));
                }
                ids::CLIPBOARD => {
                    let on = self.cfg.clipboard == ClipMode::Off;
                    self.set_clipboard(on);
                }
                ids::OPEN => Self::show_window(ctx),
                #[cfg(feature = "remote")]
                ids::REMOTE_LINK => {
                    // From the tray: make the link, put it on the clipboard, show it.
                    if let Some(url) = self.remote.create_link() {
                        ctx.copy_text(url);
                    }
                    self.tab = Tab::Remote;
                    Self::show_window(ctx);
                }
                ids::QUIT => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                _ => {}
            }
        }
    }

    fn update_tray(&mut self) {
        let Some(tray) = &self.tray else { return };
        let s = status::lock();
        let state = TrayState {
            status: phase_text(&s.phase).0,
            controlling: matches!(s.phase, Phase::Controlling(_)),
            paused: s.paused,
            clipboard: self.cfg.clipboard != ClipMode::Off,
            #[cfg(feature = "remote")]
            remote_sessions: self.remote.sessions().len(),
        };
        drop(s);
        if self.tray_state.as_ref() != Some(&state) {
            tray.update(&state);
            self.tray_state = Some(state);
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_events(ctx);
        self.update_tray();
        #[cfg(feature = "remote")]
        self.remote.show_viewers(ctx);
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting && self.tray.is_some() {
            // Closing hides the window; the tray icon stays.
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if cfg!(target_os = "linux") {
                // Not every Linux desktop shows tray icons: minimize instead of hiding.
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let v = self.view();
        egui::Frame::new().fill(BG).inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
            self.header(ui);
            ui.add_space(2.0);
            // Everything scrolls except Share's Start / Stop button at the bottom.
            let share = self.tab == Tab::Share;
            let button_h = if share { 44.0 + 10.0 } else { 0.0 };
            egui::ScrollArea::vertical()
                .id_salt(("tab", self.tab as u8))
                .auto_shrink([false, false])
                .max_height(ui.available_height() - button_h)
                .show(ui, |ui| match self.tab {
                    Tab::Share => self.share_tab(ui, &v),
                    #[cfg(feature = "remote")]
                    Tab::Remote => self.remote.ui(ui),
                    Tab::Settings => self.settings_tab(ui, &v),
                });
            if !share {
                return;
            }
            ui.add_space(8.0);
            if v.running {
                if big_button(ui, "Stop", ERR, true) {
                    self.core.send(Cmd::Stop);
                }
            } else {
                let ok = self.cfg.password.chars().count() >= 8;
                if big_button(ui, "Start", ACCENT, ok) {
                    self.core.send(Cmd::Start(self.cfg.clone()));
                }
            }
        });
    }
}

impl App {
    fn share_tab(&mut self, ui: &mut egui::Ui, v: &View) {
        self.status_row(ui, v);
        self.mode_switch(ui, v.running);
        card(ui, |ui| {
            if self.cfg.is_guest() {
                self.guest_panel(ui, v);
            } else {
                self.host_panel(ui);
            }
        });
        card(ui, |ui| self.password_row(ui, v.running));
        self.clipboard_card(ui);
        self.help_box(ui, v);
    }

    fn settings_tab(&mut self, ui: &mut egui::Ui, v: &View) {
        self.startup_card(ui);
        self.log_panel(ui, v);
    }
}

/// Windows: lets the installer see that 1share is running (Inno Setup `AppMutex`).
#[cfg(windows)]
fn app_mutex() {
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name: Vec<u16> = "1shareAppMutex\0".encode_utf16().collect();
    unsafe {
        CreateMutexW(std::ptr::null(), 0, name.as_ptr());
    }
}

/// Run the app. `remote_address` (`--address`) goes into Remote links instead of
/// this computer's main network address.
pub fn run(start_hidden: bool, remote_address: Option<String>) -> io::Result<()> {
    #[cfg(windows)]
    app_mutex();
    let icon = egui::IconData { rgba: icon_rgba(64, ACCENT), width: 64, height: 64 };
    let hide = start_hidden && !cfg!(target_os = "linux");
    let viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_app_id("1share")
        .with_inner_size([380.0, 540.0])
        .with_resizable(false)
        .with_maximize_button(false)
        .with_icon(Arc::new(icon))
        .with_visible(!hide);
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions { viewport, ..Default::default() };
    #[cfg(target_os = "macos")]
    {
        // Menu-bar app: no Dock icon (like LSUIElement in the .app's Info.plist).
        options.event_loop_builder = Some(Box::new(|b| {
            use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
            b.with_activation_policy(ActivationPolicy::Accessory);
        }));
    }
    eframe::run_native(APP_NAME, options, Box::new(move |cc| Ok(Box::new(App::new(cc, start_hidden, remote_address)))))
        .map_err(|e| io::Error::other(e.to_string()))
}
