// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the app window and tray show: one shared `Status` plus a short log.
//! The core threads write it, the GUI reads it.

use crate::discover::Found;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

const LOG_LINES: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    Stopped,
    Starting,
    /// Guest: looking for a host on the network.
    Searching,
    /// Guest: several hosts found, the user must pick one.
    ChooseHost,
    /// Guest: connecting to the given address.
    Connecting(String),
    /// Host: waiting for a guest to connect.
    Waiting,
    Connected(String),
    /// Host: the keyboard and mouse control the guest.
    Controlling(String),
    Error(String),
}

pub struct Status {
    pub phase: Phase,
    /// Sharing is on (started and not stopped).
    pub running: bool,
    /// The connection is up (and so encrypted).
    pub encrypted: bool,
    pub paused: bool,
    pub log: VecDeque<String>,
    /// Guest: hosts found on the network.
    pub hosts: Vec<Found>,
    /// Something the user must do before input works (permissions).
    pub help: Option<String>,
    /// Called after every change, so the GUI repaints.
    pub on_change: Option<Arc<dyn Fn() + Send + Sync>>,
}

pub fn shared() -> &'static Arc<Mutex<Status>> {
    static S: OnceLock<Arc<Mutex<Status>>> = OnceLock::new();
    S.get_or_init(|| {
        Arc::new(Mutex::new(Status {
            phase: Phase::Stopped,
            running: false,
            encrypted: false,
            paused: false,
            log: VecDeque::new(),
            hosts: Vec::new(),
            help: None,
            on_change: None,
        }))
    })
}

pub fn lock() -> MutexGuard<'static, Status> {
    shared().lock().unwrap_or_else(|e| e.into_inner())
}

/// Change the status and tell the GUI (after letting go of the lock).
pub fn update(f: impl FnOnce(&mut Status)) {
    let cb = {
        let mut st = lock();
        f(&mut st);
        st.on_change.clone()
    };
    if let Some(cb) = cb {
        cb();
    }
}

pub fn set_phase(p: Phase) {
    update(|s| {
        s.encrypted = matches!(p, Phase::Connected(_) | Phase::Controlling(_));
        s.phase = p;
    });
}

/// Print a line to stderr and keep it for the log panel.
pub fn log_line(line: String) {
    eprintln!("{line}");
    update(|s| {
        if s.log.len() >= LOG_LINES {
            s.log.pop_front();
        }
        s.log.push_back(line);
    });
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::status::log_line(format!($($t)*)) };
}
