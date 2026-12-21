// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! The app: a small window (egui) plus a tray / menu-bar icon.
//!
//! The GUI owns the main thread. Sharing runs in the background (`runner`);
//! the window reads the shared `Status` and sends commands.

use crate::clip::ClipMode;
use crate::proto::Side;
use crate::runner::{Cmd, Core};
use crate::settings::{self, Config};
use crate::status::{self, Phase};
use crate::{host, log, plat, APP_NAME, VERSION};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Layout, Margin, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, TextStyle, Vec2,
};
use std::io;
use std::sync::mpsc::{self, Receiver};
#[cfg(target_os = "linux")]
use std::sync::mpsc::Sender;
use std::sync::Arc;

// ---------------------------------------------------------------- theme (Dracula)

const BG: Color32 = Color32::from_rgb(0x28, 0x2a, 0x36);
const PANEL: Color32 = Color32::from_rgb(0x34, 0x37, 0x46);
const PANEL_HI: Color32 = Color32::from_rgb(0x44, 0x47, 0x5a);
const FIELD: Color32 = Color32::from_rgb(0x21, 0x22, 0x2c);
const TEXT: Color32 = Color32::from_rgb(0xf8, 0xf8, 0xf2);
const MUTED: Color32 = Color32::from_rgb(0x9e, 0xa4, 0xc4);
const ACCENT: Color32 = Color32::from_rgb(0xbd, 0x93, 0xf9);
const OK: Color32 = Color32::from_rgb(0x50, 0xfa, 0x7b);
const ERR: Color32 = Color32::from_rgb(0xff, 0x55, 0x55);
const WARN: Color32 = Color32::from_rgb(0xf1, 0xfa, 0x8c);

fn apply_theme(ctx: &egui::Context) {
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

// ---------------------------------------------------------------- tray

#[derive(Clone, PartialEq)]
struct TrayState {
    status: String,
    controlling: bool,
    paused: bool,
    clipboard: bool,
}

mod ids {
    pub const PAUSE: &str = "pause";
    pub const CLIPBOARD: &str = "clipboard";
    pub const OPEN: &str = "open";
    pub const QUIT: &str = "quit";
}

struct TrayParts {
    icon: tray_icon::TrayIcon,
    status: tray_icon::menu::MenuItem,
    pause: tray_icon::menu::CheckMenuItem,
    clipboard: tray_icon::menu::CheckMenuItem,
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
            &open,
            &quit,
        ])
        .map_err(|e| e.to_string())?;
        let icon = tray_icon::TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(APP_NAME)
            .with_icon(tray_icon_image(ACCENT).ok_or("bad icon")?)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(TrayParts { icon, status, pause, clipboard })
    }

    fn apply(&self, s: &TrayState) {
        self.status.set_text(&s.status);
        self.pause.set_checked(s.paused);
        self.clipboard.set_checked(s.clipboard);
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
enum Tray {
    #[cfg(not(target_os = "linux"))]
    Here(TrayParts),
    #[cfg(target_os = "linux")]
    Gtk(Sender<TrayState>),
}

impl Tray {
    fn update(&self, s: &TrayState) {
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
fn start_tray() -> Option<Tray> {
    match TrayParts::build() {
        Ok(t) => Some(Tray::Here(t)),
        Err(e) => {
            log!("No tray icon: {e}");
            None
        }
    }
}

#[cfg(target_os = "linux")]
fn start_tray() -> Option<Tray> {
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

// ---------------------------------------------------------------- start at login

fn auto_launch() -> Option<auto_launch::AutoLaunch> {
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

// ---------------------------------------------------------------- the app

struct App {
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
    hosts: Vec<crate::discover::Found>,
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

/// A rounded panel.
fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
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
fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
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
fn switch_row(ui: &mut egui::Ui, label: &str, hint: &str, on: &mut bool) -> bool {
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
fn big_button(ui: &mut egui::Ui, text: &str, fill: Color32, enabled: bool) -> bool {
    let b = egui::Button::new(RichText::new(text).size(17.0).strong().color(BG))
        .fill(if enabled { fill } else { PANEL_HI })
        .corner_radius(CornerRadius::same(10))
        .min_size(Vec2::new(ui.available_width(), 44.0));
    ui.add_enabled(enabled, b).clicked()
}

/// One monitor of the side picker.
fn draw_monitor(p: &egui::Painter, r: Rect, fill: Color32, stroke: Stroke, label: &str, label_color: Color32) {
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

impl App {
    fn new(cc: &eframe::CreationContext<'_>, start_hidden: bool) -> App {
        let ctx = cc.egui_ctx.clone();
        apply_theme(&ctx);
        {
            let ctx = ctx.clone();
            status::update(|s| s.on_change = Some(Arc::new(move || ctx.request_repaint())));
        }

        let cfg = settings::load().unwrap_or_default();
        let core = Core::spawn();
        let (tx, events) = mpsc::channel::<String>();
        let tray = start_tray();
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

        let autostart = auto_launch();
        let autostart_on = autostart.as_ref().and_then(|a| a.is_enabled().ok()).unwrap_or(false);
        let host_mode = !cfg.is_guest();
        status::update(|s| s.help = plat::check_access(host_mode));

        #[cfg(target_os = "macos")]
        if plat::check_access(false).is_some() {
            // First run: show where to turn on Accessibility.
            crate::mac::open_access_settings(host_mode);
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
        App {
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
            log: s.log.iter().cloned().collect(),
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

    fn header(&self, ui: &mut egui::Ui, v: &View) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(APP_NAME).heading().strong().color(ACCENT));
            ui.label(RichText::new(format!("v{VERSION}")).small().color(MUTED));
        });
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

    fn mode_switch(&mut self, ui: &mut egui::Ui, running: bool) {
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

    fn host_panel(&mut self, ui: &mut egui::Ui) {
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

    fn guest_panel(&mut self, ui: &mut egui::Ui, v: &View) {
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
        if crate::linux::wayland_session() {
            ui.label(RichText::new("Screen size (only needed on Wayland without XWayland)").small().color(MUTED));
            let r = ui.add(egui::TextEdit::singleline(&mut self.cfg.screen).hint_text("e.g. 1920x1080"));
            if r.lost_focus() && v.running {
                self.apply();
            }
        }
    }

    fn password_row(&mut self, ui: &mut egui::Ui, running: bool) {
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
            // Everything scrolls except the Start / Stop button at the bottom.
            let button_h = 44.0 + 10.0;
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .max_height(ui.available_height() - button_h)
                .show(ui, |ui| self.content(ui, &v));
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
    fn content(&mut self, ui: &mut egui::Ui, v: &View) {
        self.header(ui, v);
        self.mode_switch(ui, v.running);
        card(ui, |ui| {
            if self.cfg.is_guest() {
                self.guest_panel(ui, v);
            } else {
                self.host_panel(ui);
            }
        });
        card(ui, |ui| self.password_row(ui, v.running));
        card(ui, |ui| {
            let mut clip = self.cfg.clipboard != ClipMode::Off;
            if switch_row(ui, "Share clipboard", "", &mut clip) {
                self.set_clipboard(clip);
            }
            let mut on = self.autostart_on;
            if switch_row(ui, "Start at login", "", &mut on) {
                if let Some(a) = &self.autostart {
                    let r = if on { a.enable() } else { a.disable() };
                    match r {
                        Ok(()) => self.autostart_on = on,
                        Err(e) => log!("Start at login: {e}"),
                    }
                }
            }
        });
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
                        crate::mac::open_access_settings(!self.cfg.is_guest());
                    }
                });
        }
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

/// Windows: lets the installer see that 1share is running (Inno Setup `AppMutex`).
#[cfg(windows)]
fn app_mutex() {
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name: Vec<u16> = "1shareAppMutex\0".encode_utf16().collect();
    unsafe {
        CreateMutexW(std::ptr::null(), 0, name.as_ptr());
    }
}

pub fn run(start_hidden: bool) -> io::Result<()> {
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
    eframe::run_native(APP_NAME, options, Box::new(move |cc| Ok(Box::new(App::new(cc, start_hidden)))))
        .map_err(|e| io::Error::other(e.to_string()))
}
