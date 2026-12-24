// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! The remote screen inside a 1share window.
//!
//! One native window per open session (an egui deferred viewport, so it keeps
//! running while the main window is hidden in the tray). The picture is scaled to
//! fit; mouse and keyboard go to Assist as `Input` events when control is allowed.
//! Keys are released with the name they were pressed with, and everything held is
//! released when the window loses focus. Ctrl and Cmd swap between a Mac and a PC.

use super::session::{Mode, Session};
use super::Input;
use crate::core::keymap;
use eframe::egui::{
    self, Color32, Event, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect, RichText, Sense,
    TextureHandle, TextureOptions, ViewportBuilder, ViewportClass, ViewportCommand, ViewportId,
};
use rdev::Key as RKey;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often the window looks for a new frame (Assist sends up to 10 a second).
const FRAME_POLL: Duration = Duration::from_millis(33);
/// Mouse moves are sent at most this often (about 60 a second).
const MOVE_EVERY: Duration = Duration::from_millis(16);
/// Wheel deltas (in points) per wheel step on the remote computer.
const WHEEL_STEP: f32 = 100.0;

/// Browser key name for an egui key, as the prototype's viewer sent them.
/// Letters follow Shift; other symbols are what the helper's keyboard produced.
pub fn key_name(key: Key, shift: bool) -> Option<String> {
    use Key::*;
    let named = match key {
        ArrowDown => "ArrowDown",
        ArrowLeft => "ArrowLeft",
        ArrowRight => "ArrowRight",
        ArrowUp => "ArrowUp",
        Escape => "Escape",
        Tab => "Tab",
        Backspace => "Backspace",
        Enter => "Enter",
        Space => " ",
        Insert => "Insert",
        Delete => "Delete",
        Home => "Home",
        End => "End",
        PageUp => "PageUp",
        PageDown => "PageDown",
        F1 => "F1",
        F2 => "F2",
        F3 => "F3",
        F4 => "F4",
        F5 => "F5",
        F6 => "F6",
        F7 => "F7",
        F8 => "F8",
        F9 => "F9",
        F10 => "F10",
        F11 => "F11",
        F12 => "F12",
        Minus => "-",
        Plus => "+",
        Equals => "=",
        Comma => ",",
        Period => ".",
        Colon => ":",
        Semicolon => ";",
        Slash => "/",
        Backslash => "\\",
        Pipe => "|",
        Questionmark => "?",
        Exclamationmark => "!",
        OpenBracket => "[",
        CloseBracket => "]",
        OpenCurlyBracket => "{",
        CloseCurlyBracket => "}",
        Backtick => "`",
        Quote => "'",
        _ => "",
    };
    if !named.is_empty() {
        return Some(named.to_string());
    }
    // Letters ("A".."Z") and digits ("0".."9").
    let n = key.name();
    let mut chars = n.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphabetic() => {
            Some(if shift { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() }.to_string())
        }
        (Some(c), None) if c.is_ascii_digit() => Some(c.to_string()),
        _ => None,
    }
}

fn rdev_name(k: RKey) -> &'static str {
    match k {
        RKey::ControlLeft | RKey::ControlRight => "Control",
        _ => "Meta",
    }
}

/// The modifier keys held on the helper's side, named for the remote computer.
pub fn remote_modifiers(m: Modifiers, swap: bool) -> BTreeSet<&'static str> {
    let mut held = BTreeSet::new();
    if m.shift {
        held.insert("Shift");
    }
    if m.alt {
        held.insert("Alt");
    }
    let mut add = |k: RKey| {
        held.insert(rdev_name(if swap { keymap::swap_ctrl_cmd(k) } else { k }));
    };
    if m.ctrl {
        add(RKey::ControlLeft);
    }
    if m.mac_cmd {
        add(RKey::MetaLeft);
    }
    held
}

fn button_code(b: PointerButton) -> Option<u8> {
    match b {
        PointerButton::Primary => Some(0),
        PointerButton::Middle => Some(1),
        PointerButton::Secondary => Some(2),
        _ => None,
    }
}

/// What the viewer window keeps between frames.
struct State {
    session: Arc<Session>,
    swap: bool,
    texture: Option<TextureHandle>,
    seq: u64,
    keys: HashMap<Key, String>,
    buttons: HashSet<u8>,
    mods: BTreeSet<&'static str>,
    wheel: f32,
    last_move: Option<Instant>,
    /// The window was closed or End was clicked.
    closed: bool,
}

impl State {
    fn send(&self, i: Input) {
        self.session.send(&i);
    }

    /// Release every key, modifier and button still held on the remote computer.
    fn release_all(&mut self) {
        for (_, k) in self.keys.drain() {
            self.session.send(&Input::Key { k, down: false });
        }
        for k in std::mem::take(&mut self.mods) {
            self.session.send(&Input::Key { k: k.into(), down: false });
        }
        for b in self.buttons.drain() {
            self.session.send(&Input::Up { b });
        }
        self.wheel = 0.0;
    }

    fn tap(&self, k: &str) {
        self.send(Input::Key { k: k.into(), down: true });
        self.send(Input::Key { k: k.into(), down: false });
    }

    fn update_texture(&mut self, ctx: &egui::Context) {
        let (seq, frame) = self.session.frame();
        if seq == self.seq {
            return;
        }
        self.seq = seq;
        let Some(f) = frame else { return };
        let img = egui::ColorImage::from_rgba_unmultiplied([f.width as usize, f.height as usize], &f.rgba);
        match &mut self.texture {
            Some(t) => t.set(img, TextureOptions::LINEAR),
            None => self.texture = Some(ctx.load_texture("remote-screen", img, TextureOptions::LINEAR)),
        }
    }

    fn handle_input(&mut self, ctx: &egui::Context, screen: Rect) {
        let (events, modifiers, focused) =
            ctx.input(|i| (i.events.clone(), i.modifiers, i.viewport().focused.unwrap_or(true)));
        if !focused {
            self.release_all();
            return;
        }
        let frac = |p: Pos2| Input::Move {
            x: ((p.x - screen.min.x) / screen.width()).clamp(0.0, 1.0) as f64,
            y: ((p.y - screen.min.y) / screen.height()).clamp(0.0, 1.0) as f64,
        };

        // Modifiers first, so Ctrl is down before the C of Ctrl+C.
        let now_held = remote_modifiers(modifiers, self.swap);
        for k in self.mods.difference(&now_held) {
            self.send(Input::Key { k: (*k).into(), down: false });
        }
        for k in now_held.difference(&self.mods) {
            self.send(Input::Key { k: (*k).into(), down: true });
        }
        self.mods = now_held;

        for ev in events {
            match ev {
                Event::PointerMoved(p) if screen.contains(p) => {
                    let now = Instant::now();
                    if self.last_move.is_none_or(|t| now.duration_since(t) >= MOVE_EVERY) {
                        self.last_move = Some(now);
                        self.send(frac(p));
                    }
                }
                Event::PointerButton { pos, button, pressed, .. } => {
                    let Some(b) = button_code(button) else { continue };
                    if pressed && screen.contains(pos) {
                        self.send(frac(pos));
                        self.send(Input::Down { b });
                        self.buttons.insert(b);
                    } else if !pressed && self.buttons.remove(&b) {
                        // Released outside the picture: still release it remotely.
                        if screen.contains(pos) {
                            self.send(frac(pos));
                        }
                        self.send(Input::Up { b });
                    }
                }
                Event::MouseWheel { unit, delta, .. } => {
                    if !ctx.pointer_latest_pos().is_some_and(|p| screen.contains(p)) {
                        continue;
                    }
                    // egui: positive y moves the content down (scrolling up).
                    self.wheel -= match unit {
                        MouseWheelUnit::Point => delta.y,
                        MouseWheelUnit::Line => delta.y * 33.0,
                        MouseWheelUnit::Page => delta.y * screen.height(),
                    };
                    while self.wheel.abs() >= WHEEL_STEP {
                        let s = self.wheel.signum();
                        self.send(Input::Wheel { dy: s as i32 });
                        self.wheel -= WHEEL_STEP * s;
                    }
                }
                Event::Key { key, pressed, .. } => {
                    if pressed {
                        if let Some(k) = key_name(key, modifiers.shift) {
                            self.keys.insert(key, k.clone());
                            self.send(Input::Key { k, down: true });
                        }
                    } else if let Some(k) = self.keys.remove(&key) {
                        self.send(Input::Key { k, down: false });
                    }
                }
                // egui turns these shortcuts into their own events; the modifier is
                // already held on the remote computer.
                Event::Copy => self.tap("c"),
                Event::Cut => self.tap("x"),
                Event::Paste(_) => self.tap("v"),
                Event::WindowFocused(false) => self.release_all(),
                _ => {}
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) {
            self.release_all();
            self.closed = true;
        }
        self.update_texture(&ctx);
        let s = self.session.clone();
        let ended = s.is_ended();
        let control = s.mode == Mode::Control && !ended;

        egui::Frame::new().fill(Color32::BLACK).show(ui, |ui| {
            egui::Frame::new().fill(ui.visuals().panel_fill).inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&s.name).strong());
                    let status = if ended {
                        "session ended".to_string()
                    } else {
                        format!("{} · {} · {}", s.peer, s.os, s.mode.label())
                    };
                    ui.label(RichText::new(status).small().weak());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !ended && ui.button("End session").clicked() {
                            self.release_all();
                            s.end();
                            self.closed = true;
                        }
                        if control {
                            ui.label(RichText::new("Mouse and keyboard go to this computer").small().weak());
                        }
                    });
                });
            });

            let area = ui.available_rect_before_wrap();
            let resp = ui.allocate_rect(area, if control { Sense::click_and_drag() } else { Sense::hover() });
            if let Some(tex) = &self.texture {
                let size = tex.resolution_vec2();
                let k = (area.width() / size.x).min(area.height() / size.y);
                let screen = Rect::from_center_size(area.center(), size * k);
                ui.painter().image(tex.id(), screen, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                if control {
                    // The screen keeps the keyboard focus, with Tab, arrows and Escape
                    // passed through: Tab must never move to (and Space press) "End session".
                    resp.request_focus();
                    let filter = egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
                    ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, filter));
                    self.handle_input(&ctx, screen);
                }
            } else {
                let text = if ended { "Session ended" } else { "Waiting for the first picture…" };
                ui.painter().text(area.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(16.0), Color32::GRAY);
            }
        });
        if ended {
            self.release_all();
        }
        ctx.request_repaint_after(FRAME_POLL);
    }
}

/// A viewer window for one session.
pub struct Viewer {
    id: ViewportId,
    title: String,
    state: Arc<Mutex<State>>,
}

impl Viewer {
    pub fn new(session: Arc<Session>) -> Viewer {
        let swap = keymap::swap_needed(std::env::consts::OS, &session.os);
        let title = format!("{} · 1share Remote", session.name);
        Viewer {
            id: ViewportId::from_hash_of(("remote-viewer", &session.id)),
            title,
            state: Arc::new(Mutex::new(State {
                session,
                swap,
                texture: None,
                seq: 0,
                keys: HashMap::new(),
                buttons: HashSet::new(),
                mods: BTreeSet::new(),
                wheel: 0.0,
                last_move: None,
                closed: false,
            })),
        }
    }

    pub fn session_id(&self) -> String {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).session.id.clone()
    }

    pub fn focus(&self, ctx: &egui::Context) {
        ctx.send_viewport_cmd_to(self.id, ViewportCommand::Focus);
    }

    /// Keep the window on screen; call every frame of the main window.
    /// Returns false once it was closed.
    pub fn show(&self, ctx: &egui::Context) -> bool {
        if self.state.lock().unwrap_or_else(|e| e.into_inner()).closed {
            return false;
        }
        let state = self.state.clone();
        let builder = ViewportBuilder::default()
            .with_title(&self.title)
            .with_inner_size([1100.0, 700.0])
            .with_min_inner_size([480.0, 320.0]);
        ctx.show_viewport_deferred(self.id, builder, move |ui, _class: ViewportClass| {
            state.lock().unwrap_or_else(|e| e.into_inner()).ui(ui);
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_get_browser_names() {
        assert_eq!(key_name(Key::A, false).as_deref(), Some("a"));
        assert_eq!(key_name(Key::A, true).as_deref(), Some("A"));
        assert_eq!(key_name(Key::Num7, true).as_deref(), Some("7"));
        assert_eq!(key_name(Key::Enter, false).as_deref(), Some("Enter"));
        assert_eq!(key_name(Key::Space, false).as_deref(), Some(" "));
        assert_eq!(key_name(Key::Minus, false).as_deref(), Some("-"));
        assert_eq!(key_name(Key::ArrowLeft, false).as_deref(), Some("ArrowLeft"));
        assert_eq!(key_name(Key::F35, false), None);
    }

    #[test]
    fn ctrl_and_cmd_swap_between_mac_and_pc() {
        let ctrl = Modifiers { ctrl: true, ..Default::default() };
        let cmd = Modifiers { mac_cmd: true, command: true, ..Default::default() };
        assert_eq!(remote_modifiers(ctrl, false), BTreeSet::from(["Control"]));
        assert_eq!(remote_modifiers(ctrl, true), BTreeSet::from(["Meta"]));
        assert_eq!(remote_modifiers(cmd, true), BTreeSet::from(["Control"]));
        let shift_alt = Modifiers { shift: true, alt: true, ..Default::default() };
        assert_eq!(remote_modifiers(shift_alt, true), BTreeSet::from(["Alt", "Shift"]));
    }
}
