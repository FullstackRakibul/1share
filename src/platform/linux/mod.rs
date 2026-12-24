// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! Linux: inject with uinput virtual devices, capture with evdev.
//!
//! Guest: one absolute pointer (with wheel and hi-res wheel) and one keyboard,
//! created through /dev/uinput. Works on X11 and Wayland.
//!
//! Host: reads keyboards and mice from /dev/input/event*. While the guest is
//! controlled the devices are grabbed, so the desktop stops seeing input.
//! Edge detection needs the global cursor position, which only X11 provides,
//! so the Linux host is X11-only for now.

use crate::features::share::guest::Inject;
use crate::features::share::host;
use crate::core::keymap;
use crate::log;
use crate::platform::Rect;
use crate::platform::scroll::{self, LinuxWheel};
use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode, AttributeSet, Device, EventSummary, EventType, InputEvent, KeyCode, RelativeAxisCode,
    UinputAbsSetup,
};
use rdev::{Button, Key};
use std::io;
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

pub const OS: &str = "linux";

/// What to do when /dev/input or /dev/uinput can't be opened.
pub const ACCESS_HINT: &str = "run `sudo usermod -aG input $USER`, then log out and in";
const UDEV_RULE: &str = r#"KERNEL=="uinput", GROUP="input", MODE="0660", OPTIONS+="static_node=uinput""#;
const WAYLAND_HOST: &str = "The Linux host needs an X11 session: on Wayland, apps can't read the cursor \
position. Log in with an X11 (Xorg) session, or use this computer as the guest.";

pub fn init() {}

pub fn wayland_session() -> bool {
    std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t.eq_ignore_ascii_case("wayland"))
        || std::env::var_os("WAYLAND_DISPLAY").is_some()
}

// ---------------------------------------------------------------- X11

struct X11 {
    conn: RustConnection,
    root: u32,
}

fn x11() -> Option<&'static X11> {
    static X: OnceLock<Option<X11>> = OnceLock::new();
    X.get_or_init(|| {
        std::env::var_os("DISPLAY")?;
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        Some(X11 { conn, root })
    })
    .as_ref()
}

/// Screen size from RandR (all monitors together), else the root window.
fn x11_bounds(x: &X11) -> Option<Rect> {
    if let Some(res) = x.conn.randr_get_screen_resources_current(x.root).ok().and_then(|c| c.reply().ok()) {
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for crtc in &res.crtcs {
            let Some(info) = x.conn.randr_get_crtc_info(*crtc, res.config_timestamp).ok().and_then(|c| c.reply().ok())
            else {
                continue;
            };
            if info.width == 0 || info.height == 0 {
                continue;
            }
            x0 = x0.min(info.x as i32);
            y0 = y0.min(info.y as i32);
            x1 = x1.max(info.x as i32 + info.width as i32);
            y1 = y1.max(info.y as i32 + info.height as i32);
        }
        if x1 > x0 && y1 > y0 {
            return Some(Rect { x: x0 as f64, y: y0 as f64, w: (x1 - x0) as f64, h: (y1 - y0) as f64 });
        }
    }
    let g = x.conn.get_geometry(x.root).ok()?.reply().ok()?;
    Some(Rect { x: 0.0, y: 0.0, w: g.width.max(1) as f64, h: g.height.max(1) as f64 })
}

fn pointer() -> Option<(f64, f64)> {
    let x = x11()?;
    let p = x.conn.query_pointer(x.root).ok()?.reply().ok()?;
    Some((p.root_x as f64, p.root_y as f64))
}

/// Screen size from the `screen` setting (for a Wayland guest without XWayland).
static SCREEN: Mutex<Option<(u32, u32)>> = Mutex::new(None);

pub fn set_screen(size: Option<(u32, u32)>) {
    *SCREEN.lock().unwrap_or_else(|e| e.into_inner()) = size;
}

pub fn bounds() -> Rect {
    if let Some(r) = x11().and_then(x11_bounds) {
        return r;
    }
    if let Some((w, h)) = *SCREEN.lock().unwrap_or_else(|e| e.into_inner()) {
        return Rect { x: 0.0, y: 0.0, w: w as f64, h: h as f64 };
    }
    Rect { x: 0.0, y: 0.0, w: 1920.0, h: 1080.0 }
}

pub fn park_point() -> (f64, f64) {
    let b = bounds();
    (b.x + b.w / 2.0, b.y + b.h / 2.0)
}

pub fn warp(x: f64, y: f64) {
    if let Some(c) = x11() {
        let _ = c.conn.warp_pointer(x11rb::NONE, c.root, 0, 0, 0, 0, x.round() as i16, y.round() as i16);
        let _ = c.conn.flush();
    }
}

// ---------------------------------------------------------------- permissions

fn event_devices() -> Vec<PathBuf> {
    std::fs::read_dir("/dev/input")
        .map(|d| {
            d.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("event")))
                .collect()
        })
        .unwrap_or_default()
}

/// What is still missing before input works, in words for the user.
pub fn check_access(host: bool) -> Option<String> {
    if host {
        let devs = event_devices();
        if !devs.is_empty() && !devs.iter().any(|p| std::fs::File::open(p).is_ok()) {
            return Some(format!("1share can't read the keyboard and mouse. To fix it, {ACCESS_HINT}."));
        }
    } else if let Err(e) = std::fs::OpenOptions::new().write(true).open("/dev/uinput") {
        return Some(uinput_help(&e));
    }
    None
}

fn uinput_help(e: &io::Error) -> String {
    format!(
        "1share can't create its virtual keyboard and mouse (/dev/uinput: {e}). To fix it, {ACCESS_HINT}. \
         If that is not enough (AppImage), add the udev rule once: \
         echo '{UDEV_RULE}' | sudo tee /etc/udev/rules.d/70-1share.rules && sudo udevadm control --reload && sudo udevadm trigger"
    )
}

pub fn host_blocker() -> Option<String> {
    if wayland_session() {
        Some(WAYLAND_HOST.into())
    } else if x11().is_none() {
        Some("The Linux host needs an X11 desktop session (no X display found).".into())
    } else {
        None
    }
}

// ---------------------------------------------------------------- inject

const ABS_MAX: i32 = 65535;

fn button_code(b: Button) -> Option<KeyCode> {
    Some(match b {
        Button::Left => KeyCode::BTN_LEFT,
        Button::Right => KeyCode::BTN_RIGHT,
        Button::Middle => KeyCode::BTN_MIDDLE,
        Button::Unknown(1) => KeyCode::BTN_SIDE,
        Button::Unknown(2) => KeyCode::BTN_EXTRA,
        _ => return None,
    })
}

pub struct Injector {
    pointer: VirtualDevice,
    keyboard: VirtualDevice,
    wheel: LinuxWheel,
    hwheel: LinuxWheel,
}

impl Injector {
    pub fn new() -> io::Result<Self> {
        let fix = |e: io::Error| io::Error::new(e.kind(), uinput_help(&e));
        let mut buttons = AttributeSet::<KeyCode>::new();
        for b in [KeyCode::BTN_LEFT, KeyCode::BTN_RIGHT, KeyCode::BTN_MIDDLE, KeyCode::BTN_SIDE, KeyCode::BTN_EXTRA] {
            buttons.insert(b);
        }
        let mut wheels = AttributeSet::<RelativeAxisCode>::new();
        for r in [
            RelativeAxisCode::REL_WHEEL,
            RelativeAxisCode::REL_HWHEEL,
            RelativeAxisCode::REL_WHEEL_HI_RES,
            RelativeAxisCode::REL_HWHEEL_HI_RES,
        ] {
            wheels.insert(r);
        }
        // An absolute pointer over the whole screen (like a VM's USB tablet).
        let abs = AbsInfo::new(0, 0, ABS_MAX, 0, 0, 0);
        let pointer = VirtualDevice::builder()
            .map_err(fix)?
            .name("1share pointer")
            .with_keys(&buttons)?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_X, abs))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_Y, abs))?
            .with_relative_axes(&wheels)?
            .build()
            .map_err(fix)?;
        let mut keys = AttributeSet::<KeyCode>::new();
        for (code, _) in keymap::LINUX {
            keys.insert(KeyCode(*code));
        }
        let keyboard = VirtualDevice::builder().map_err(fix)?.name("1share keyboard").with_keys(&keys)?.build().map_err(fix)?;
        Ok(Injector { pointer, keyboard, wheel: LinuxWheel::default(), hwheel: LinuxWheel::default() })
    }
}

fn ev(t: EventType, code: u16, value: i32) -> InputEvent {
    InputEvent::new(t.0, code, value)
}

impl Inject for Injector {
    fn move_to(&mut self, x: f64, y: f64) {
        let b = bounds();
        let ax = ((x - b.x) / (b.w - 1.0).max(1.0) * ABS_MAX as f64).round().clamp(0.0, ABS_MAX as f64) as i32;
        let ay = ((y - b.y) / (b.h - 1.0).max(1.0) * ABS_MAX as f64).round().clamp(0.0, ABS_MAX as f64) as i32;
        let _ = self.pointer.emit(&[
            ev(EventType::ABSOLUTE, AbsoluteAxisCode::ABS_X.0, ax),
            ev(EventType::ABSOLUTE, AbsoluteAxisCode::ABS_Y.0, ay),
        ]);
    }

    fn button(&mut self, b: Button, down: bool) {
        if let Some(code) = button_code(b) {
            let _ = self.pointer.emit(&[ev(EventType::KEY, code.0, down as i32)]);
        }
    }

    fn key(&mut self, k: Key, down: bool, same_os: bool) {
        if let Some(code) = keymap::key_to_linux(k, same_os) {
            let _ = self.keyboard.emit(&[ev(EventType::KEY, code, down as i32)]);
        }
    }

    fn scroll(&mut self, dx: i32, dy: i32) {
        let mut events = Vec::new();
        if dy != 0 {
            let (hi, notches) = self.wheel.feed(dy);
            events.push(ev(EventType::RELATIVE, RelativeAxisCode::REL_WHEEL_HI_RES.0, hi));
            if notches != 0 {
                events.push(ev(EventType::RELATIVE, RelativeAxisCode::REL_WHEEL.0, notches));
            }
        }
        if dx != 0 {
            let (hi, notches) = self.hwheel.feed(dx);
            events.push(ev(EventType::RELATIVE, RelativeAxisCode::REL_HWHEEL_HI_RES.0, hi));
            if notches != 0 {
                events.push(ev(EventType::RELATIVE, RelativeAxisCode::REL_HWHEEL.0, notches));
            }
        }
        if !events.is_empty() {
            let _ = self.pointer.emit(&events);
        }
    }
}

// ---------------------------------------------------------------- capture

/// The device reader threads; `stop()` (or drop) ends them and releases the devices.
pub struct Capture {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Capture {
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn is_keyboard(d: &Device) -> bool {
    d.supported_keys().is_some_and(|k| k.contains(KeyCode::KEY_A) && k.contains(KeyCode::KEY_SPACE))
}

fn is_mouse(d: &Device) -> bool {
    d.supported_relative_axes()
        .is_some_and(|r| r.contains(RelativeAxisCode::REL_X) && r.contains(RelativeAxisCode::REL_Y))
}

fn is_touchpad(d: &Device) -> bool {
    d.supported_keys().is_some_and(|k| k.contains(KeyCode::BTN_TOOL_FINGER))
        && d.supported_absolute_axes().is_some_and(|a| a.contains(AbsoluteAxisCode::ABS_X))
}

pub fn start_capture() -> io::Result<Capture> {
    if let Some(why) = host_blocker() {
        return Err(io::Error::other(why));
    }
    let devices: Vec<(PathBuf, Device)> = evdev::enumerate()
        .filter(|(_, d)| !d.name().unwrap_or("").starts_with("1share"))
        .filter(|(_, d)| is_keyboard(d) || is_mouse(d) || is_touchpad(d))
        .collect();
    if devices.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("1share can't read the keyboard and mouse (/dev/input). To fix it, {ACCESS_HINT}."),
        ));
    }
    let stop = Arc::new(AtomicBool::new(false));
    let mut threads = Vec::new();
    for (path, dev) in devices {
        log!("[host] reading {} ({})", dev.name().unwrap_or("?"), path.display());
        let stop = stop.clone();
        threads.push(std::thread::Builder::new().name("evdev".into()).spawn(move || device_loop(dev, stop))?);
    }
    Ok(Capture { stop, threads })
}

/// Touchpad motion: one finger's absolute position turned into pixel deltas.
struct Touch {
    /// Touchpad units per pixel.
    scale: (f64, f64),
    finger: bool,
    several: bool,
    pos: (Option<i32>, Option<i32>),
    last: Option<(i32, i32)>,
    /// Movement not yet sent (less than a pixel).
    acc: (f64, f64),
}

impl Touch {
    fn new(dev: &Device) -> Option<Touch> {
        if !is_touchpad(dev) {
            return None;
        }
        // About 3 pixels per millimetre of finger travel.
        let mut scale = (8.0, 8.0);
        if let Ok(infos) = dev.get_absinfo() {
            for (code, info) in infos {
                if code == AbsoluteAxisCode::ABS_X && info.resolution() > 0 {
                    scale.0 = info.resolution() as f64 / 3.0;
                }
                if code == AbsoluteAxisCode::ABS_Y && info.resolution() > 0 {
                    scale.1 = info.resolution() as f64 / 3.0;
                }
            }
        }
        Some(Touch { scale, finger: false, several: false, pos: (None, None), last: None, acc: (0.0, 0.0) })
    }

    /// At SYN_REPORT: whole pixels moved since the last report (one finger only).
    fn take(&mut self) -> (i32, i32) {
        let (Some(x), Some(y)) = self.pos else { return (0, 0) };
        if !self.finger || self.several {
            self.last = None;
            self.acc = (0.0, 0.0);
            return (0, 0);
        }
        if let Some((lx, ly)) = self.last {
            self.acc.0 += (x - lx) as f64 / self.scale.0;
            self.acc.1 += (y - ly) as f64 / self.scale.1;
        }
        self.last = Some((x, y));
        let d = (self.acc.0.trunc(), self.acc.1.trunc());
        self.acc.0 -= d.0;
        self.acc.1 -= d.1;
        (d.0 as i32, d.1 as i32)
    }
}

fn device_loop(mut dev: Device, stop: Arc<AtomicBool>) {
    let hi_res = dev.supported_relative_axes().is_some_and(|r| r.contains(RelativeAxisCode::REL_WHEEL_HI_RES));
    let mut touch = Touch::new(&dev);
    let name = dev.name().unwrap_or("input device").to_string();
    let fd = dev.as_raw_fd();
    let mut grabbed = false;
    let mut warned = false;
    let (mut dx, mut dy) = (0i32, 0i32);
    while !stop.load(Ordering::SeqCst) {
        let want = host::get().wants_grab();
        if want != grabbed {
            let r = if want { dev.grab() } else { dev.ungrab() };
            if let Err(e) = r {
                if !warned {
                    log!("[host] cannot {} {name}: {e}", if want { "grab" } else { "release" });
                    warned = true;
                }
            }
            grabbed = want;
        }
        let mut pfd = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let n = unsafe { libc::poll(&mut pfd, 1, 50) };
        if n <= 0 {
            continue;
        }
        if pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
            log!("[host] {name} was disconnected");
            break;
        }
        let events: Vec<InputEvent> = match dev.fetch_events() {
            Ok(it) => it.collect(),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
            Err(e) => {
                log!("[host] reading {name} failed: {e}");
                break;
            }
        };
        let h = host::get();
        for e in events {
            match e.destructure() {
                EventSummary::Key(_, code, value) => {
                    let down = value != 0; // 1 = press, 2 = auto-repeat
                    match code {
                        KeyCode::BTN_LEFT => {
                            h.on_button(Button::Left, down);
                        }
                        KeyCode::BTN_RIGHT => {
                            h.on_button(Button::Right, down);
                        }
                        KeyCode::BTN_MIDDLE => {
                            h.on_button(Button::Middle, down);
                        }
                        KeyCode::BTN_SIDE => {
                            h.on_button(Button::Unknown(1), down);
                        }
                        KeyCode::BTN_EXTRA => {
                            h.on_button(Button::Unknown(2), down);
                        }
                        KeyCode::BTN_TOUCH => {}
                        KeyCode::BTN_TOOL_FINGER => {
                            if let Some(t) = touch.as_mut() {
                                t.finger = down;
                            }
                        }
                        KeyCode::BTN_TOOL_DOUBLETAP | KeyCode::BTN_TOOL_TRIPLETAP | KeyCode::BTN_TOOL_QUADTAP => {
                            if let Some(t) = touch.as_mut() {
                                t.several = down;
                            }
                        }
                        c if c.0 < 0x100 || c == KeyCode::KEY_FN => {
                            if value != 2 || h.is_remote() {
                                h.on_key(keymap::linux_to_key(c.0), down);
                            }
                        }
                        _ => {}
                    }
                }
                EventSummary::RelativeAxis(_, code, v) => match code {
                    RelativeAxisCode::REL_X => dx += v,
                    RelativeAxisCode::REL_Y => dy += v,
                    RelativeAxisCode::REL_WHEEL_HI_RES => {
                        h.on_scroll(0, scroll::linux_rel_to_wire(v, true));
                    }
                    RelativeAxisCode::REL_HWHEEL_HI_RES => {
                        h.on_scroll(scroll::linux_rel_to_wire(v, true), 0);
                    }
                    RelativeAxisCode::REL_WHEEL if !hi_res => {
                        h.on_scroll(0, scroll::linux_rel_to_wire(v, false));
                    }
                    RelativeAxisCode::REL_HWHEEL if !hi_res => {
                        h.on_scroll(scroll::linux_rel_to_wire(v, false), 0);
                    }
                    _ => {}
                },
                EventSummary::AbsoluteAxis(_, code, v) => {
                    if let Some(t) = touch.as_mut() {
                        match code {
                            AbsoluteAxisCode::ABS_X => t.pos.0 = Some(v),
                            AbsoluteAxisCode::ABS_Y => t.pos.1 = Some(v),
                            _ => {}
                        }
                    }
                }
                EventSummary::Synchronization(..) => {
                    if let Some(t) = touch.as_mut() {
                        let (tx, ty) = t.take();
                        dx += tx;
                        dy += ty;
                    }
                    if dx != 0 || dy != 0 {
                        let (x, y) = if h.is_remote() { (0.0, 0.0) } else { pointer().unwrap_or((0.0, 0.0)) };
                        h.on_mouse(x, y, Some((dx as f64, dy as f64)));
                        dx = 0;
                        dy = 0;
                    }
                }
                _ => {}
            }
        }
    }
    if grabbed {
        let _ = dev.ungrab();
    }
}
