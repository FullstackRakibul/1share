// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the Share tab and tray show: one shared `Status`.
//! The sharing threads write it, the GUI reads it. (The log is in `core::log`.)

use crate::core::discovery::Found;
use crate::core::log;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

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
    /// Guest: hosts found on the network.
    pub hosts: Vec<Found>,
    /// Something the user must do before input works (permissions).
    pub help: Option<String>,
}

pub fn shared() -> &'static Arc<Mutex<Status>> {
    static S: OnceLock<Arc<Mutex<Status>>> = OnceLock::new();
    S.get_or_init(|| {
        Arc::new(Mutex::new(Status {
            phase: Phase::Stopped,
            running: false,
            encrypted: false,
            paused: false,
            hosts: Vec::new(),
            help: None,
        }))
    })
}

pub fn lock() -> MutexGuard<'static, Status> {
    shared().lock().unwrap_or_else(|e| e.into_inner())
}

/// Change the status and tell the GUI (after letting go of the lock).
pub fn update(f: impl FnOnce(&mut Status)) {
    {
        let mut st = lock();
        f(&mut st);
    }
    log::changed();
}

pub fn set_phase(p: Phase) {
    update(|s| {
        s.encrypted = matches!(p, Phase::Connected(_) | Phase::Controlling(_));
        s.phase = p;
    });
}
