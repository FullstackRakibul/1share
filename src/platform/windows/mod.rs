// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! Windows: capture with our own low-level hooks (WH_MOUSE_LL / WH_KEYBOARD_LL)
//! on a dedicated thread, inject with SendInput.

use crate::features::share::guest::Inject;
use crate::core::keymap;
use crate::platform::Rect;
use crate::platform::scroll;
use rdev::{Button, Key};
use std::io;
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

/// Nothing to ask for on Windows.
pub fn check_access(_host: bool) -> Option<String> {
    None
}

pub fn host_blocker() -> Option<String> {
    None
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
    pub fn new() -> io::Result<Self> {
        Ok(Injector)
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
        // The wire unit is WHEEL_DELTA / 120, the same as Windows: pass it straight on.
        if dy != 0 {
            mouse(MOUSEEVENTF_WHEEL, scroll::win_mouse_data(dy), 0, 0);
        }
        if dx != 0 {
            mouse(MOUSEEVENTF_HWHEEL, scroll::win_mouse_data(dx), 0, 0);
        }
    }
}

// ---------------------------------------------------------------- capture

#[cfg(windows)]
mod hooks {
    use crate::features::share::host::{self, Action};
    use crate::core::keymap;
    use crate::platform::scroll;
    use rdev::Button;
    use std::io;
    use std::sync::mpsc;
    use std::thread::JoinHandle;
    use windows_sys::Win32::Foundation::{GetLastError, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetMessageW, PeekMessageW, PostThreadMessageW, SetWindowsHookExW,
        TranslateMessage, UnhookWindowsHookEx, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_INJECTED,
        LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN,
        WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE,
        WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_XBUTTONDOWN, WM_XBUTTONUP,
    };

    // The callbacks run on the hook thread for every input event in the
    // system: they only look at state, push to a channel and return.

    unsafe extern "system" fn mouse_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            let info = &*(lp as *const MSLLHOOKSTRUCT);
            if info.flags & LLMHF_INJECTED == 0 {
                let h = host::get();
                let delta = scroll::win_wheel_delta(info.mouseData);
                let action = match wp as u32 {
                    WM_MOUSEMOVE => h.on_mouse(info.pt.x as f64, info.pt.y as f64, None),
                    WM_LBUTTONDOWN => h.on_button(Button::Left, true),
                    WM_LBUTTONUP => h.on_button(Button::Left, false),
                    WM_RBUTTONDOWN => h.on_button(Button::Right, true),
                    WM_RBUTTONUP => h.on_button(Button::Right, false),
                    WM_MBUTTONDOWN => h.on_button(Button::Middle, true),
                    WM_MBUTTONUP => h.on_button(Button::Middle, false),
                    m @ (WM_XBUTTONDOWN | WM_XBUTTONUP) => match (info.mouseData >> 16) & 0xffff {
                        n @ (1 | 2) => h.on_button(Button::Unknown(n as u8), m == WM_XBUTTONDOWN),
                        _ => Action::Pass,
                    },
                    WM_MOUSEWHEEL => h.on_scroll(0, delta),
                    WM_MOUSEHWHEEL => h.on_scroll(delta, 0),
                    _ => Action::Pass,
                };
                if action == Action::Block {
                    return 1;
                }
            }
        }
        CallNextHookEx(0, code, wp, lp)
    }

    unsafe extern "system" fn keyboard_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            let info = &*(lp as *const KBDLLHOOKSTRUCT);
            if info.flags & LLKHF_INJECTED == 0 {
                let down = matches!(wp as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
                let key = keymap::win_vk_to_key(info.vkCode, info.scanCode, info.flags & LLKHF_EXTENDED != 0);
                if host::get().on_key(key, down) == Action::Block {
                    return 1;
                }
            }
        }
        CallNextHookEx(0, code, wp, lp)
    }

    /// The hook thread; `stop()` (or drop) removes the hooks.
    pub struct Capture {
        thread_id: u32,
        thread: Option<JoinHandle<()>>,
    }

    pub fn start_capture() -> io::Result<Capture> {
        let (tx, rx) = mpsc::channel::<Result<u32, String>>();
        let thread = std::thread::Builder::new().name("input-hooks".into()).spawn(move || unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            let kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), module, 0);
            let ms = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), module, 0);
            if kb == 0 || ms == 0 {
                let err = GetLastError();
                if kb != 0 {
                    UnhookWindowsHookEx(kb);
                }
                if ms != 0 {
                    UnhookWindowsHookEx(ms);
                }
                let _ = tx.send(Err(format!("cannot capture keyboard/mouse (error {err})")));
                return;
            }
            let mut msg: MSG = std::mem::zeroed();
            // Create this thread's message queue before anyone posts WM_QUIT to it.
            PeekMessageW(&mut msg, 0, 0, 0, PM_NOREMOVE);
            let _ = tx.send(Ok(GetCurrentThreadId()));
            while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            UnhookWindowsHookEx(kb);
            UnhookWindowsHookEx(ms);
        })?;
        match rx.recv() {
            Ok(Ok(thread_id)) => Ok(Capture { thread_id, thread: Some(thread) }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(io::Error::other(e))
            }
            Err(_) => Err(io::Error::other("input capture thread failed")),
        }
    }

    impl Capture {
        pub fn stop(mut self) {
            self.shutdown();
        }

        fn shutdown(&mut self) {
            if let Some(t) = self.thread.take() {
                unsafe {
                    PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
                }
                let _ = t.join();
            }
        }
    }

    impl Drop for Capture {
        fn drop(&mut self) {
            self.shutdown();
        }
    }
}

#[cfg(windows)]
pub use hooks::{start_capture, Capture};

#[cfg(not(windows))]
pub struct Capture;

#[cfg(not(windows))]
impl Capture {
    pub fn stop(self) {}
}

#[cfg(not(windows))]
pub fn start_capture() -> io::Result<Capture> {
    unreachable!("type-check build only")
}
