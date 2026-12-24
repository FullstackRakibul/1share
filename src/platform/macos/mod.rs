// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! macOS: capture with a CGEventTap (on its own thread and CFRunLoop), inject
//! by posting CGEvents. Needs Accessibility (and, for the host, Input
//! Monitoring) permission.

use crate::features::share::guest::Inject;
use crate::features::share::host::{self, Action};
use crate::core::keymap;
use crate::platform::Rect;
use crate::platform::scroll::{self, MacScroll, MacUnit};
use core_foundation::base::TCFType;
use core_foundation::runloop::{kCFRunLoopCommonModes, CFRunLoop};
use core_graphics::display::CGDisplay;
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CGMouseButton, EventField, ScrollEventUnit,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;
use rdev::{Button, Key};
use std::io;
use std::os::raw::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const OS: &str = "macos";

extern "C" {
    // CoreGraphics (linked by the core-graphics crate).
    fn CGEventTapEnable(tap: *mut c_void, enable: bool);
    fn CGPreflightListenEventAccess() -> bool;
    fn CGRequestListenEventAccess() -> bool;
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
}

pub fn init() {}

pub const ACCESSIBILITY_URL: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";
pub const INPUT_MONITORING_URL: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent";

/// What is still missing before input works, in words for the user.
pub fn check_access(host: bool) -> Option<String> {
    let trusted = unsafe { AXIsProcessTrusted() };
    let listen = !host || unsafe { CGPreflightListenEventAccess() };
    if trusted && listen {
        return None;
    }
    let mut need = Vec::new();
    if !trusted {
        need.push("Accessibility");
    }
    if !listen {
        need.push("Input Monitoring");
    }
    Some(format!(
        "macOS needs your permission: open System Settings > Privacy & Security and turn on 1share under {}. \
         Then quit 1share and open it again.",
        need.join(" and ")
    ))
}

/// Open the System Settings pages where 1share must be turned on.
pub fn open_access_settings(host: bool) {
    if host && !unsafe { CGPreflightListenEventAccess() } {
        // Adds 1share to the Input Monitoring list.
        unsafe { CGRequestListenEventAccess() };
        let _ = std::process::Command::new("open").arg(INPUT_MONITORING_URL).status();
    }
    if !unsafe { AXIsProcessTrusted() } {
        let _ = std::process::Command::new("open").arg(ACCESSIBILITY_URL).status();
    }
}

pub fn host_blocker() -> Option<String> {
    None
}

/// All displays together, in points (the same units events use).
pub fn bounds() -> Rect {
    let ids = CGDisplay::active_displays().unwrap_or_default();
    let rects: Vec<_> = if ids.is_empty() {
        vec![CGDisplay::main().bounds()]
    } else {
        ids.into_iter().map(|id| CGDisplay::new(id).bounds()).collect()
    };
    let x0 = rects.iter().map(|r| r.origin.x).fold(f64::MAX, f64::min);
    let y0 = rects.iter().map(|r| r.origin.y).fold(f64::MAX, f64::min);
    let x1 = rects.iter().map(|r| r.origin.x + r.size.width).fold(f64::MIN, f64::max);
    let y1 = rects.iter().map(|r| r.origin.y + r.size.height).fold(f64::MIN, f64::max);
    Rect { x: x0, y: y0, w: (x1 - x0).max(1.0), h: (y1 - y0).max(1.0) }
}

pub fn park_point() -> (f64, f64) {
    let r = CGDisplay::main().bounds();
    (r.origin.x + r.size.width / 2.0, r.origin.y + r.size.height / 2.0)
}

pub fn warp(x: f64, y: f64) {
    let _ = CGDisplay::warp_mouse_cursor_position(CGPoint::new(x, y));
    // Re-associating right after a warp cancels macOS's short "freeze" after warping.
    let _ = CGDisplay::associate_mouse_and_mouse_cursor_position(true);
}

fn source() -> Option<CGEventSource> {
    CGEventSource::new(CGEventSourceStateID::HIDSystemState).ok()
}

fn modifier_flag(code: u16) -> Option<CGEventFlags> {
    Some(match code {
        56 | 60 => CGEventFlags::CGEventFlagShift,
        59 | 62 => CGEventFlags::CGEventFlagControl,
        58 | 61 => CGEventFlags::CGEventFlagAlternate,
        55 | 54 => CGEventFlags::CGEventFlagCommand,
        63 => CGEventFlags::CGEventFlagSecondaryFn,
        57 => CGEventFlags::CGEventFlagAlphaShift,
        _ => return None,
    })
}

// ---------------------------------------------------------------- capture

static TAP_PORT: AtomicUsize = AtomicUsize::new(0);
static HELD_MODS: Mutex<Vec<u16>> = Mutex::new(Vec::new());

fn on_event(etype: CGEventType, ev: &CGEvent) -> Action {
    let h = host::get();
    match etype {
        CGEventType::MouseMoved
        | CGEventType::LeftMouseDragged
        | CGEventType::RightMouseDragged
        | CGEventType::OtherMouseDragged => {
            let p = ev.location();
            let dx = ev.get_integer_value_field(EventField::MOUSE_EVENT_DELTA_X) as f64;
            let dy = ev.get_integer_value_field(EventField::MOUSE_EVENT_DELTA_Y) as f64;
            h.on_mouse(p.x, p.y, Some((dx, dy)))
        }
        CGEventType::LeftMouseDown => h.on_button(Button::Left, true),
        CGEventType::LeftMouseUp => h.on_button(Button::Left, false),
        CGEventType::RightMouseDown => h.on_button(Button::Right, true),
        CGEventType::RightMouseUp => h.on_button(Button::Right, false),
        CGEventType::OtherMouseDown | CGEventType::OtherMouseUp => {
            let down = matches!(etype, CGEventType::OtherMouseDown);
            let b = match ev.get_integer_value_field(EventField::MOUSE_EVENT_BUTTON_NUMBER) {
                2 => Button::Middle,
                3 => Button::Unknown(1),
                4 => Button::Unknown(2),
                _ => return Action::Pass,
            };
            h.on_button(b, down)
        }
        CGEventType::KeyDown | CGEventType::KeyUp => {
            let code = ev.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE) as u16;
            h.on_key(keymap::mac_to_key(code), matches!(etype, CGEventType::KeyDown))
        }
        CGEventType::FlagsChanged => {
            let code = ev.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE) as u16;
            let key = keymap::mac_to_key(code);
            if code == 57 {
                // Caps Lock reports one event per toggle: send a full tap.
                let a = h.on_key(key, true);
                let b = h.on_key(key, false);
                return if a == Action::Block || b == Action::Block { Action::Block } else { Action::Pass };
            }
            let Some(flag) = modifier_flag(code) else { return Action::Pass };
            let mut held = HELD_MODS.lock().unwrap_or_else(|e| e.into_inner());
            let was_down = held.contains(&code);
            let down = ev.get_flags().contains(flag) && !was_down;
            if down {
                held.push(code);
            } else {
                held.retain(|c| *c != code);
            }
            drop(held);
            h.on_key(key, down)
        }
        CGEventType::ScrollWheel => {
            let continuous = ev.get_integer_value_field(EventField::SCROLL_WHEEL_EVENT_IS_CONTINUOUS) != 0;
            let (dx, dy) = if continuous {
                // Trackpad / Magic Mouse: points, sent smoothly.
                (
                    scroll::mac_points_to_wire(-ev.get_integer_value_field(EventField::SCROLL_WHEEL_EVENT_POINT_DELTA_AXIS_2)),
                    scroll::mac_points_to_wire(ev.get_integer_value_field(EventField::SCROLL_WHEEL_EVENT_POINT_DELTA_AXIS_1)),
                )
            } else {
                // Mouse wheel: lines (notches).
                (
                    scroll::mac_lines_to_wire(-ev.get_integer_value_field(EventField::SCROLL_WHEEL_EVENT_DELTA_AXIS_2)),
                    scroll::mac_lines_to_wire(ev.get_integer_value_field(EventField::SCROLL_WHEEL_EVENT_DELTA_AXIS_1)),
                )
            };
            h.on_scroll(dx, dy)
        }
        _ => Action::Pass,
    }
}

/// `CFRunLoop` may be stopped from any thread (`CFRunLoopStop` is thread-safe).
struct SendRunLoop(CFRunLoop);
unsafe impl Send for SendRunLoop {}

/// The event tap thread; `stop()` (or drop) ends it.
pub struct Capture {
    run_loop: Option<SendRunLoop>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        let (Some(rl), Some(t)) = (self.run_loop.take(), self.thread.take()) else { return };
        // Repeat in case the loop had not started running yet.
        for _ in 0..100 {
            rl.0.stop();
            if t.is_finished() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = t.join();
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Start the event tap on its own thread with its own run loop.
pub fn start_capture() -> io::Result<Capture> {
    let (tx, rx) = mpsc::channel::<Result<SendRunLoop, String>>();
    let thread = std::thread::Builder::new().name("event-tap".into()).spawn(move || {
        let tap = match CGEventTap::new(
            CGEventTapLocation::HID,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            vec![
                CGEventType::MouseMoved,
                CGEventType::LeftMouseDragged,
                CGEventType::RightMouseDragged,
                CGEventType::OtherMouseDragged,
                CGEventType::LeftMouseDown,
                CGEventType::LeftMouseUp,
                CGEventType::RightMouseDown,
                CGEventType::RightMouseUp,
                CGEventType::OtherMouseDown,
                CGEventType::OtherMouseUp,
                CGEventType::KeyDown,
                CGEventType::KeyUp,
                CGEventType::FlagsChanged,
                CGEventType::ScrollWheel,
            ],
            |_proxy, etype, ev| {
                if matches!(etype, CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput) {
                    let port = TAP_PORT.load(Ordering::SeqCst);
                    if port != 0 {
                        unsafe { CGEventTapEnable(port as *mut c_void, true) };
                    }
                    return None;
                }
                if on_event(etype, ev) == Action::Block {
                    ev.set_type(CGEventType::Null); // swallow it
                }
                None
            },
        ) {
            Ok(t) => t,
            Err(()) => {
                let _ = tx.send(Err(PERMISSION_HELP.into()));
                return;
            }
        };
        TAP_PORT.store(tap.mach_port.as_concrete_TypeRef() as usize, Ordering::SeqCst);
        let Ok(src) = tap.mach_port.create_runloop_source(0) else {
            let _ = tx.send(Err("could not create run loop source".into()));
            return;
        };
        let rl = CFRunLoop::get_current();
        unsafe {
            rl.add_source(&src, kCFRunLoopCommonModes);
        }
        tap.enable();
        let _ = tx.send(Ok(SendRunLoop(rl)));
        CFRunLoop::run_current();
        TAP_PORT.store(0, Ordering::SeqCst);
        HELD_MODS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    })?;
    match rx.recv() {
        Ok(Ok(rl)) => Ok(Capture { run_loop: Some(rl), thread: Some(thread) }),
        Ok(Err(e)) => {
            let _ = thread.join();
            Err(io::Error::new(io::ErrorKind::PermissionDenied, e))
        }
        Err(_) => Err(io::Error::other("event tap thread failed")),
    }
}

pub const PERMISSION_HELP: &str = "macOS blocked keyboard/mouse access. \
Open System Settings > Privacy & Security and turn on 1share (or the Terminal you started it from) \
under both Accessibility and Input Monitoring. Then quit 1share completely and start it again.";

// ---------------------------------------------------------------- inject

pub struct Injector {
    pos: CGPoint,
    flags: CGEventFlags,
    mods: Vec<u16>,
    keys: Vec<u16>,
    left: bool,
    right: bool,
    other: bool,
    last_click: Option<(Instant, Button, CGPoint)>,
    clicks: i64,
    scroll: MacScroll,
}

impl Injector {
    pub fn new() -> io::Result<Self> {
        Ok(Injector {
            pos: CGPoint::new(0.0, 0.0),
            flags: CGEventFlags::CGEventFlagNull,
            mods: Vec::new(),
            keys: Vec::new(),
            left: false,
            right: false,
            other: false,
            last_click: None,
            clicks: 1,
            scroll: MacScroll::default(),
        })
    }

    fn post_mouse(&self, t: CGEventType, b: CGMouseButton, number: Option<i64>, clicks: Option<i64>) {
        let Some(src) = source() else { return };
        let Ok(e) = CGEvent::new_mouse_event(src, t, self.pos, b) else { return };
        if let Some(n) = number {
            e.set_integer_value_field(EventField::MOUSE_EVENT_BUTTON_NUMBER, n);
        }
        if let Some(c) = clicks {
            e.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, c);
        }
        e.set_flags(self.flags);
        e.post(CGEventTapLocation::HID);
    }

    fn recompute_flag(&mut self, flag: CGEventFlags) {
        let any = self.mods.iter().any(|c| modifier_flag(*c) == Some(flag));
        self.flags.set(flag, any);
    }
}

impl Inject for Injector {
    fn move_to(&mut self, x: f64, y: f64) {
        self.pos = CGPoint::new(x, y);
        // While a button is held macOS expects "dragged" events, not "moved".
        let (t, b, n) = if self.left {
            (CGEventType::LeftMouseDragged, CGMouseButton::Left, None)
        } else if self.right {
            (CGEventType::RightMouseDragged, CGMouseButton::Right, None)
        } else if self.other {
            (CGEventType::OtherMouseDragged, CGMouseButton::Center, Some(2))
        } else {
            (CGEventType::MouseMoved, CGMouseButton::Left, None)
        };
        self.post_mouse(t, b, n, None);
    }

    fn button(&mut self, b: Button, down: bool) {
        let (t, cg, number) = match (b, down) {
            (Button::Left, true) => (CGEventType::LeftMouseDown, CGMouseButton::Left, None),
            (Button::Left, false) => (CGEventType::LeftMouseUp, CGMouseButton::Left, None),
            (Button::Right, true) => (CGEventType::RightMouseDown, CGMouseButton::Right, None),
            (Button::Right, false) => (CGEventType::RightMouseUp, CGMouseButton::Right, None),
            (Button::Middle, d) => (other_type(d), CGMouseButton::Center, Some(2)),
            (Button::Unknown(1), d) => (other_type(d), CGMouseButton::Center, Some(3)),
            (Button::Unknown(2), d) => (other_type(d), CGMouseButton::Center, Some(4)),
            _ => return,
        };
        match b {
            Button::Left => self.left = down,
            Button::Right => self.right = down,
            _ => self.other = down,
        }
        // macOS needs an explicit click count for double/triple clicks.
        if down {
            let now = Instant::now();
            let repeat = matches!(self.last_click, Some((t0, b0, p0))
                if b0 == b
                && now.duration_since(t0) < Duration::from_millis(500)
                && (p0.x - self.pos.x).abs() < 6.0
                && (p0.y - self.pos.y).abs() < 6.0);
            self.clicks = if repeat { self.clicks + 1 } else { 1 };
            self.last_click = Some((now, b, self.pos));
        }
        self.post_mouse(t, cg, number, Some(self.clicks));
    }

    fn key(&mut self, k: Key, down: bool, same_os: bool) {
        let Some(code) = keymap::key_to_mac(k, same_os) else { return };
        let Some(src) = source() else { return };

        if let Some(flag) = modifier_flag(code) {
            if code == 57 {
                if !down {
                    return;
                }
                self.flags.toggle(CGEventFlags::CGEventFlagAlphaShift);
            } else {
                if down {
                    if !self.mods.contains(&code) {
                        self.mods.push(code);
                    }
                } else {
                    self.mods.retain(|c| *c != code);
                }
                self.recompute_flag(flag);
            }
            let Ok(e) = CGEvent::new_keyboard_event(src, code, down) else { return };
            e.set_type(CGEventType::FlagsChanged);
            e.set_flags(self.flags);
            e.post(CGEventTapLocation::HID);
            return;
        }

        let Ok(e) = CGEvent::new_keyboard_event(src, code, down) else { return };
        let mut flags = self.flags;
        match code {
            123..=126 => flags |= CGEventFlags::CGEventFlagNumericPad | CGEventFlags::CGEventFlagSecondaryFn,
            114..=122 | 96..=111 => flags |= CGEventFlags::CGEventFlagSecondaryFn,
            _ => {}
        }
        e.set_flags(flags);
        if down {
            if self.keys.contains(&code) {
                e.set_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT, 1);
            } else {
                self.keys.push(code);
            }
        } else {
            self.keys.retain(|c| *c != code);
        }
        e.post(CGEventTapLocation::HID);
    }

    fn scroll(&mut self, dx: i32, dy: i32) {
        // Whole notches scroll by lines, everything else smoothly by pixels.
        let (unit, wheel1, wheel2) = self.scroll.convert(dx, dy);
        if wheel1 == 0 && wheel2 == 0 {
            return;
        }
        let unit = match unit {
            MacUnit::Line => ScrollEventUnit::LINE,
            MacUnit::Pixel => ScrollEventUnit::PIXEL,
        };
        let Some(src) = source() else { return };
        if let Ok(e) = CGEvent::new_scroll_event(src, unit, 2, wheel1, wheel2, 0) {
            e.set_flags(self.flags);
            e.post(CGEventTapLocation::HID);
        }
    }
}

fn other_type(down: bool) -> CGEventType {
    if down {
        CGEventType::OtherMouseDown
    } else {
        CGEventType::OtherMouseUp
    }
}
