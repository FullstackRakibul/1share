// 1share Assist prototype: the portable program the employee runs (nothing is installed).
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later
//
// The file name carries the helper's address and the one-time token:
//   1share-assist_192.168.1.20-24810_K7Q2-9PXM.exe
// It can also be started by hand:  1share-assist --host 192.168.1.20:24810 --token K7Q2-9PXM
//
// PROTOTYPE: traffic is NOT encrypted. Use only on your own computers / test network.

use enigo::{Axis, Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use futures_util::{SinkExt, StreamExt};
use image::{codecs::jpeg::JpegEncoder, imageops::FilterType, DynamicImage};
use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use serde::Deserialize;
use std::{
    sync::{atomic::{AtomicBool, Ordering}, mpsc as smpsc, Arc},
    time::{Duration, Instant},
};
use tokio_tungstenite::tungstenite::Message;

const MAX_WIDTH: u32 = 1600;
const JPEG_QUALITY: u8 = 60;
const FRAME_EVERY: Duration = Duration::from_millis(100); // up to 10 frames a second

struct Target { host: String, token: String }

/// Reads `1share-assist_<ip>-<port>_<TOKEN>` from the program's own file name,
/// or `--host` / `--token` from the command line.
fn find_target() -> Option<Target> {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    if let (Some(host), Some(token)) = (arg("--host"), arg("--token")) {
        return Some(Target { host, token });
    }
    let exe = std::env::current_exe().ok()?;
    // Not file_stem(): the IP address has dots, and Mac/Linux files have no extension.
    let name = exe.file_name()?.to_string_lossy().to_string();
    let stem = name.strip_suffix(".exe").unwrap_or(&name).to_string();
    // Browsers add " (1)" to repeated downloads: drop it.
    let stem = stem.split(' ').next()?.to_string();
    let rest = stem.strip_prefix("1share-assist_")?;
    let (addr, token) = rest.split_once('_')?;
    let (ip, port) = addr.rsplit_once('-')?;
    if ip.is_empty() || port.parse::<u16>().is_err() || token.len() != 9 { return None; }
    Some(Target { host: format!("{ip}:{port}"), token: token.to_string() })
}

/// Percent-encodes a query value (computer names can hold spaces, '&', '#' or non-ASCII).
fn url_encode(s: &str) -> String {
    s.bytes().map(|b| match b {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
        _ => format!("%{b:02X}"),
    }).collect()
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

/// The screen that is shared: the primary one (monitor picker comes in v1).
fn primary_monitor() -> Option<xcap::Monitor> {
    let monitors = xcap::Monitor::all().ok()?;
    monitors.iter().find(|m| m.is_primary()).or(monitors.first()).cloned()
}

fn computer_name() -> String {
    std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME"))
        .or_else(|_| std::fs::read_to_string("/etc/hostname").map(|s| s.trim().to_string()))
        .unwrap_or_else(|_| "Unknown computer".into())
}

fn ask_permission() -> Option<&'static str> {
    let r = MessageDialog::new()
        .set_level(MessageLevel::Warning)
        .set_title("1share Assist")
        .set_description("Someone from IT wants to see this screen.\n\n\
            Allow control: they can see the screen and use the mouse and keyboard.\n\
            View only: they can only see the screen.\n\n\
            Only allow this if you asked for help. Close this program at any time to stop.")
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

#[derive(Deserialize)]
#[serde(tag = "t")]
enum Input {
    #[serde(rename = "move")] Move { x: f64, y: f64 },
    #[serde(rename = "down")] Down { b: u8 },
    #[serde(rename = "up")] Up { b: u8 },
    #[serde(rename = "wheel")] Wheel { dy: i32 },
    #[serde(rename = "key")] KeyEv { k: String, down: bool },
}

fn map_key(k: &str) -> Option<Key> {
    Some(match k {
        "Enter" => Key::Return, "Backspace" => Key::Backspace, "Tab" => Key::Tab, "Escape" => Key::Escape,
        " " => Key::Space, "Delete" => Key::Delete, "Home" => Key::Home, "End" => Key::End,
        "PageUp" => Key::PageUp, "PageDown" => Key::PageDown,
        "ArrowLeft" => Key::LeftArrow, "ArrowRight" => Key::RightArrow, "ArrowUp" => Key::UpArrow, "ArrowDown" => Key::DownArrow,
        "Shift" => Key::Shift, "Control" => Key::Control, "Alt" => Key::Alt, "Meta" => Key::Meta, "CapsLock" => Key::CapsLock,
        "F1" => Key::F1, "F2" => Key::F2, "F3" => Key::F3, "F4" => Key::F4, "F5" => Key::F5, "F6" => Key::F6,
        "F7" => Key::F7, "F8" => Key::F8, "F9" => Key::F9, "F10" => Key::F10, "F11" => Key::F11, "F12" => Key::F12,
        s if s.chars().count() == 1 => Key::Unicode(s.chars().next()?),
        _ => return None,
    })
}

/// Plays the helper's mouse and keyboard on this computer (own thread: Enigo isn't Send on every OS).
fn input_thread(rx: smpsc::Receiver<String>, origin: (i32, i32), size: (u32, u32)) {
    let mut enigo = match Enigo::new(&Settings::default()) {
        Ok(e) => e,
        Err(e) => { eprintln!("Cannot control the mouse/keyboard here: {e:?}"); return; }
    };
    for msg in rx {
        let Ok(ev) = serde_json::from_str::<Input>(&msg) else { continue };
        let btn = |b: u8| match b { 1 => Button::Middle, 2 => Button::Right, _ => Button::Left };
        let _ = match ev {
            Input::Move { x, y } => enigo.move_mouse(
                origin.0 + (x.clamp(0.0, 1.0) * size.0 as f64) as i32,
                origin.1 + (y.clamp(0.0, 1.0) * size.1 as f64) as i32, Coordinate::Abs),
            Input::Down { b } => enigo.button(btn(b), Direction::Press),
            Input::Up { b } => enigo.button(btn(b), Direction::Release),
            Input::Wheel { dy } => enigo.scroll(dy.signum(), Axis::Vertical),
            Input::KeyEv { k, down } => match map_key(&k) {
                Some(key) => enigo.key(key, if down { Direction::Press } else { Direction::Release }),
                None => Ok(()),
            },
        };
    }
}

#[tokio::main]
async fn main() {
    make_dpi_aware();
    let Some(target) = find_target() else {
        eprintln!("This file doesn't know where to connect (name: {:?}).", std::env::current_exe().ok());
        let _ = MessageDialog::new().set_title("1share Assist")
            .set_description("This file doesn't know where to connect. Download it again from the link IT sent you.")
            .show();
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
        _ => match ask_permission() { Some(m) => m, None => return },
    };

    let Some(mon) = primary_monitor() else {
        eprintln!("No screen found."); return;
    };
    let origin = (mon.x(), mon.y());
    let size = (mon.width(), mon.height());
    println!("Screen: {} at {:?}, {}x{} (scale {})", mon.name(), origin, size.0, size.1, mon.scale_factor());

    let url = format!("ws://{}/ws/agent?token={}&name={}&os={}&mode={}", target.host, url_encode(&target.token),
        url_encode(&computer_name()), std::env::consts::OS, mode);
    let ws = match tokio_tungstenite::connect_async(&url).await {
        Ok((ws, _)) => ws,
        Err(e) => {
            eprintln!("Could not connect to {}: {e}", target.host);
            let _ = MessageDialog::new().set_title("1share Assist")
                .set_description(format!("Could not connect to IT's computer ({}).\nThe link may have expired: ask for a new one.\n\n{e}", target.host))
                .show();
            return;
        }
    };
    println!("Connected. Your screen is shared ({mode}). Close this window to stop.");
    let (mut tx, mut rx) = ws.split();

    // Screen capture on a blocking thread, frames handed over through a small channel.
    // The thread finds the monitor itself: on Windows an xcap Monitor holds an HMONITOR
    // and can't be moved to another thread.
    let running = Arc::new(AtomicBool::new(true));
    let (ftx, mut frx) = tokio::sync::mpsc::channel::<Vec<u8>>(2);
    {
        let running = running.clone();
        std::thread::spawn(move || {
            let Some(mon) = primary_monitor() else { return };
            // Compare whole frames (a memcmp, ~1 ms for 1080p): a sampled hash missed
            // small changes like one typed letter until the 2-second refresh.
            let mut prev: Vec<u8> = Vec::new();
            let mut last_sent = Instant::now() - Duration::from_secs(10);
            while running.load(Ordering::Relaxed) {
                let t0 = Instant::now();
                if let Ok(img) = mon.capture_image() {
                    if img.as_raw()[..] != prev[..] || last_sent.elapsed() > Duration::from_secs(2) {
                        prev.clear(); prev.extend_from_slice(img.as_raw());
                        last_sent = Instant::now();
                        let mut img = DynamicImage::ImageRgba8(img);
                        if img.width() > MAX_WIDTH {
                            let nh = img.height() * MAX_WIDTH / img.width();
                            img = img.resize_exact(MAX_WIDTH, nh, FilterType::Triangle);
                        }
                        let mut buf = Vec::with_capacity(200_000);
                        if JpegEncoder::new_with_quality(&mut buf, JPEG_QUALITY).encode_image(&img.to_rgb8()).is_ok()
                            && ftx.blocking_send(buf).is_err() { break; }
                    }
                }
                if let Some(rest) = FRAME_EVERY.checked_sub(t0.elapsed()) { std::thread::sleep(rest); }
            }
        });
    }

    // Input from the helper (ignored in View only mode).
    let (itx, irx) = smpsc::channel::<String>();
    if mode == "control" { std::thread::spawn(move || input_thread(irx, origin, size)); }

    loop {
        tokio::select! {
            f = frx.recv() => match f {
                Some(f) => if tx.send(Message::Binary(f)).await.is_err() { break },
                None => break,
            },
            m = rx.next() => match m {
                Some(Ok(Message::Text(t))) => if mode == "control" { let _ = itx.send(t); },
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => {}
            }
        }
    }
    running.store(false, Ordering::Relaxed);
    println!("Session ended.");
}
