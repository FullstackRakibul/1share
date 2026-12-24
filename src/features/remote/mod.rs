// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! Remote: see and control another computer's screen (link mode).
//!
//! The helper's 1share runs `server` on port 24810 and hands out one-time links.
//! The person being helped opens the link and runs 1share Assist (`assist`), whose
//! file name carries the helper's address and the token. Assist asks Allow control /
//! View only / Deny, then connects out over a WebSocket: JPEG frames come in, mouse
//! and keyboard events (`Input`, JSON) go out. `viewer` shows the screen in a 1share window.
//!
//! PREVIEW: the connection is NOT encrypted yet (phase 1c). Test on your own computers only.

#[cfg(feature = "assist")]
pub mod assist;
#[cfg(feature = "remote")]
pub mod server;
#[cfg(feature = "remote")]
pub mod session;
#[cfg(feature = "assist")]
pub mod stream;
#[cfg(all(feature = "remote", feature = "gui"))]
pub mod viewer;

use serde::{Deserialize, Serialize};

/// The helper's port for the link page, downloads and Assist's WebSocket.
pub const PORT: u16 = 24810;

/// Start of every Assist file name: `1share-assist_<address>-<port>_<TOKEN>(.exe)`.
pub const ASSIST_PREFIX: &str = "1share-assist_";

/// One mouse or keyboard event from the viewer to Assist (JSON text message).
/// Positions are fractions (0 to 1) of the shared screen. Buttons: 0 left, 1 middle,
/// 2 right. Keys use browser `KeyboardEvent.key` names ("a", "A", "Enter", "Control").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Input {
    #[serde(rename = "move")]
    Move { x: f64, y: f64 },
    #[serde(rename = "down")]
    Down { b: u8 },
    #[serde(rename = "up")]
    Up { b: u8 },
    /// One wheel step: positive scrolls down.
    #[serde(rename = "wheel")]
    Wheel { dy: i32 },
    #[serde(rename = "key")]
    Key { k: String, down: bool },
}

/// Where Assist connects and with which one-time token.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    /// `address:port`
    pub host: String,
    pub token: String,
}

/// The Assist file name for a session: the address and token in it mean the
/// person being helped types nothing.
pub fn assist_file_name(address: &str, port: u16, token: &str, os: &str) -> String {
    let ext = if os == "windows" { ".exe" } else { "" };
    format!("{ASSIST_PREFIX}{address}-{port}_{token}{ext}")
}

/// Reads `1share-assist_<address>-<port>_<TOKEN>` back from a file name.
/// Not `file_stem()`: IP addresses have dots, and Mac/Linux files have no extension.
/// Browsers add " (1)" to repeated downloads: that part is dropped.
pub fn parse_assist_file_name(name: &str) -> Option<Target> {
    let stem = name.strip_suffix(".exe").unwrap_or(name);
    let stem = stem.split(' ').next()?;
    let rest = stem.strip_prefix(ASSIST_PREFIX)?;
    let (addr, token) = rest.split_once('_')?;
    let (ip, port) = addr.rsplit_once('-')?;
    if ip.is_empty() || port.parse::<u16>().is_err() || token.len() != 9 {
        return None;
    }
    Some(Target { host: format!("{ip}:{port}"), token: token.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_round_trip() {
        let n = assist_file_name("192.168.1.20", PORT, "K7Q2-9PXM", "windows");
        assert_eq!(n, "1share-assist_192.168.1.20-24810_K7Q2-9PXM.exe");
        let t = parse_assist_file_name(&n).unwrap();
        assert_eq!(t, Target { host: "192.168.1.20:24810".into(), token: "K7Q2-9PXM".into() });
        // Mac and Linux: no extension, and the dots of the IP must survive.
        let n = assist_file_name("10.0.0.5", PORT, "ABCD-EFGH", "macos");
        assert_eq!(n, "1share-assist_10.0.0.5-24810_ABCD-EFGH");
        assert_eq!(parse_assist_file_name(&n).unwrap().host, "10.0.0.5:24810");
        // Host names may contain dashes: the port is after the last one.
        let t = parse_assist_file_name("1share-assist_my-pc.local-24810_ABCD-EFGH").unwrap();
        assert_eq!(t.host, "my-pc.local:24810");
    }

    #[test]
    fn repeat_downloads_keep_working() {
        let t = parse_assist_file_name("1share-assist_192.168.1.20-24810_K7Q2-9PXM (1).exe").unwrap();
        assert_eq!(t.token, "K7Q2-9PXM");
        let t = parse_assist_file_name("1share-assist_192.168.1.20-24810_K7Q2-9PXM (2)").unwrap();
        assert_eq!(t.host, "192.168.1.20:24810");
    }

    #[test]
    fn bad_names_are_refused() {
        for n in [
            "1share-assist.exe",
            "assist_192.168.1.20-24810_K7Q2-9PXM.exe",
            "1share-assist_192.168.1.20_K7Q2-9PXM.exe",
            "1share-assist_192.168.1.20-port_K7Q2-9PXM.exe",
            "1share-assist_192.168.1.20-99999_K7Q2-9PXM.exe",
            "1share-assist_-24810_K7Q2-9PXM.exe",
            "1share-assist_192.168.1.20-24810_SHORT.exe",
            "1share-assist_192.168.1.20-24810.exe",
        ] {
            assert_eq!(parse_assist_file_name(n), None, "{n}");
        }
    }

    #[test]
    fn input_json_matches_the_prototype() {
        let j = |i: &Input| serde_json::to_string(i).unwrap();
        assert_eq!(j(&Input::Move { x: 0.5, y: 0.25 }), r#"{"t":"move","x":0.5,"y":0.25}"#);
        assert_eq!(j(&Input::Down { b: 2 }), r#"{"t":"down","b":2}"#);
        assert_eq!(j(&Input::Wheel { dy: -1 }), r#"{"t":"wheel","dy":-1}"#);
        assert_eq!(j(&Input::Key { k: "A".into(), down: true }), r#"{"t":"key","k":"A","down":true}"#);
        let back: Input = serde_json::from_str(r#"{"t":"up","b":0}"#).unwrap();
        assert_eq!(back, Input::Up { b: 0 });
    }
}
