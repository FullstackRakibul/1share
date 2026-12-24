// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! 1share Assist: the portable program the person being helped runs (nothing is installed).
//!
//! The file name carries the helper's address and the one-time token:
//!   1share-assist_192.168.1.20-24810_K7Q2-9PXM.exe
//! It can also be started by hand:  1share-assist --host 192.168.1.20:24810 --token K7Q2-9PXM
//!
//! PREVIEW: traffic is NOT encrypted. Use only on your own computers / test network.

use super::stream::{primary_screen, spawn_capture};
use super::{parse_assist_file_name, Input, Target};
use enigo::{Axis, Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use std::io;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

/// How long one read waits before Assist checks for frames to send.
const POLL: Duration = Duration::from_millis(10);

/// `--host` / `--token` from the command line, else the program's own file name.
fn find_target() -> Option<Target> {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    if let (Some(host), Some(token)) = (arg("--host"), arg("--token")) {
        return Some(Target { host, token });
    }
    let exe = std::env::current_exe().ok()?;
    parse_assist_file_name(&exe.file_name()?.to_string_lossy())
}

/// Percent-encodes a query value (computer names can hold spaces, '&', '#' or non-ASCII).
pub fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Windows: without this, xcap reports physical pixels while enigo scales mouse positions
/// against the logical (DPI-scaled) screen, so clicks miss at 125 % / 150 % display scaling.
/// Must run before any window (the Allow dialog) is created.
#[cfg(windows)]
fn make_dpi_aware() {
    use windows_sys::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}
#[cfg(not(windows))]
fn make_dpi_aware() {}

fn computer_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .or_else(|_| std::fs::read_to_string("/etc/hostname").map(|s| s.trim().to_string()))
        .unwrap_or_else(|_| "Unknown computer".into())
}

fn ask_permission() -> Option<&'static str> {
    let r = MessageDialog::new()
        .set_level(MessageLevel::Warning)
        .set_title("1share Assist")
        .set_description(
            "Someone from IT wants to see this screen.\n\n\
            Allow control: they can see the screen and use the mouse and keyboard.\n\
            View only: they can only see the screen.\n\n\
            Only allow this if you asked for help. Close this program at any time to stop.",
        )
        .set_buttons(MessageButtons::YesNoCancelCustom("Allow control".into(), "View only".into(), "Deny".into()))
        .show();
    match r {
        MessageDialogResult::Custom(s) if s == "Allow control" => Some("control"),
        MessageDialogResult::Custom(s) if s == "View only" => Some("view"),
        MessageDialogResult::Yes => Some("control"),
        MessageDialogResult::No => Some("view"),
        _ => None,
    }
}

fn message(text: &str) {
    let _ = MessageDialog::new().set_title("1share Assist").set_description(text).show();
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
            eprintln!("Cannot control the mouse/keyboard here: {e:?}");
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

/// The whole of 1share Assist.
pub fn run() {
    make_dpi_aware();
    let Some(target) = find_target() else {
        eprintln!("This file doesn't know where to connect (name: {:?}).", std::env::current_exe().ok());
        message("This file doesn't know where to connect. Download it again from the link IT sent you.");
        return;
    };
    // Debug builds only: lets automated tests skip the dialog. Release builds always ask.
    #[cfg(debug_assertions)]
    let test_allow = std::env::var("ONESHARE_ASSIST_TEST_ALLOW").ok();
    #[cfg(not(debug_assertions))]
    let test_allow: Option<String> = None;
    let mode = match test_allow.as_deref() {
        Some("control") => "control",
        Some("view") => "view",
        _ => match ask_permission() {
            Some(m) => m,
            None => return,
        },
    };

    let Some(screen) = primary_screen() else {
        eprintln!("No screen found.");
        return;
    };
    let (origin, size) = (screen.origin, screen.size);
    println!("Screen: {} at {:?}, {}x{} (scale {})", screen.name, origin, size.0, size.1, screen.scale);

    let url = format!(
        "ws://{}/ws/agent?token={}&name={}&os={}&mode={}",
        target.host,
        url_encode(&target.token),
        url_encode(&computer_name()),
        std::env::consts::OS,
        mode
    );
    let mut ws = match tungstenite::connect(&url) {
        Ok((ws, _)) => ws,
        Err(e) => {
            eprintln!("Could not connect to {}: {e}", target.host);
            message(&format!(
                "Could not connect to IT's computer ({}).\nThe link may have expired: ask for a new one.\n\n{e}",
                target.host
            ));
            return;
        }
    };
    // Short reads so frames go out while waiting for input; no delay for small input replies.
    if let Some(s) = tcp(&ws) {
        let _ = s.set_read_timeout(Some(POLL));
        let _ = s.set_nodelay(true);
    }
    println!("Connected. Your screen is shared ({mode}). Close this window to stop.");

    let running = Arc::new(AtomicBool::new(true));
    let (ftx, frx) = mpsc::sync_channel::<Vec<u8>>(2);
    spawn_capture(running.clone(), ftx);

    // Input from the helper (ignored in View only mode).
    let (itx, irx) = mpsc::channel::<String>();
    if mode == "control" {
        std::thread::spawn(move || input_thread(irx, origin, size));
    }

    'session: loop {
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
                if mode == "control" {
                    let _ = itx.send(t);
                }
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(e) if is_timeout(&e) => {}
            Err(_) => break,
        }
    }
    running.store(false, Ordering::Relaxed);
    println!("Session ended.");
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
