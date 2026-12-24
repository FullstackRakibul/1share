// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! Placeholder for systems without a platform layer (builds and tests only).

use crate::features::share::guest::Inject;
use crate::platform::Rect;
use rdev::{Button, Key};
use std::io;

pub const OS: &str = "other";

pub fn init() {}

pub fn bounds() -> Rect {
    Rect { x: 0.0, y: 0.0, w: 1920.0, h: 1080.0 }
}

pub fn park_point() -> (f64, f64) {
    (960.0, 540.0)
}

pub fn warp(_x: f64, _y: f64) {}

pub fn check_access(_host: bool) -> Option<String> {
    None
}

pub fn host_blocker() -> Option<String> {
    Some("1share supports Windows, macOS and Linux only".into())
}

pub struct Capture;

impl Capture {
    pub fn stop(self) {}
}

pub fn start_capture() -> io::Result<Capture> {
    Err(io::Error::other("1share supports Windows, macOS and Linux only"))
}

pub struct Injector;

impl Injector {
    pub fn new() -> io::Result<Self> {
        Ok(Injector)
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
