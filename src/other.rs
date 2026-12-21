//! Placeholder for other systems (used for building and testing only).

use crate::guest::Inject;
use crate::plat::Rect;
use rdev::{Button, Key};

pub const OS: &str = "other";

pub fn init() {}

pub fn bounds() -> Rect {
    Rect { x: 0.0, y: 0.0, w: 1920.0, h: 1080.0 }
}

pub fn park_point() -> (f64, f64) {
    (960.0, 540.0)
}

pub fn warp(_x: f64, _y: f64) {}

pub fn capture() -> std::io::Result<()> {
    Err(std::io::Error::other("kvmshare supports Windows and macOS only"))
}

pub struct Injector;

impl Injector {
    pub fn new() -> Self {
        Injector
    }
}

impl Inject for Injector {
    fn move_to(&mut self, x: f64, y: f64) {
        println!("[inject] move {x:.0},{y:.0}");
    }
    fn button(&mut self, b: Button, down: bool) {
        println!("[inject] button {b:?} {}", if down { "down" } else { "up" });
    }
    fn key(&mut self, k: Key, down: bool, _same_os: bool) {
        println!("[inject] key {k:?} {}", if down { "down" } else { "up" });
    }
    fn scroll(&mut self, dx: i32, dy: i32) {
        println!("[inject] scroll {dx},{dy}");
    }
}
