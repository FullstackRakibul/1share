// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! Saved settings (`~/.1share.json`) and the password in the OS keychain.

use crate::features::share::clipboard::ClipMode;
use crate::log;
use crate::core::proto::Side;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const DEFAULT_PORT: u16 = 24800;
const KEYRING_SERVICE: &str = "1share";
const KEYRING_USER: &str = "shared-password";

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Config {
    /// "host" or "guest"
    #[serde(default = "default_mode")]
    pub mode: String,
    /// Kept in the OS keychain; only stored here if the keychain is unavailable.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub password: String,
    #[serde(default = "default_port")]
    pub port: u16,
    /// host only: where the guest screen is
    #[serde(default = "default_side")]
    pub side: Side,
    /// guest only: the host's address or name; empty or "auto" = find it on the network
    #[serde(default)]
    pub host: String,
    #[serde(default = "default_speed")]
    pub speed: f64,
    /// guest only: swap Ctrl and Cmd (default: automatic)
    #[serde(default)]
    pub swap: Option<bool>,
    #[serde(default)]
    pub clipboard: ClipMode,
    /// Linux guest on Wayland without XWayland: "WIDTHxHEIGHT"
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub screen: String,
    /// The app resumes sharing on start if it was sharing when it closed.
    #[serde(default)]
    pub running: bool,
}

fn default_mode() -> String {
    "host".into()
}
fn default_port() -> u16 {
    DEFAULT_PORT
}
fn default_side() -> Side {
    Side::Right
}
fn default_speed() -> f64 {
    1.0
}

impl Default for Config {
    fn default() -> Self {
        Config {
            mode: default_mode(),
            password: String::new(),
            port: DEFAULT_PORT,
            side: Side::Right,
            host: String::new(),
            speed: 1.0,
            swap: None,
            clipboard: ClipMode::default(),
            screen: String::new(),
            running: false,
        }
    }
}

impl Config {
    pub fn is_guest(&self) -> bool {
        self.mode == "guest"
    }

    /// Guest: no address given, find the host on the network.
    pub fn host_is_auto(&self) -> bool {
        let h = self.host.trim();
        h.is_empty() || h.eq_ignore_ascii_case("auto")
    }
}

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_path() -> PathBuf {
    home().join(".1share.json")
}

/// Settings of 1share v0.1, when it was still called kvmshare.
fn old_config_path() -> PathBuf {
    home().join(".kvmshare.json")
}

/// Move `~/.kvmshare.json` to `~/.1share.json` once.
fn migrate() {
    let (old, new) = (old_config_path(), config_path());
    if old.exists() && !new.exists() {
        match std::fs::rename(&old, &new) {
            Ok(()) => log!("Moved settings from {} to {}", old.display(), new.display()),
            Err(e) => log!("Could not move {}: {e}", old.display()),
        }
    }
}

fn keyring_entry() -> Option<keyring::Entry> {
    keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).ok()
}

fn keyring_get() -> Option<String> {
    keyring_entry()?.get_password().ok()
}

fn keyring_set(pw: &str) -> Result<(), String> {
    let e = keyring_entry().ok_or("keychain unavailable")?;
    e.set_password(pw).map_err(|e| e.to_string())
}

fn write_file(c: &Config) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(c).map_err(std::io::Error::other)?;
    std::fs::write(config_path(), text)
}

/// Load the settings, with the password from the keychain.
pub fn load() -> Option<Config> {
    migrate();
    let text = std::fs::read_to_string(config_path()).ok()?;
    let mut c: Config = serde_json::from_str(&text).ok()?;
    if c.password.is_empty() {
        c.password = keyring_get().unwrap_or_default();
    } else {
        // First start of v0.2: move the password into the keychain.
        match keyring_set(&c.password) {
            Ok(()) if keyring_get().as_deref() == Some(c.password.as_str()) => {
                let mut without = c.clone();
                without.password.clear();
                if write_file(&without).is_ok() {
                    log!("Moved the password from {} to the system keychain.", config_path().display());
                }
            }
            Ok(()) => {}
            Err(e) => log!("Keychain unavailable ({e}); the password stays in {}.", config_path().display()),
        }
    }
    Some(c)
}

/// Save the settings; the password goes to the keychain when possible.
pub fn save(c: &Config) {
    let mut file = c.clone();
    if !c.password.is_empty() {
        match keyring_set(&c.password) {
            Ok(()) => file.password.clear(),
            Err(e) => log!("Keychain unavailable ({e}); saving the password in {}.", config_path().display()),
        }
    }
    if let Err(e) = write_file(&file) {
        log!("Could not save settings to {}: {e}", config_path().display());
    }
}

/// Parse "1920x1080".
pub fn parse_screen(s: &str) -> Option<(u32, u32)> {
    let (w, h) = s.trim().to_lowercase().split_once('x').map(|(a, b)| (a.trim().to_string(), b.trim().to_string()))?;
    let (w, h) = (w.parse().ok()?, h.parse().ok()?);
    (w > 0 && h > 0).then_some((w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_settings_still_load() {
        let v1 = r#"{"mode":"guest","password":"secret12","port":24800,"side":"Right","host":"10.0.0.2","speed":1.0,"swap":null}"#;
        let c: Config = serde_json::from_str(v1).unwrap();
        assert_eq!(c.clipboard, ClipMode::TextImages);
        assert_eq!(c.host, "10.0.0.2");
        assert!(!c.host_is_auto());
        let c = Config { host: "Auto".into(), ..Config::default() };
        assert!(c.host_is_auto());
    }

    #[test]
    fn screen_sizes() {
        assert_eq!(parse_screen("1920x1080"), Some((1920, 1080)));
        assert_eq!(parse_screen(" 2560 X 1440 "), Some((2560, 1440)));
        assert_eq!(parse_screen("0x5"), None);
        assert_eq!(parse_screen("big"), None);
    }
}
