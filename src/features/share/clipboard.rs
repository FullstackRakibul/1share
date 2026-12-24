// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! Clipboard sync at hand-over: text and images.
//!
//! The host sends its clipboard just before `Enter` (if it changed since the
//! last sync); the guest sends its clipboard just before `Leave`. A transfer is
//! `ClipBegin` + `ClipChunk`s of at most 48 KiB, applied only when complete.
//! Images travel as PNG.
//!
//! One thread owns the system clipboard (arboard). It also keeps the loop
//! guard, so "read, compare, remember" and "write, read back, remember" happen
//! in order and never race each other.

use crate::log;
use crate::core::proto::{ClipKind, Msg};
use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub const CHUNK: usize = 48 * 1024;
pub const MAX_TEXT: usize = 2 * 1024 * 1024;
pub const MAX_IMAGE_RAW: usize = 32 * 1024 * 1024;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClipMode {
    #[serde(rename = "off")]
    Off,
    #[serde(rename = "text")]
    Text,
    #[default]
    #[serde(rename = "text+images")]
    TextImages,
}

impl ClipMode {
    pub fn parse(s: &str) -> Option<ClipMode> {
        match s.trim().to_lowercase().as_str() {
            "off" | "no" | "none" => Some(ClipMode::Off),
            "text" => Some(ClipMode::Text),
            "text+images" | "on" | "all" | "images" => Some(ClipMode::TextImages),
            _ => None,
        }
    }

    fn allows(self, data: &ClipData) -> bool {
        match data {
            ClipData::Text(_) => self != ClipMode::Off,
            ClipData::Image { .. } => self == ClipMode::TextImages,
        }
    }
}

/// Current mode, changeable at any time (Off until 1share starts sharing).
static MODE: AtomicU8 = AtomicU8::new(0);

pub fn set_mode(m: ClipMode) {
    MODE.store(m as u8, Ordering::SeqCst);
}

pub fn mode() -> ClipMode {
    match MODE.load(Ordering::SeqCst) {
        1 => ClipMode::Text,
        2 => ClipMode::TextImages,
        _ => ClipMode::Off,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ClipData {
    Text(String),
    /// RGBA, 8 bits per channel.
    Image { w: u32, h: u32, rgba: Vec<u8> },
}

impl ClipData {
    pub fn hash(&self) -> u64 {
        let mut h = DefaultHasher::new();
        match self {
            ClipData::Text(t) => {
                0u8.hash(&mut h);
                t.hash(&mut h);
            }
            ClipData::Image { w, h: ht, rgba } => {
                1u8.hash(&mut h);
                (w, ht).hash(&mut h);
                rgba.hash(&mut h);
            }
        }
        h.finish()
    }

    fn describe(&self) -> String {
        match self {
            ClipData::Text(t) => format!("text ({} bytes)", t.len()),
            ClipData::Image { w, h, .. } => format!("image {w}x{h}"),
        }
    }
}

// ---------------------------------------------------------------- encoding

/// Clipboard content -> `ClipBegin` + `ClipChunk` messages. `Err` says why it was skipped.
pub fn to_messages(id: u32, data: &ClipData) -> Result<Vec<Msg>, String> {
    let (kind, bytes) = match data {
        ClipData::Text(t) => {
            if t.len() > MAX_TEXT {
                return Err(format!("text is {} bytes, more than the 2 MiB limit", t.len()));
            }
            (ClipKind::Text, t.as_bytes().to_vec())
        }
        ClipData::Image { w, h, rgba } => {
            let raw = (*w as usize) * (*h as usize) * 4;
            if raw > MAX_IMAGE_RAW {
                return Err(format!("image {w}x{h} is more than the 32 MiB limit"));
            }
            if rgba.len() != raw {
                return Err("image data has the wrong size".into());
            }
            (ClipKind::Png { w: *w, h: *h }, png_encode(*w, *h, rgba).map_err(|e| e.to_string())?)
        }
    };
    let mut out = vec![Msg::ClipBegin { id, kind, total: bytes.len() as u32 }];
    for (idx, part) in bytes.chunks(CHUNK).enumerate() {
        out.push(Msg::ClipChunk { id, idx: idx as u32, bytes: part.to_vec() });
    }
    Ok(out)
}

fn png_encode(w: u32, h: u32, rgba: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut writer = enc.write_header().map_err(io::Error::other)?;
    writer.write_image_data(rgba).map_err(io::Error::other)?;
    writer.finish().map_err(io::Error::other)?;
    Ok(out)
}

fn png_decode(bytes: &[u8], w: u32, h: u32) -> io::Result<Vec<u8>> {
    let mut dec = png::Decoder::new(io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().map_err(io::Error::other)?;
    let size = reader.output_buffer_size().ok_or_else(|| io::Error::other("image too big"))?;
    if size > MAX_IMAGE_RAW {
        return Err(io::Error::other("image too big"));
    }
    let mut buf = vec![0u8; size];
    let info = reader.next_frame(&mut buf).map_err(io::Error::other)?;
    if info.width != w || info.height != h {
        return Err(io::Error::other("image size does not match"));
    }
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf.chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf.chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return Err(io::Error::other("unexpected indexed image")),
    };
    Ok(rgba)
}

/// Rebuilds one transfer from its chunks.
#[derive(Default)]
pub struct Assembler {
    cur: Option<Partial>,
}

struct Partial {
    id: u32,
    kind: ClipKind,
    total: usize,
    next: u32,
    buf: Vec<u8>,
}

impl Assembler {
    /// Start a transfer. Too big: `Err`, and its chunks are ignored.
    pub fn begin(&mut self, id: u32, kind: ClipKind, total: u32) -> Result<(), String> {
        self.cur = None;
        let total = total as usize;
        match kind {
            ClipKind::Text if total > MAX_TEXT => return Err(format!("text of {total} bytes is over the limit")),
            ClipKind::Png { w, h } => {
                let raw = (w as usize).saturating_mul(h as usize).saturating_mul(4);
                // A PNG can be a little bigger than the raw pixels in the worst case.
                if raw > MAX_IMAGE_RAW || total > MAX_IMAGE_RAW + 1024 * 1024 {
                    return Err(format!("image {w}x{h} is over the limit"));
                }
            }
            _ => {}
        }
        self.cur = Some(Partial { id, kind, total, next: 0, buf: Vec::with_capacity(total.min(MAX_TEXT)) });
        Ok(())
    }

    /// Add a chunk. Returns the content once the transfer is complete.
    pub fn chunk(&mut self, id: u32, idx: u32, bytes: &[u8]) -> Option<Result<ClipData, String>> {
        let p = self.cur.as_mut()?;
        if p.id != id {
            return None;
        }
        if idx != p.next || p.buf.len() + bytes.len() > p.total {
            self.cur = None;
            return Some(Err("clipboard transfer arrived broken".into()));
        }
        p.next += 1;
        p.buf.extend_from_slice(bytes);
        if p.buf.len() < p.total {
            return None;
        }
        let p = self.cur.take()?;
        Some(match p.kind {
            ClipKind::Text => String::from_utf8(p.buf).map(ClipData::Text).map_err(|_| "text is not UTF-8".to_string()),
            ClipKind::Png { w, h } => {
                png_decode(&p.buf, w, h).map(|rgba| ClipData::Image { w, h, rgba }).map_err(|e| e.to_string())
            }
        })
    }

    /// Like `chunk`, but for a transfer that is complete right after `begin` (empty text).
    pub fn finish_empty(&mut self) -> Option<Result<ClipData, String>> {
        match &self.cur {
            Some(p) if p.total == 0 => {
                let p = self.cur.take()?;
                match p.kind {
                    ClipKind::Text => Some(Ok(ClipData::Text(String::new()))),
                    _ => Some(Err("empty image".into())),
                }
            }
            _ => None,
        }
    }
}

/// Remembers what is known to be on both computers, so nothing is sent twice
/// or sent back to where it came from.
#[derive(Default)]
pub struct Guard {
    /// Hash of the clipboard content at the last sync (sent, or received and read back).
    known: Option<u64>,
    /// Hash of the last content received from the other computer.
    received: Option<u64>,
}

impl Guard {
    /// The clipboard holds content with hash `h`: should it be sent?
    pub fn should_send(&mut self, h: u64) -> bool {
        if self.known == Some(h) || self.received == Some(h) {
            return false;
        }
        self.known = Some(h);
        true
    }

    /// Content `h` was received and put on the clipboard; reading it back gave `readback`
    /// (the OS may convert it slightly, e.g. images).
    pub fn received(&mut self, h: u64, readback: Option<u64>) {
        self.received = Some(h);
        self.known = readback.or(Some(h));
    }
}

// ---------------------------------------------------------------- the clipboard thread

enum Req {
    /// Read the clipboard; reply with it if it should be sent.
    TakeIfChanged(ClipMode, Sender<Option<ClipData>>),
    Apply(ClipData),
}

fn service() -> Option<&'static Mutex<Sender<Req>>> {
    static SVC: OnceLock<Option<Mutex<Sender<Req>>>> = OnceLock::new();
    SVC.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Req>();
        let (ready_tx, ready_rx) = mpsc::channel::<bool>();
        std::thread::Builder::new()
            .name("clipboard".into())
            .spawn(move || {
                let mut cb = match arboard::Clipboard::new() {
                    Ok(c) => {
                        let _ = ready_tx.send(true);
                        c
                    }
                    Err(e) => {
                        log!("[clipboard] not available: {e}");
                        let _ = ready_tx.send(false);
                        return;
                    }
                };
                let mut guard = Guard::default();
                for req in rx {
                    match req {
                        Req::TakeIfChanged(mode, reply) => {
                            let data = read(&mut cb, mode).filter(|d| guard.should_send(d.hash()));
                            let _ = reply.send(data);
                        }
                        Req::Apply(data) => {
                            let h = data.hash();
                            let what = data.describe();
                            let ok = match data {
                                ClipData::Text(t) => cb.set_text(t).map_err(|e| e.to_string()),
                                ClipData::Image { w, h, rgba } => cb
                                    .set_image(arboard::ImageData {
                                        width: w as usize,
                                        height: h as usize,
                                        bytes: rgba.into(),
                                    })
                                    .map_err(|e| e.to_string()),
                            };
                            match ok {
                                Ok(()) => {
                                    let back = read(&mut cb, ClipMode::TextImages).map(|d| d.hash());
                                    guard.received(h, back);
                                    log!("[clipboard] received {what}");
                                }
                                Err(e) => log!("[clipboard] could not set {what}: {e}"),
                            }
                        }
                    }
                }
            })
            .ok()?;
        match ready_rx.recv() {
            Ok(true) => Some(Mutex::new(tx)),
            _ => None,
        }
    })
    .as_ref()
}

fn read(cb: &mut arboard::Clipboard, mode: ClipMode) -> Option<ClipData> {
    if mode == ClipMode::Off {
        return None;
    }
    // Prefer text: apps that copy text often add a picture of it too.
    if let Ok(t) = cb.get_text() {
        if !t.is_empty() {
            return Some(ClipData::Text(t));
        }
    }
    if mode == ClipMode::TextImages {
        if let Ok(img) = cb.get_image() {
            return Some(ClipData::Image { w: img.width as u32, h: img.height as u32, rgba: img.bytes.into_owned() });
        }
    }
    None
}

/// Read this computer's clipboard if sharing is on and it changed since the last sync.
pub fn take_if_changed() -> Option<ClipData> {
    let mode = mode();
    if mode == ClipMode::Off {
        return None;
    }
    let (tx, rx) = mpsc::channel();
    service()?.lock().ok()?.send(Req::TakeIfChanged(mode, tx)).ok()?;
    rx.recv_timeout(Duration::from_secs(2)).ok().flatten()
}

/// Put received content on this computer's clipboard (in the background, in order).
pub fn apply(data: ClipData) {
    if !mode().allows(&data) {
        return;
    }
    if let Some(svc) = service() {
        if let Ok(tx) = svc.lock() {
            let _ = tx.send(Req::Apply(data));
        }
    }
}

/// The messages to send for this computer's clipboard, if any.
pub fn outgoing(next_id: &mut u32) -> Vec<Msg> {
    let Some(data) = take_if_changed() else { return Vec::new() };
    *next_id = next_id.wrapping_add(1);
    match to_messages(*next_id, &data) {
        Ok(msgs) => {
            log!("[clipboard] sending {}", data.describe());
            msgs
        }
        Err(why) => {
            log!("[clipboard] not sent: {why}");
            Vec::new()
        }
    }
}

/// Handle an incoming clipboard message.
pub fn incoming(asm: &mut Assembler, msg: Msg) {
    let done = match msg {
        Msg::ClipBegin { id, kind, total } => match asm.begin(id, kind, total) {
            Ok(()) => asm.finish_empty(),
            Err(why) => {
                log!("[clipboard] skipped: {why}");
                None
            }
        },
        Msg::ClipChunk { id, idx, bytes } => asm.chunk(id, idx, &bytes),
        _ => None,
    };
    match done {
        Some(Ok(data)) => apply(data),
        Some(Err(why)) => log!("[clipboard] {why}"),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(asm: &mut Assembler, msgs: Vec<Msg>) -> Option<Result<ClipData, String>> {
        let mut out = None;
        for m in msgs {
            out = match m {
                Msg::ClipBegin { id, kind, total } => {
                    asm.begin(id, kind, total).unwrap();
                    asm.finish_empty()
                }
                Msg::ClipChunk { id, idx, bytes } => asm.chunk(id, idx, &bytes),
                _ => unreachable!(),
            };
        }
        out
    }

    #[test]
    fn text_is_chunked_and_reassembled() {
        let text: String = "1share ✓ ".repeat(20_000); // ~220 KB: several chunks
        let msgs = to_messages(7, &ClipData::Text(text.clone())).unwrap();
        assert!(msgs.len() > 3);
        for m in &msgs[1..] {
            let Msg::ClipChunk { bytes, .. } = m else { panic!() };
            assert!(bytes.len() <= CHUNK);
            assert!(crate::core::proto::encode(m).unwrap().len() <= crate::core::proto::MAX_PLAIN);
        }
        let mut asm = Assembler::default();
        assert_eq!(feed(&mut asm, msgs).unwrap().unwrap(), ClipData::Text(text));
        // empty text works too
        let msgs = to_messages(8, &ClipData::Text(String::new())).unwrap();
        assert_eq!(feed(&mut asm, msgs).unwrap().unwrap(), ClipData::Text(String::new()));
    }

    #[test]
    fn image_round_trips_as_png() {
        let (w, h) = (300u32, 200u32);
        let rgba: Vec<u8> = (0..w * h * 4).map(|i| (i % 251) as u8).collect();
        let img = ClipData::Image { w, h, rgba };
        let msgs = to_messages(1, &img).unwrap();
        assert!(matches!(msgs[0], Msg::ClipBegin { kind: ClipKind::Png { w: 300, h: 200 }, .. }));
        let mut asm = Assembler::default();
        assert_eq!(feed(&mut asm, msgs).unwrap().unwrap(), img);
    }

    #[test]
    fn size_limits() {
        let big = "x".repeat(MAX_TEXT + 1);
        assert!(to_messages(1, &ClipData::Text(big)).is_err());
        let mut asm = Assembler::default();
        assert!(asm.begin(1, ClipKind::Text, (MAX_TEXT + 1) as u32).is_err());
        assert!(asm.begin(2, ClipKind::Png { w: 4000, h: 3000 }, 1000).is_err()); // 48 MB raw
        assert!(asm.begin(3, ClipKind::Png { w: 2000, h: 1000 }, 1000).is_ok());
        // chunks of a rejected transfer are ignored
        assert!(asm.begin(4, ClipKind::Text, u32::MAX).is_err());
        assert_eq!(asm.chunk(4, 0, b"abc"), None);
        // out-of-order chunk breaks the transfer
        asm.begin(5, ClipKind::Text, 6).unwrap();
        assert!(matches!(asm.chunk(5, 1, b"abc"), Some(Err(_))));
    }

    #[test]
    fn loop_guard() {
        let mut g = Guard::default();
        let a = ClipData::Text("a".into()).hash();
        let b = ClipData::Text("b".into()).hash();
        assert!(g.should_send(a));
        assert!(!g.should_send(a), "unchanged since the last sync");
        g.received(b, Some(b));
        assert!(!g.should_send(b), "never send back what was received");
        assert!(g.should_send(a), "a new copy is sent");
        // the OS changed the received image slightly when storing it
        let c = 111;
        let c_back = 222;
        g.received(c, Some(c_back));
        assert!(!g.should_send(c_back));
    }

    #[test]
    fn mode_parsing() {
        assert_eq!(ClipMode::parse("off"), Some(ClipMode::Off));
        assert_eq!(ClipMode::parse("Text"), Some(ClipMode::Text));
        assert_eq!(ClipMode::parse("text+images"), Some(ClipMode::TextImages));
        assert_eq!(serde_json::to_string(&ClipMode::TextImages).unwrap(), "\"text+images\"");
        assert!(!ClipMode::Text.allows(&ClipData::Image { w: 1, h: 1, rgba: vec![0; 4] }));
    }
}
