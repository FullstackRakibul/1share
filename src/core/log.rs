// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! The app's short log (the "Log" panel) and the repaint hook: every feature
//! writes here with `log!`, the GUI reads it.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};

const LOG_LINES: usize = 200;

type OnChange = Arc<dyn Fn() + Send + Sync>;

fn buffer() -> &'static Mutex<VecDeque<String>> {
    static B: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();
    B.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn hook() -> &'static Mutex<Option<OnChange>> {
    static H: OnceLock<Mutex<Option<OnChange>>> = OnceLock::new();
    H.get_or_init(|| Mutex::new(None))
}

/// Called after every change to anything the GUI shows, so it repaints.
pub fn set_on_change(f: OnChange) {
    *hook().lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

/// Tell the GUI something changed (call it without holding other locks).
pub fn changed() {
    let cb = hook().lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(cb) = cb {
        cb();
    }
}

/// Print a line to stderr and keep it for the log panel.
pub fn log_line(line: String) {
    eprintln!("{line}");
    {
        let mut b = buffer().lock().unwrap_or_else(|e| e.into_inner());
        if b.len() >= LOG_LINES {
            b.pop_front();
        }
        b.push_back(line);
    }
    changed();
}

/// The kept lines, oldest first.
pub fn lines() -> Vec<String> {
    buffer().lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect()
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::core::log::log_line(format!($($t)*)) };
}
