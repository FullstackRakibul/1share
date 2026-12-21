// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! Scroll conversions. On the wire, scrolling is in 1/120 of a wheel notch
//! (Windows WHEEL_DELTA units): dy > 0 = up, dx > 0 = right. A mouse wheel
//! sends whole notches (±120); touchpads send small values for smooth scrolling.

// Each OS uses only its own conversions; tests use all of them.
#![allow(dead_code)]

pub const NOTCH: i32 = 120;

// ---------------------------------------------------------------- Windows

/// WM_MOUSEWHEEL / WM_MOUSEHWHEEL: the delta is the signed high word of `mouseData`.
pub fn win_wheel_delta(mouse_data: u32) -> i32 {
    (mouse_data >> 16) as u16 as i16 as i32
}

/// `mouseData` for MOUSEEVENTF_WHEEL / HWHEEL (same unit, passed straight through).
pub fn win_mouse_data(v: i32) -> u32 {
    v as u32
}

// ---------------------------------------------------------------- macOS

/// Host, line-based wheel: lines -> wire units.
pub fn mac_lines_to_wire(lines: i64) -> i32 {
    (lines.clamp(-10_000, 10_000) as i32) * NOTCH
}

/// Host, continuous (trackpad, Magic Mouse): points -> wire units.
pub fn mac_points_to_wire(points: i64) -> i32 {
    (points.clamp(-100_000, 100_000) as i32) * 12
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacUnit {
    Line,
    Pixel,
}

/// Guest: wire units -> a macOS scroll event. Whole notches become line
/// scrolls (value / 120), anything else pixel scrolls (value / 12). Pixel
/// remainders are kept, so slow touchpad scrolling isn't lost.
#[derive(Default)]
pub struct MacScroll {
    rem_x: i32,
    rem_y: i32,
}

impl MacScroll {
    /// Returns (unit, wheel1 = vertical, + up; wheel2 = horizontal, + left).
    pub fn convert(&mut self, dx: i32, dy: i32) -> (MacUnit, i32, i32) {
        if dx % NOTCH == 0 && dy % NOTCH == 0 {
            return (MacUnit::Line, dy / NOTCH, -(dx / NOTCH));
        }
        let tx = dx + self.rem_x;
        let ty = dy + self.rem_y;
        let (px, py) = (tx / 12, ty / 12);
        self.rem_x = tx - px * 12;
        self.rem_y = ty - py * 12;
        (MacUnit::Pixel, py, -px)
    }
}

// ---------------------------------------------------------------- Linux

/// Host: a REL_WHEEL / REL_HWHEEL value. Hi-res axes already use 120 per notch.
pub fn linux_rel_to_wire(value: i32, hi_res: bool) -> i32 {
    if hi_res {
        value
    } else {
        value.saturating_mul(NOTCH)
    }
}

/// Guest: wire units -> REL_*_HI_RES value plus whole notches for REL_WHEEL / REL_HWHEEL
/// (old apps only read those).
#[derive(Default)]
pub struct LinuxWheel {
    acc: i32,
}

impl LinuxWheel {
    /// Returns (hi-res value, whole notches to send now).
    pub fn feed(&mut self, v: i32) -> (i32, i32) {
        self.acc = self.acc.saturating_add(v);
        let notches = self.acc / NOTCH;
        self.acc -= notches * NOTCH;
        (v, notches)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows() {
        assert_eq!(win_wheel_delta(120 << 16), 120);
        assert_eq!(win_wheel_delta(((-120i32) as u32) << 16), -120);
        assert_eq!(win_wheel_delta(((-15i16) as u16 as u32) << 16 | 0x1234), -15);
        assert_eq!(win_mouse_data(-240) as i32, -240);
        assert_eq!(win_mouse_data(30), 30);
    }

    #[test]
    fn mac_host() {
        assert_eq!(mac_lines_to_wire(1), 120);
        assert_eq!(mac_lines_to_wire(-3), -360);
        assert_eq!(mac_points_to_wire(5), 60);
        assert_eq!(mac_points_to_wire(-1), -12);
    }

    #[test]
    fn mac_guest() {
        let mut s = MacScroll::default();
        assert_eq!(s.convert(0, 240), (MacUnit::Line, 2, 0));
        assert_eq!(s.convert(-120, 0), (MacUnit::Line, 0, 1), "right is negative wheel2");
        assert_eq!(s.convert(0, 60), (MacUnit::Pixel, 5, 0));
        // small steps add up instead of being lost
        assert_eq!(s.convert(0, 8), (MacUnit::Pixel, 0, 0));
        assert_eq!(s.convert(0, 8), (MacUnit::Pixel, 1, 0));
        assert_eq!(s.convert(24, 0), (MacUnit::Pixel, 0, -2));
    }

    #[test]
    fn linux() {
        assert_eq!(linux_rel_to_wire(1, false), 120);
        assert_eq!(linux_rel_to_wire(-1, false), -120);
        assert_eq!(linux_rel_to_wire(30, true), 30);
        let mut w = LinuxWheel::default();
        assert_eq!(w.feed(120), (120, 1));
        assert_eq!(w.feed(60), (60, 0));
        assert_eq!(w.feed(60), (60, 1));
        assert_eq!(w.feed(-130), (-130, -1));
        assert_eq!(w.feed(130), (130, 1));
    }
}
