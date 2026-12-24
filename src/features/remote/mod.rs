// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! Remote: see and control another computer's screen (link mode).
//!
//! There is one program. The helper's 1share runs `server` on port 24810 and hands
//! out one-time links. The link page offers 1share itself (the helper's own file for
//! the same OS, `builds/` for others), renamed to carry the session:
//!
//!   Windows: 1share_192.168.1.20-24810_K7Q2-9PXM.exe   macOS/Linux: 1share_192.168.1.20-24810_K7Q2-9PXM
//!
//! At startup `main` reads its own file name with `launch`: a session in the name means
//! Assist mode (`assist`) instead of the app. Assist asks Allow control / View only /
//! Deny, then connects out over a WebSocket: JPEG frames go to the helper, mouse and
//! keyboard events (`Input`, JSON) come back. `viewer` shows the screen in a 1share window.
//!
//! PREVIEW: the connection is NOT encrypted yet (phase 1c). Test on your own computers only.

pub mod assist;
pub mod server;
pub mod session;
pub mod stream;
pub mod viewer;

use serde::{Deserialize, Serialize};

/// The helper's port for the link page, downloads and Assist's WebSocket.
pub const PORT: u16 = 24810;

/// Start of every session file name: `1share_<address>-<port>_<TOKEN>(.exe)`.
pub const SESSION_PREFIX: &str = "1share_";

/// Length of a token as shown: `XXXX-XXXX`.
const TOKEN_LEN: usize = 9;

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

/// The file name a session's download is served under: the address and token in it
/// mean the person being helped types nothing.
pub fn session_file_name(address: &str, port: u16, token: &str, os: &str) -> String {
    let ext = if os == "windows" { ".exe" } else { "" };
    format!("{SESSION_PREFIX}{address}-{port}_{token}{ext}")
}

/// `K7Q2-9PXM` from the start of `s` (upper-cased; letters and digits, a dash in the middle).
fn read_token(s: &str) -> Option<String> {
    let t = s.chars().take(TOKEN_LEN).collect::<String>().to_ascii_uppercase();
    let ok = t.len() == TOKEN_LEN
        && t.bytes().enumerate().all(|(i, b)| if i == 4 { b == b'-' } else { b.is_ascii_alphanumeric() });
    ok.then_some(t)
}

/// `address:port`, if both are valid.
fn read_host(address: &str, port: &str) -> Option<String> {
    let port: u16 = port.parse().ok().filter(|p| *p != 0)?;
    server::valid_address(address).then(|| format!("{address}:{port}"))
}

fn strip_prefix_ignore_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &s[prefix.len()..])
}

/// Reads `1share_<address>-<port>_<TOKEN>` back from a file name.
/// Not `file_stem()`: IP addresses have dots, and Mac/Linux files have no extension.
/// Whatever follows the token is ignored: ".exe" and the " (1)" or "-2" that
/// browsers add to repeated downloads.
pub fn parse_session_name(name: &str) -> Option<Target> {
    let rest = strip_prefix_ignore_case(name, SESSION_PREFIX)?;
    let (addr, after) = rest.split_once('_')?;
    let (address, port) = addr.rsplit_once('-')?;
    Some(Target { host: read_host(address, port)?, token: read_token(after)? })
}

/// Reads a link the helper sent: `http://192.168.1.20:24810/j/K7Q2-9PXM`. Pasting is
/// forgiving: spaces, no `http://`, a trailing slash, lower case, no port (24810).
/// A session file name works too.
pub fn parse_link(text: &str) -> Option<Target> {
    let text = text.trim();
    if let Some(t) = parse_session_name(text) {
        return Some(t);
    }
    let rest = ["http://", "https://"].iter().find_map(|p| strip_prefix_ignore_case(text, p)).unwrap_or(text);
    let (host, path) = rest.split_once('/')?;
    let token = path.trim_end_matches('/').strip_prefix("j/")?;
    if token.len() != TOKEN_LEN {
        return None;
    }
    let (address, port) = host.rsplit_once(':').unwrap_or((host, ""));
    let port = if port.is_empty() { PORT.to_string() } else { port.to_string() };
    Some(Target { host: read_host(address, &port)?, token: read_token(token)? })
}

/// How this start of 1share runs, decided before any window opens.
#[derive(Debug, Clone, PartialEq)]
pub enum Launch {
    /// The normal app (or a CLI command).
    App,
    /// Assist mode for this session. Its token is checked first: a used or expired
    /// one (a downloaded copy run again) asks for a new link.
    Session(Target),
    /// Assist mode, asking for a link first.
    AskForLink,
}

/// Decides from the program's own file name and its arguments:
/// - `1share assist [LINK]`: Assist mode (the link, else the name's session, else ask);
/// - a session in the file name: Assist mode for it;
/// - a name shaped like one but unreadable (`1share_<...>-<port>_<...>`): ask for the link;
/// - anything else (`1share.exe`, a renamed copy, "1share (1).exe"): the app.
pub fn launch(file_name: &str, args: &[String]) -> Launch {
    let from_name = parse_session_name(file_name);
    if args.first().map(String::as_str) == Some("assist") {
        return match args.get(1).and_then(|a| parse_link(a)).or(from_name) {
            Some(t) => Launch::Session(t),
            None => Launch::AskForLink,
        };
    }
    if let Some(t) = from_name {
        return Launch::Session(t);
    }
    let looks_like_session = strip_prefix_ignore_case(file_name, SESSION_PREFIX)
        .and_then(|rest| rest.split_once('_'))
        .and_then(|(addr, _)| addr.rsplit_once('-'))
        .is_some_and(|(_, port)| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()));
    if looks_like_session {
        Launch::AskForLink
    } else {
        Launch::App
    }
}

/// The name `launch` reads: the program's file, or for an AppImage the AppImage
/// file (the program inside it keeps its own name).
pub fn own_file_name() -> String {
    if cfg!(target_os = "linux") {
        if let Some(n) = std::env::var_os("APPIMAGE").as_deref().and_then(|p| std::path::Path::new(p).file_name()) {
            return n.to_string_lossy().into_owned();
        }
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    fn session(host: &str, token: &str) -> Launch {
        Launch::Session(Target { host: host.into(), token: token.into() })
    }

    #[test]
    fn file_names_round_trip() {
        let n = session_file_name("192.168.1.20", PORT, "K7Q2-9PXM", "windows");
        assert_eq!(n, "1share_192.168.1.20-24810_K7Q2-9PXM.exe");
        let t = parse_session_name(&n).unwrap();
        assert_eq!(t, Target { host: "192.168.1.20:24810".into(), token: "K7Q2-9PXM".into() });
        // Mac and Linux: no extension, and the dots of the IP must survive.
        for os in ["macos", "linux"] {
            let n = session_file_name("10.0.0.5", PORT, "ABCD-EFGH", os);
            assert_eq!(n, "1share_10.0.0.5-24810_ABCD-EFGH");
            assert_eq!(parse_session_name(&n).unwrap().host, "10.0.0.5:24810");
        }
        // Host names may contain dashes: the port is after the last one.
        let t = parse_session_name("1share_my-pc.local-24810_ABCD-EFGH").unwrap();
        assert_eq!(t.host, "my-pc.local:24810");
    }

    #[test]
    fn valid_names_start_assist_mode() {
        for name in ["1share_192.168.1.20-24810_K7Q2-9PXM.exe", "1share_192.168.1.20-24810_K7Q2-9PXM"] {
            assert_eq!(launch(name, &[]), session("192.168.1.20:24810", "K7Q2-9PXM"), "{name}");
        }
        // Other arguments don't matter.
        assert_eq!(launch("1share_10.0.0.5-24810_ABCD-EFGH", &args(&["--tray"])), session("10.0.0.5:24810", "ABCD-EFGH"));
    }

    #[test]
    fn repeat_downloads_keep_working() {
        for name in [
            "1share_192.168.1.20-24810_K7Q2-9PXM (1).exe",
            "1share_192.168.1.20-24810_K7Q2-9PXM (2)",
            "1share_192.168.1.20-24810_K7Q2-9PXM(1).exe",
            "1share_192.168.1.20-24810_K7Q2-9PXM-2",
            "1share_192.168.1.20-24810_k7q2-9pxm.exe",
            "1SHARE_192.168.1.20-24810_K7Q2-9PXM.EXE",
        ] {
            assert_eq!(launch(name, &[]), session("192.168.1.20:24810", "K7Q2-9PXM"), "{name}");
        }
    }

    #[test]
    fn the_app_itself_and_renamed_copies_open_the_app() {
        for name in [
            "1share.exe",
            "1share",
            "1share (1).exe",
            "1share-0.2.0-windows-x64-setup.exe",
            "1share_portable.exe",
            "1share_0.2.0_windows.exe",
            "helpdesk.exe",
            "oneshare-3f2a9c.exe",
            "",
        ] {
            assert_eq!(launch(name, &[]), Launch::App, "{name}");
        }
    }

    #[test]
    fn broken_session_names_ask_for_the_link() {
        for name in [
            "1share_192.168.1.20-24810_SHORT.exe",
            "1share_192.168.1.20-24810_.exe",
            "1share_192.168.1.20-99999_K7Q2-9PXM.exe",
            "1share_-24810_K7Q2-9PXM.exe",
            "1share_192.168.1.20-24810_K7Q29PXM1.exe",
        ] {
            assert_eq!(parse_session_name(name), None, "{name}");
            assert_eq!(launch(name, &[]), Launch::AskForLink, "{name}");
        }
        // A valid name whose token is used up or expired still parses: Assist mode checks
        // the token with the helper and then asks for a new link (assist::after_check).
        assert!(parse_session_name("1share_192.168.1.20-24810_USED-LINK.exe").is_some());
    }

    #[test]
    fn assist_command_takes_a_link_or_asks() {
        assert_eq!(launch("1share.exe", &args(&["assist"])), Launch::AskForLink);
        assert_eq!(
            launch("1share.exe", &args(&["assist", "http://192.168.1.20:24810/j/K7Q2-9PXM"])),
            session("192.168.1.20:24810", "K7Q2-9PXM")
        );
        // No link given: the session in the name is used.
        assert_eq!(launch("1share_10.0.0.5-24810_ABCD-EFGH", &args(&["assist"])), session("10.0.0.5:24810", "ABCD-EFGH"));
        assert_eq!(launch("1share.exe", &args(&["assist", "not a link"])), Launch::AskForLink);
    }

    #[test]
    fn pasted_links_are_read_forgivingly() {
        let want = Some(Target { host: "192.168.1.20:24810".into(), token: "K7Q2-9PXM".into() });
        for text in [
            "http://192.168.1.20:24810/j/K7Q2-9PXM",
            "  http://192.168.1.20:24810/j/K7Q2-9PXM/ \n",
            "192.168.1.20:24810/j/K7Q2-9PXM",
            "HTTP://192.168.1.20:24810/j/k7q2-9pxm",
            "http://192.168.1.20/j/K7Q2-9PXM",
            "1share_192.168.1.20-24810_K7Q2-9PXM.exe",
        ] {
            assert_eq!(parse_link(text), want, "{text:?}");
        }
        for text in [
            "",
            "K7Q2-9PXM",
            "http://192.168.1.20:24810/",
            "http://192.168.1.20:24810/d/K7Q2-9PXM/windows",
            "http://evil/host:24810/j/K7Q2-9PXM",
            "http://192.168.1.20:24810/j/K7Q2-9PXM-extra",
        ] {
            assert_eq!(parse_link(text), None, "{text:?}");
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
