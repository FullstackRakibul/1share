// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! Keyboard and mouse sharing: the host and guest, the clipboard, and the
//! runner below, which starts and stops them in the background and obeys
//! commands from the app window or tray (Start, Stop, Apply settings, Pause).

pub mod clipboard;
pub mod guest;
pub mod host;
pub mod status;

use crate::core::config::{self as settings, Config};
use crate::log;
use crate::platform as plat;
use clipboard as clip;
use status::Phase;
use std::sync::mpsc::{self, Sender};
use std::thread;

pub enum Cmd {
    Start(Config),
    Stop,
    /// Save new settings; restart if something that needs it changed.
    Apply(Config),
    Pause(bool),
}

#[derive(Clone)]
pub struct Core {
    tx: Sender<Cmd>,
}

enum Running {
    Host(host::Handle),
    Guest(guest::Handle),
}

impl Running {
    fn stop(self) {
        match self {
            Running::Host(h) => h.stop(),
            Running::Guest(g) => g.stop(),
        }
    }
}

/// Fields that need a restart when they change.
fn restart_key(c: &Config) -> impl PartialEq {
    (
        c.mode.clone(),
        c.password.clone(),
        c.port,
        c.side,
        c.host.trim().to_string(),
        c.screen.clone(),
        c.swap,
        c.speed.to_bits(),
    )
}

fn start(cfg: &Config) -> Option<Running> {
    if cfg.password.chars().count() < 8 {
        status::set_phase(Phase::Error("the password must have at least 8 characters".into()));
        return None;
    }
    clip::set_mode(cfg.clipboard);
    status::set_phase(Phase::Starting);
    let r = if cfg.is_guest() {
        plat::set_screen(settings::parse_screen(&cfg.screen));
        guest::start(guest::GuestConfig {
            host: cfg.host.clone(),
            port: cfg.port,
            password: cfg.password.clone(),
            speed: cfg.speed,
            swap: cfg.swap,
            chooser: None,
        })
        .map(Running::Guest)
    } else {
        host::start(host::HostConfig { port: cfg.port, side: cfg.side, password: cfg.password.clone() })
            .map(Running::Host)
    };
    let help = plat::check_access(!cfg.is_guest());
    match r {
        Ok(r) => {
            status::update(|s| {
                s.help = help;
                s.running = true;
            });
            Some(r)
        }
        Err(e) => {
            log!("Could not start: {e}");
            status::update(|s| {
                s.help = help;
                s.running = false;
            });
            status::set_phase(Phase::Error(e.to_string()));
            None
        }
    }
}

impl Core {
    pub fn spawn() -> Core {
        let (tx, rx) = mpsc::channel::<Cmd>();
        thread::Builder::new()
            .name("core".into())
            .spawn(move || {
                let mut running: Option<Running> = None;
                let mut current: Option<Config> = None;
                for cmd in rx {
                    match cmd {
                        Cmd::Start(cfg) => {
                            if let Some(r) = running.take() {
                                r.stop();
                            }
                            settings::save(&Config { running: true, ..cfg.clone() });
                            running = start(&cfg);
                            current = Some(cfg);
                        }
                        Cmd::Stop => {
                            if let Some(r) = running.take() {
                                r.stop();
                            }
                            if let Some(c) = &current {
                                settings::save(&Config { running: false, ..c.clone() });
                            }
                            status::update(|s| s.running = false);
                            status::set_phase(Phase::Stopped);
                        }
                        Cmd::Apply(cfg) => {
                            clip::set_mode(cfg.clipboard);
                            settings::save(&Config { running: running.is_some(), ..cfg.clone() });
                            let changed = current.as_ref().is_none_or(|c| restart_key(c) != restart_key(&cfg));
                            if running.is_some() && changed {
                                if let Some(r) = running.take() {
                                    r.stop();
                                }
                                running = start(&cfg);
                            }
                            current = Some(cfg);
                        }
                        Cmd::Pause(p) => {
                            host::get().set_paused(p);
                            guest::set_paused(p);
                            status::update(|s| s.paused = p);
                            log!("{}", if p { "Sharing paused" } else { "Sharing resumed" });
                        }
                    }
                }
                if let Some(r) = running.take() {
                    r.stop();
                }
            })
            .expect("start core thread");
        Core { tx }
    }

    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }
}
