//! Windows: capture with low-level hooks (via rdev), inject with SendInput.

use crate::guest::Inject;
use crate::keymap;
use crate::plat::Rect;
use rdev::{Button, Key};
use std::mem::size_of;
use windows_sys::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL,
    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK,
    MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SetCursorPos, SetProcessDPIAware, SM_CXSCREEN, SM_CXVIRTUALSCREEN, SM_CYSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

pub const OS: &str = "windows";

/// Use real pixels everywhere, so scaled (125%, 150%) displays line up.
pub fn init() {
    unsafe {
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) == 0 {
            SetProcessDPIAware();
        }
    }
}

/// All monitors together.
pub fn bounds() -> Rect {
    unsafe {
        Rect {
            x: GetSystemMetrics(SM_XVIRTUALSCREEN) as f64,
            y: GetSystemMetrics(SM_YVIRTUALSCREEN) as f64,
            w: GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1) as f64,
            h: GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1) as f64,
        }
    }
}

/// Where the cursor waits while the guest is being controlled: middle of the main screen.
pub fn park_point() -> (f64, f64) {
    unsafe {
        (
            (GetSystemMetrics(SM_CXSCREEN) / 2) as f64,
            (GetSystemMetrics(SM_CYSCREEN) / 2) as f64,
        )
    }
}

pub fn warp(x: f64, y: f64) {
    unsafe {
        SetCursorPos(x.round() as i32, y.round() as i32);
    }
}

fn send(input: INPUT) {
    unsafe {
        SendInput(1, &input, size_of::<INPUT>() as i32);
    }
}

fn mouse(flags: u32, data: u32, dx: i32, dy: i32) {
    send(INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx, dy, mouseData: data, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    });
}

pub struct Injector;

impl Injector {
    pub fn new() -> Self {
        Injector
    }
}

impl Inject for Injector {
    fn move_to(&mut self, x: f64, y: f64) {
        // Absolute coordinates are 0..65535 across the whole virtual desktop.
        let b = bounds();
        let nx = ((x - b.x) * 65535.0 / (b.w - 1.0).max(1.0)).round() as i32;
        let ny = ((y - b.y) * 65535.0 / (b.h - 1.0).max(1.0)).round() as i32;
        mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, 0, nx, ny);
    }

    fn button(&mut self, b: Button, down: bool) {
        let (flags, data) = match (b, down) {
            (Button::Left, true) => (MOUSEEVENTF_LEFTDOWN, 0),
            (Button::Left, false) => (MOUSEEVENTF_LEFTUP, 0),
            (Button::Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
            (Button::Right, false) => (MOUSEEVENTF_RIGHTUP, 0),
            (Button::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
            (Button::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
            // 1 = Back, 2 = Forward
            (Button::Unknown(n @ (1 | 2)), true) => (MOUSEEVENTF_XDOWN, n as u32),
            (Button::Unknown(n @ (1 | 2)), false) => (MOUSEEVENTF_XUP, n as u32),
            _ => return,
        };
        mouse(flags, data, 0, 0);
    }

    fn key(&mut self, k: Key, down: bool, same_os: bool) {
        let Some((vk, extended)) = keymap::key_to_win(k, same_os) else { return };
        let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
        let mut flags = 0;
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if !down {
            flags |= KEYEVENTF_KEYUP;
        }
        send(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 },
            },
        });
    }

    fn scroll(&mut self, dx: i32, dy: i32) {
        if dy != 0 {
            mouse(MOUSEEVENTF_WHEEL, dy.saturating_mul(120) as u32, 0, 0);
        }
        if dx != 0 {
            mouse(MOUSEEVENTF_HWHEEL, dx.saturating_mul(120) as u32, 0, 0);
        }
    }
}

/// Runs the low-level keyboard/mouse hooks on this thread. Blocks.
#[cfg(windows)]
pub fn capture() -> std::io::Result<()> {
    use crate::host::{self, Action};
    use rdev::EventType;
    rdev::grab(|ev: rdev::Event| {
        let h = host::get();
        let action = match ev.event_type {
            EventType::MouseMove { x, y } => h.on_mouse(x, y, None),
            EventType::KeyPress(k) => h.on_key(keymap::normalize_win(k), true),
            EventType::KeyRelease(k) => h.on_key(keymap::normalize_win(k), false),
            EventType::ButtonPress(b) => h.on_button(b, true),
            EventType::ButtonRelease(b) => h.on_button(b, false),
            EventType::Wheel { delta_x, delta_y } => h.on_scroll(delta_x as i32, delta_y as i32),
        };
        if action == Action::Pass {
            Some(ev)
        } else {
            None
        }
    })
    .map_err(|e| std::io::Error::other(format!("cannot capture keyboard/mouse: {e:?}")))?;
    Err(std::io::Error::other("input capture stopped"))
}

#[cfg(not(windows))]
pub fn capture() -> std::io::Result<()> {
    unreachable!("type-check build only")
}
