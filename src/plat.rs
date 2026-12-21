//! Picks the platform layer for the current OS.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[cfg(windows)]
pub use crate::win::{bounds, capture, init, park_point, warp, Injector, OS};

#[cfg(target_os = "macos")]
pub use crate::mac::{bounds, capture, init, park_point, warp, Injector, OS};

#[cfg(not(any(windows, target_os = "macos")))]
pub use crate::other::{bounds, capture, init, park_point, warp, Injector, OS};
