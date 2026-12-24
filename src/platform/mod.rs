// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! Picks the platform layer for the current OS.
//!
//! Each layer provides: `OS`, `init`, `bounds`, `park_point`, `warp`,
//! `check_access`, `host_blocker`, `start_capture` / `Capture` (host) and
//! `Injector` (guest).

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(any(target_os = "macos", feature = "xcheck"))]
pub mod macos;
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub mod other;
pub mod scroll;
#[cfg(any(windows, feature = "xcheck"))]
pub mod windows;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[cfg(windows)]
pub use crate::platform::windows::{
    bounds, check_access, host_blocker, init, park_point, start_capture, warp, Capture, Injector, OS,
};

#[cfg(target_os = "macos")]
pub use crate::platform::macos::{
    bounds, check_access, host_blocker, init, park_point, start_capture, warp, Capture, Injector, OS,
};

#[cfg(target_os = "linux")]
pub use crate::platform::linux::{
    bounds, check_access, host_blocker, init, park_point, set_screen, start_capture, warp, Capture, Injector, OS,
};

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub use crate::platform::other::{
    bounds, check_access, host_blocker, init, park_point, start_capture, warp, Capture, Injector, OS,
};

/// Screen size for a Linux guest without X11 (`screen` setting). Unused elsewhere.
#[cfg(not(target_os = "linux"))]
pub fn set_screen(_size: Option<(u32, u32)>) {}
