// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! Finding the host on the local network with mDNS / DNS-SD.
//!
//! The host announces `_1share._tcp.local.` with TXT `name`, `os` and `v`
//! (protocol version). The guest browses and keeps a live list. Discovery only
//! finds hosts: the password still protects the connection.

use crate::log;
use crate::core::proto::PROTOCOL_VERSION;
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use std::collections::HashMap;
use std::io;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

pub const SERVICE: &str = "_1share._tcp.local.";

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub name: String,
    pub os: String,
    pub addr: IpAddr,
    pub port: u16,
    fullname: String,
}

impl Found {
    pub fn address(&self) -> String {
        self.addr.to_string()
    }
}

fn err(e: mdns_sd::Error) -> io::Error {
    io::Error::other(format!("network discovery: {e}"))
}

/// This computer's name as people know it.
pub fn computer_name() -> String {
    #[cfg(windows)]
    let name = std::env::var("COMPUTERNAME").ok();
    #[cfg(target_os = "macos")]
    let name = std::process::Command::new("scutil")
        .args(["--get", "ComputerName"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok());
    #[cfg(not(any(windows, target_os = "macos")))]
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .or_else(|_| std::fs::read_to_string("/etc/hostname"))
        .ok();
    name.map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "computer".into())
}

/// mDNS host label: letters, digits and dashes only.
fn host_label(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() {
        "1share-host".into()
    } else {
        s
    }
}

/// The host's announcement; stops when dropped.
pub struct Advert {
    daemon: ServiceDaemon,
    fullname: String,
}

impl Advert {
    pub fn start(port: u16, os: &str) -> io::Result<Advert> {
        let daemon = ServiceDaemon::new().map_err(err)?;
        let name = computer_name();
        let mut props = HashMap::new();
        props.insert("name".to_string(), name.clone());
        props.insert("os".to_string(), os.to_string());
        props.insert("v".to_string(), PROTOCOL_VERSION.to_string());
        let info = ServiceInfo::new(SERVICE, &name, &format!("{}.local.", host_label(&name)), (), port, props)
            .map_err(err)?
            .enable_addr_auto();
        let fullname = info.get_fullname().to_string();
        daemon.register(info).map_err(err)?;
        Ok(Advert { daemon, fullname })
    }
}

impl Drop for Advert {
    fn drop(&mut self) {
        if let Ok(rx) = self.daemon.unregister(&self.fullname) {
            let _ = rx.recv_timeout(std::time::Duration::from_secs(1));
        }
        let _ = self.daemon.shutdown();
    }
}

/// The guest's live list of hosts; stops when dropped.
pub struct Browser {
    daemon: ServiceDaemon,
    list: Arc<Mutex<Vec<Found>>>,
}

impl Browser {
    pub fn start() -> io::Result<Browser> {
        let daemon = ServiceDaemon::new().map_err(err)?;
        let b = Browser { daemon, list: Arc::new(Mutex::new(Vec::new())) };
        b.browse()?;
        Ok(b)
    }

    fn browse(&self) -> io::Result<()> {
        let rx = self.daemon.browse(SERVICE).map_err(err)?;
        let list = self.list.clone();
        std::thread::Builder::new().name("mdns-browse".into()).spawn(move || {
            while let Ok(ev) = rx.recv() {
                match ev {
                    ServiceEvent::ServiceResolved(info) => {
                        let v = info.get_property_val_str("v").unwrap_or("");
                        if v != PROTOCOL_VERSION.to_string() {
                            continue; // another 1share version: it couldn't connect anyway
                        }
                        let addrs = info.get_addresses_v4();
                        let Some(addr) = addrs.iter().min().copied().map(IpAddr::V4) else { continue };
                        let f = Found {
                            name: info.get_property_val_str("name").unwrap_or("?").to_string(),
                            os: info.get_property_val_str("os").unwrap_or("?").to_string(),
                            addr,
                            port: info.get_port(),
                            fullname: info.get_fullname().to_string(),
                        };
                        let mut l = list.lock().unwrap_or_else(|e| e.into_inner());
                        let is_new = !l.iter().any(|x| x.fullname == f.fullname && x.addr == f.addr);
                        l.retain(|x| x.fullname != f.fullname);
                        if is_new {
                            log!("[guest] found host {} at {}", f.name, f.addr);
                        }
                        l.push(f);
                        l.sort_by(|a, b| a.name.cmp(&b.name));
                        publish(&l);
                    }
                    ServiceEvent::ServiceRemoved(_, fullname) => {
                        let mut l = list.lock().unwrap_or_else(|e| e.into_inner());
                        l.retain(|x| x.fullname != fullname);
                        publish(&l);
                    }
                    _ => {}
                }
            }
        })?;
        Ok(())
    }

    pub fn hosts(&self) -> Vec<Found> {
        self.list.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Forget what was found and ask the network again (after a disconnect).
    pub fn refresh(&self) {
        let _ = self.daemon.stop_browse(SERVICE);
        self.list.lock().unwrap_or_else(|e| e.into_inner()).clear();
        publish(&[]);
        if let Err(e) = self.browse() {
            log!("[guest] {e}");
        }
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.daemon.stop_browse(SERVICE);
        let _ = self.daemon.shutdown();
        publish(&[]);
    }
}

/// Show the list in the app.
fn publish(hosts: &[Found]) {
    let hosts = hosts.to_vec();
    crate::features::share::status::update(|s| s.hosts = hosts);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_labels_are_valid() {
        assert_eq!(host_label("Sam's MacBook Pro"), "sam-s-macbook-pro");
        assert_eq!(host_label("..."), "1share-host");
        assert_eq!(host_label("DESKTOP-7Q2"), "desktop-7q2");
    }
}
