// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! Assist mode: what 1share runs when it was downloaded from a Remote link.
//!
//! `main` picks it from the program's own file name (`super::launch`) before anything
//! of the normal app starts: no tray, no tabs, no settings read or written, nothing
//! left behind. One small window, always on top:
//!
//!   1. The session in the name (or `1share assist LINK`) is checked with the helper
//!      (`/c/<token>`, which doesn't use the link up). A used or expired link (the copy
//!      run a second time), an unreachable helper or no session at all shows a box to
//!      paste the new link.
//!   2. Allow control / View only / Deny.
//!   3. "Your screen is shared · Stop" while the screen goes to the helper and, with
//!      control, their mouse and keyboard play back here.
//!   4. The program exits when the session ends: End from the helper, Stop, or
//!      closing the window.
//!
//! `main` makes the process DPI aware first (`platform::init`), so xcap's pixels and
//! enigo's mouse positions agree at 125 % / 150 % display scaling.
//!
//! PREVIEW: traffic is NOT encrypted. Use only on your own computers / test network.

use super::stream::{primary_screen, spawn_capture};
use super::{parse_link, Input, Launch, Target};
use crate::app::theme::{apply_theme, big_button, icon_rgba, ACCENT, BG, ERR, MUTED, TEXT, WARN};
use crate::log;
use eframe::egui::{self, Margin, Pos2, RichText, Sense, Vec2, ViewportCommand};
use enigo::{Axis, Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

/// How long one read waits before Assist checks for frames to send.
const POLL: Duration = Duration::from_millis(10);
/// Connecting to the helper and its answer when checking a link.
const CHECK_TIMEOUT: Duration = Duration::from_secs(4);
/// After Stop: how long to wait for the helper to confirm the close.
const CLOSE_WAIT: Duration = Duration::from_millis(500);
/// The window while asking, and the sharing bar.
const ASK_SIZE: [f32; 2] = [420.0, 350.0];
const BAR_SIZE: [f32; 2] = [400.0, 48.0];

// ---------------------------------------------------------------- the link

/// What the helper said about a link.
#[derive(Debug, Clone, PartialEq)]
pub enum LinkCheck {
    Good,
    /// Used up or expired.
    Gone,
    /// Too many wrong links from this computer's address.
    TooMany,
    Unreachable(String),
}

/// Asks the helper whether the link still works, without using it up.
pub fn check_link(t: &Target) -> LinkCheck {
    let Some(addr) = t.host.to_socket_addrs().ok().and_then(|mut a| a.next()) else {
        return LinkCheck::Unreachable(format!("can't find {}", t.host));
    };
    let mut s = match TcpStream::connect_timeout(&addr, CHECK_TIMEOUT) {
        Ok(s) => s,
        Err(e) => return LinkCheck::Unreachable(e.to_string()),
    };
    let _ = s.set_read_timeout(Some(CHECK_TIMEOUT));
    let _ = s.set_write_timeout(Some(CHECK_TIMEOUT));
    // The token is letters, digits and a dash (parse_link checked it).
    if let Err(e) = write!(s, "GET /c/{} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n", t.token, t.host) {
        return LinkCheck::Unreachable(e.to_string());
    }
    let mut answer = Vec::new();
    let _ = s.take(1024).read_to_end(&mut answer);
    let answer = String::from_utf8_lossy(&answer);
    match answer.split(' ').nth(1).and_then(|c| c.parse::<u16>().ok()) {
        Some(200) => LinkCheck::Good,
        Some(410) => LinkCheck::Gone,
        Some(429) => LinkCheck::TooMany,
        Some(other) => LinkCheck::Unreachable(format!("unexpected answer {other}")),
        None => LinkCheck::Unreachable("no answer".into()),
    }
}

/// Why the paste box is shown, in words for the person being helped.
fn link_note(check: &LinkCheck, host: &str) -> String {
    match check {
        LinkCheck::Good => String::new(),
        LinkCheck::Gone => "This link was already used or has expired. Ask IT for a new link and paste it here.".into(),
        LinkCheck::TooMany => "Too many wrong links from this computer. Wait a minute, then paste the link again.".into(),
        LinkCheck::Unreachable(e) => format!(
            "Can't reach IT's computer ({host}). Check that you're on the office network, or ask IT for a new link.\n({e})"
        ),
    }
}

// ---------------------------------------------------------------- the window's stages

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Allow {
    Control,
    View,
}

impl Allow {
    fn query(self) -> &'static str {
        match self {
            Allow::Control => "control",
            Allow::View => "view",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Allow::Control => "control allowed",
            Allow::View => "view only",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stage {
    /// Asking the helper whether the link still works.
    Checking(Target),
    /// Allow control / View only / Deny.
    Ask(Target),
    /// The paste box. `note` says why (empty when started without a session).
    Link { note: String, typed: String, bad: bool },
    Connecting(Allow),
    /// The sharing bar.
    Shared(Allow),
    /// Something that a new link won't fix (no screen found).
    Problem(String),
}

impl Stage {
    fn link(note: String) -> Stage {
        Stage::Link { note, typed: String::new(), bad: false }
    }
}

/// The first stage for how 1share was started.
pub fn first_stage(launch: Launch) -> Stage {
    match launch {
        Launch::Session(t) => Stage::Checking(t),
        Launch::AskForLink | Launch::App => Stage::link(String::new()),
    }
}

/// After the check: ask Allow for a good link, else ask for a new link.
pub fn after_check(t: Target, check: LinkCheck) -> Stage {
    match check {
        LinkCheck::Good => Stage::Ask(t),
        other => Stage::link(link_note(&other, &t.host)),
    }
}

/// From the check and session threads to the window.
enum Event {
    Checked(Target, LinkCheck),
    Connected,
    /// The helper refused the connection or couldn't be reached.
    Refused(String, LinkCheck),
    Problem(String),
    Ended,
}

/// Between the window and the session thread.
#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    running: AtomicBool,
}

/// Clears `running` however the session thread ends.
struct RunningGuard(Arc<Shared>);

impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::Release);
    }
}

enum Action {
    Choose(Allow),
    Submit,
    Close,
}

struct AssistApp {
    stage: Stage,
    target: Option<Target>,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
    shared: Arc<Shared>,
    ctx: egui::Context,
    /// Debug builds only: skips the Allow question in automated tests.
    test_allow: Option<Allow>,
}

impl AssistApp {
    fn new(cc: &eframe::CreationContext<'_>, first: Stage, shared: Arc<Shared>) -> AssistApp {
        apply_theme(&cc.egui_ctx);
        let (tx, rx) = mpsc::channel();
        #[cfg(debug_assertions)]
        let test_allow = match std::env::var("ONESHARE_ASSIST_TEST_ALLOW").as_deref() {
            Ok("control") => Some(Allow::Control),
            Ok("view") => Some(Allow::View),
            _ => None,
        };
        #[cfg(not(debug_assertions))]
        let test_allow = None;
        let mut app = AssistApp { stage: Stage::link(String::new()), target: None, tx, rx, shared, ctx: cc.egui_ctx.clone(), test_allow };
        app.go(first);
        app
    }

    fn send(tx: &mpsc::Sender<Event>, ctx: &egui::Context, e: Event) {
        let _ = tx.send(e);
        ctx.request_repaint();
    }

    /// Moves to a stage, starting what it needs.
    fn go(&mut self, stage: Stage) {
        match &stage {
            Stage::Checking(t) => {
                log!("[assist] checking the link with {}", t.host);
                let (t, tx, ctx) = (t.clone(), self.tx.clone(), self.ctx.clone());
                thread::spawn(move || {
                    let c = check_link(&t);
                    Self::send(&tx, &ctx, Event::Checked(t, c));
                });
            }
            Stage::Ask(t) => {
                self.target = Some(t.clone());
                if let Some(a) = self.test_allow {
                    return self.choose(a);
                }
            }
            Stage::Link { note, .. } => log!("[assist] asking for a new link: {}", if note.is_empty() { "no session given" } else { note }),
            Stage::Shared(a) => {
                log!("[assist] connected: the screen is shared ({})", a.label());
                // The small bar, top centre of the screen.
                self.ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::from(BAR_SIZE)));
                if let Some(m) = self.ctx.input(|i| i.viewport().monitor_size) {
                    self.ctx.send_viewport_cmd(ViewportCommand::OuterPosition(Pos2::new(((m.x - BAR_SIZE[0]) / 2.0).max(0.0), 12.0)));
                }
            }
            Stage::Problem(p) => log!("[assist] {p}"),
            Stage::Connecting(_) => {}
        }
        self.stage = stage;
    }

    fn choose(&mut self, allow: Allow) {
        let Some(t) = self.target.clone() else { return };
        self.shared.running.store(true, Ordering::Release);
        let (shared, tx, ctx) = (self.shared.clone(), self.tx.clone(), self.ctx.clone());
        thread::Builder::new()
            .name("assist-session".into())
            .spawn(move || {
                let _running = RunningGuard(shared.clone());
                let e = run_session(&t, allow, &shared, &|e| Self::send(&tx, &ctx, e));
                Self::send(&tx, &ctx, e);
            })
            .expect("start the session thread");
        self.go(Stage::Connecting(allow));
    }

    fn handle_events(&mut self) {
        while let Ok(e) = self.rx.try_recv() {
            match e {
                Event::Checked(t, c) => {
                    if matches!(self.stage, Stage::Checking(_)) {
                        self.go(after_check(t, c));
                    }
                }
                Event::Connected => {
                    if let Stage::Connecting(a) = self.stage {
                        self.go(Stage::Shared(a));
                    }
                }
                Event::Refused(host, c) => self.go(Stage::link(link_note(&c, &host))),
                Event::Problem(p) => self.go(Stage::Problem(p)),
                Event::Ended => {
                    log!("[assist] session ended");
                    self.ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
    }

    fn ask_ui(ui: &mut egui::Ui, t: &Target) -> Option<Action> {
        ui.label(RichText::new("IT wants to see your screen").size(20.0).strong());
        let from = t.host.split(':').next().unwrap_or(&t.host);
        ui.label(RichText::new(format!("From {from}. Only allow this if you asked for help.")).small().color(MUTED));
        ui.add_space(6.0);
        let mut act = None;
        if big_button(ui, "Allow control", ACCENT, true) {
            act = Some(Action::Choose(Allow::Control));
        }
        ui.label(RichText::new("They see your screen and can use your mouse and keyboard.").small().color(MUTED));
        if big_button(ui, "View only", TEXT, true) {
            act = Some(Action::Choose(Allow::View));
        }
        ui.label(RichText::new("They only see your screen.").small().color(MUTED));
        if big_button(ui, "Deny", ERR, true) {
            act = Some(Action::Close);
        }
        ui.label(RichText::new("You can stop at any time.").small().color(MUTED));
        act
    }

    fn link_ui(ui: &mut egui::Ui, note: &str, typed: &mut String, bad: bool) -> Option<Action> {
        ui.label(RichText::new("Paste the link from IT").size(20.0).strong());
        if !note.is_empty() {
            ui.label(RichText::new(note).small().color(WARN));
        }
        ui.add_space(4.0);
        let edit = egui::TextEdit::singleline(typed)
            .hint_text("http://192.168.1.20:24810/j/K7Q2-9PXM")
            .font(egui::TextStyle::Monospace)
            .desired_width(ui.available_width());
        let resp = ui.add(edit);
        if typed.is_empty() && !resp.has_focus() {
            resp.request_focus();
        }
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if bad {
            ui.label(RichText::new("That doesn't look like a 1share link (http://…/j/XXXX-XXXX).").small().color(ERR));
        }
        ui.add_space(4.0);
        let ready = !typed.trim().is_empty();
        let mut act = None;
        if big_button(ui, "Continue", ACCENT, ready) || (enter && ready) {
            act = Some(Action::Submit);
        }
        if ui.button("Close").clicked() {
            act = Some(Action::Close);
        }
        act
    }

    fn bar_ui(ui: &mut egui::Ui, a: Allow) -> Option<Action> {
        let mut act = None;
        ui.horizontal_centered(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::new(12.0, 18.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 6.0, ERR);
            ui.label(RichText::new("Your screen is shared").strong());
            ui.label(RichText::new(format!("· {}", a.label())).small().color(MUTED));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let stop = egui::Button::new(RichText::new("Stop").strong().color(BG)).fill(ERR);
                if ui.add(stop).clicked() {
                    act = Some(Action::Close);
                }
            });
        });
        act
    }

    fn waiting_ui(ui: &mut egui::Ui, text: &str) {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| {
            ui.add(egui::Spinner::new().size(28.0));
            ui.label(RichText::new(text).color(MUTED));
        });
    }
}

impl eframe::App for AssistApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_events();
        if ctx.input(|i| i.viewport().close_requested()) {
            // Closing the window stops sharing; the session thread says goodbye.
            self.shared.stop.store(true, Ordering::Release);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let bar = matches!(self.stage, Stage::Shared(_));
        let margin = if bar { Margin::symmetric(12, 6) } else { Margin::symmetric(18, 14) };
        let act = egui::Frame::new()
            .fill(BG)
            .inner_margin(margin)
            .show(ui, |ui| match &mut self.stage {
                Stage::Checking(_) => {
                    Self::waiting_ui(ui, "Connecting to IT's computer…");
                    None
                }
                Stage::Ask(t) => Self::ask_ui(ui, t),
                Stage::Link { note, typed, bad } => Self::link_ui(ui, note, typed, *bad),
                Stage::Connecting(_) => {
                    Self::waiting_ui(ui, "Connecting…");
                    None
                }
                Stage::Shared(a) => Self::bar_ui(ui, *a),
                Stage::Problem(p) => {
                    ui.label(RichText::new(p.as_str()).color(TEXT));
                    big_button(ui, "Close", ACCENT, true).then_some(Action::Close)
                }
            })
            .inner;
        match act {
            Some(Action::Choose(a)) => self.choose(a),
            Some(Action::Submit) => {
                if let Stage::Link { typed, bad, .. } = &mut self.stage {
                    match parse_link(typed) {
                        Some(t) => self.go(Stage::Checking(t)),
                        None => *bad = true,
                    }
                }
            }
            Some(Action::Close) => {
                self.shared.stop.store(true, Ordering::Release);
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            }
            None => {}
        }
    }
}

/// Assist mode, from start to exit.
pub fn run(launch: Launch) {
    let shared = Arc::new(Shared::default());
    let first = first_stage(launch);
    let icon = egui::IconData { rgba: icon_rgba(64, ACCENT), width: 64, height: 64 };
    let viewport = egui::ViewportBuilder::default()
        .with_title(crate::APP_NAME)
        .with_app_id("1share")
        .with_inner_size(ASK_SIZE)
        .with_resizable(false)
        .with_maximize_button(false)
        .with_minimize_button(false)
        .with_always_on_top()
        .with_icon(Arc::new(icon));
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let s2 = shared.clone();
    let r = eframe::run_native(crate::APP_NAME, options, Box::new(move |cc| Ok(Box::new(AssistApp::new(cc, first, s2)))));
    if let Err(e) = r {
        eprintln!("1share: can't open the window: {e}");
    }
    // The window is gone: stop sharing and give the session a moment to close cleanly.
    shared.stop.store(true, Ordering::Release);
    let t = Instant::now();
    while shared.running.load(Ordering::Acquire) && t.elapsed() < Duration::from_secs(2) {
        thread::sleep(Duration::from_millis(20));
    }
}

// ---------------------------------------------------------------- the session

/// Percent-encodes a query value (computer names can hold spaces, '&', '#' or non-ASCII).
pub fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn computer_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .or_else(|_| std::fs::read_to_string("/etc/hostname").map(|s| s.trim().to_string()))
        .unwrap_or_else(|_| "Unknown computer".into())
}

/// Browser key name -> enigo key.
pub fn map_key(k: &str) -> Option<Key> {
    Some(match k {
        "Enter" => Key::Return,
        "Backspace" => Key::Backspace,
        "Tab" => Key::Tab,
        "Escape" => Key::Escape,
        " " => Key::Space,
        "Delete" => Key::Delete,
        "Home" => Key::Home,
        "End" => Key::End,
        "PageUp" => Key::PageUp,
        "PageDown" => Key::PageDown,
        "ArrowLeft" => Key::LeftArrow,
        "ArrowRight" => Key::RightArrow,
        "ArrowUp" => Key::UpArrow,
        "ArrowDown" => Key::DownArrow,
        "Shift" => Key::Shift,
        "Control" => Key::Control,
        "Alt" => Key::Alt,
        "Meta" => Key::Meta,
        "CapsLock" => Key::CapsLock,
        "F1" => Key::F1,
        "F2" => Key::F2,
        "F3" => Key::F3,
        "F4" => Key::F4,
        "F5" => Key::F5,
        "F6" => Key::F6,
        "F7" => Key::F7,
        "F8" => Key::F8,
        "F9" => Key::F9,
        "F10" => Key::F10,
        "F11" => Key::F11,
        "F12" => Key::F12,
        s if s.chars().count() == 1 => Key::Unicode(s.chars().next()?),
        _ => return None,
    })
}

/// Plays the helper's mouse and keyboard on this computer (own thread: Enigo isn't Send on every OS).
fn input_thread(rx: mpsc::Receiver<String>, origin: (i32, i32), size: (u32, u32)) {
    let mut enigo = match Enigo::new(&Settings::default()) {
        Ok(e) => e,
        Err(e) => {
            log!("[assist] can't control the mouse and keyboard here: {e:?}");
            return;
        }
    };
    for msg in rx {
        let Ok(ev) = serde_json::from_str::<Input>(&msg) else { continue };
        let btn = |b: u8| match b {
            1 => Button::Middle,
            2 => Button::Right,
            _ => Button::Left,
        };
        let _ = match ev {
            Input::Move { x, y } => enigo.move_mouse(
                origin.0 + (x.clamp(0.0, 1.0) * size.0 as f64) as i32,
                origin.1 + (y.clamp(0.0, 1.0) * size.1 as f64) as i32,
                Coordinate::Abs,
            ),
            Input::Down { b } => enigo.button(btn(b), Direction::Press),
            Input::Up { b } => enigo.button(btn(b), Direction::Release),
            Input::Wheel { dy } => enigo.scroll(dy.signum(), Axis::Vertical),
            Input::Key { k, down } => match map_key(&k) {
                Some(key) => enigo.key(key, if down { Direction::Press } else { Direction::Release }),
                None => Ok(()),
            },
        };
    }
}

fn is_timeout(e: &tungstenite::Error) -> bool {
    matches!(e, tungstenite::Error::Io(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut))
}

fn tcp(ws: &WebSocket<MaybeTlsStream<TcpStream>>) -> Option<&TcpStream> {
    match ws.get_ref() {
        MaybeTlsStream::Plain(s) => Some(s),
        _ => None,
    }
}

/// Connects, then streams the screen and plays input until the helper ends the
/// session, the connection drops or `shared.stop` is set. `notify` gets `Connected`;
/// the returned event is how it ended.
fn run_session(target: &Target, allow: Allow, shared: &Shared, notify: &dyn Fn(Event)) -> Event {
    let Some(screen) = primary_screen() else {
        return Event::Problem("No screen was found to share.".into());
    };
    let (origin, size) = (screen.origin, screen.size);
    log!("[assist] screen: {} at {:?}, {}x{} (scale {})", screen.name, origin, size.0, size.1, screen.scale);

    let url = format!(
        "ws://{}/ws/agent?token={}&name={}&os={}&mode={}",
        target.host,
        url_encode(&target.token),
        url_encode(&computer_name()),
        std::env::consts::OS,
        allow.query()
    );
    let mut ws = match tungstenite::connect(&url) {
        Ok((ws, _)) => ws,
        Err(tungstenite::Error::Http(r)) if r.status().as_u16() == 410 => return Event::Refused(target.host.clone(), LinkCheck::Gone),
        Err(tungstenite::Error::Http(r)) if r.status().as_u16() == 429 => return Event::Refused(target.host.clone(), LinkCheck::TooMany),
        Err(e) => return Event::Refused(target.host.clone(), LinkCheck::Unreachable(e.to_string())),
    };
    // Short reads so frames go out while waiting for input; no delay for small input replies.
    if let Some(s) = tcp(&ws) {
        let _ = s.set_read_timeout(Some(POLL));
        let _ = s.set_nodelay(true);
    }
    notify(Event::Connected);

    let capturing = Arc::new(AtomicBool::new(true));
    let (ftx, frx) = mpsc::sync_channel::<Vec<u8>>(2);
    spawn_capture(capturing.clone(), ftx);

    // Input from the helper (ignored in View only mode).
    let (itx, irx) = mpsc::channel::<String>();
    if allow == Allow::Control {
        thread::spawn(move || input_thread(irx, origin, size));
    }

    'session: loop {
        if shared.stop.load(Ordering::Acquire) {
            // Stop or the window closed: tell the helper, wait briefly for its reply.
            let _ = ws.close(None);
            let _ = ws.flush();
            let t = Instant::now();
            while t.elapsed() < CLOSE_WAIT {
                match ws.read() {
                    Ok(_) => {}
                    Err(e) if is_timeout(&e) => {}
                    Err(_) => break,
                }
            }
            break;
        }
        // Everything captured so far goes out first.
        loop {
            match frx.try_recv() {
                Ok(f) => {
                    if ws.send(Message::Binary(f)).is_err() {
                        break 'session;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => break 'session,
            }
        }
        match ws.read() {
            Ok(Message::Text(t)) => {
                if allow == Allow::Control {
                    let _ = itx.send(t);
                }
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(e) if is_timeout(&e) => {}
            Err(_) => break,
        }
    }
    capturing.store(false, Ordering::Relaxed);
    Event::Ended
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> Target {
        Target { host: "192.168.1.20:24810".into(), token: "K7Q2-9PXM".into() }
    }

    #[test]
    fn computer_names_are_query_safe() {
        assert_eq!(url_encode("Sam's PC & co"), "Sam%27s%20PC%20%26%20co");
        assert_eq!(url_encode("Büro-1"), "B%C3%BCro-1");
    }

    #[test]
    fn browser_key_names_map_to_keys() {
        assert_eq!(map_key("Enter"), Some(Key::Return));
        assert_eq!(map_key("A"), Some(Key::Unicode('A')));
        assert_eq!(map_key(" "), Some(Key::Space));
        assert_eq!(map_key("Control"), Some(Key::Control));
        assert_eq!(map_key("NoSuchKey"), None);
    }

    #[test]
    fn a_session_name_checks_its_link_first() {
        assert_eq!(first_stage(Launch::Session(target())), Stage::Checking(target()));
        assert!(matches!(first_stage(Launch::AskForLink), Stage::Link { ref note, .. } if note.is_empty()));
    }

    #[test]
    fn a_good_link_asks_allow() {
        assert_eq!(after_check(target(), LinkCheck::Good), Stage::Ask(target()));
    }

    #[test]
    fn a_used_or_expired_link_asks_for_a_new_one() {
        let Stage::Link { note, typed, bad } = after_check(target(), LinkCheck::Gone) else { panic!("not the paste box") };
        assert!(note.contains("already used or has expired"), "{note}");
        assert!(typed.is_empty() && !bad);
        let Stage::Link { note, .. } = after_check(target(), LinkCheck::TooMany) else { panic!() };
        assert!(note.contains("Wait a minute"), "{note}");
        let Stage::Link { note, .. } = after_check(target(), LinkCheck::Unreachable("refused".into())) else { panic!() };
        assert!(note.contains("192.168.1.20:24810") && note.contains("refused"), "{note}");
    }
}
