// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! One connected Assist: frames in, input out, end.
//!
//! The session runs on its connection's thread. The socket has a short read
//! timeout, so one loop both reads frames and sends queued input and the End request.

use super::Input;
use crate::core::log;
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

/// How long the helper waits for Assist to confirm the End.
const CLOSE_WAIT: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    View,
    Control,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::View => "view only",
            Mode::Control => "control allowed",
        }
    }
}

/// A decoded frame, ready for a texture.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ended {
    /// The helper clicked End.
    ByHelper,
    /// Assist closed or the connection dropped.
    ByAssist,
}

pub struct Session {
    pub id: String,
    pub name: String,
    pub os: String,
    pub mode: Mode,
    /// Network address of the computer being helped.
    pub peer: IpAddr,
    pub started: Instant,
    frame: Mutex<Option<Arc<Frame>>>,
    seq: AtomicU64,
    input: Mutex<Vec<String>>,
    end_requested: AtomicBool,
    ended: AtomicBool,
}

fn is_timeout(e: &tungstenite::Error) -> bool {
    matches!(e, tungstenite::Error::Io(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut))
}

fn decode(jpeg: &[u8]) -> Option<Frame> {
    let img = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg).ok()?.to_rgba8();
    Some(Frame { width: img.width(), height: img.height(), rgba: img.into_raw() })
}

impl Session {
    pub fn new(id: String, name: String, os: String, mode: Mode, peer: IpAddr) -> Session {
        Session {
            id,
            name,
            os,
            mode,
            peer,
            started: Instant::now(),
            frame: Mutex::new(None),
            seq: AtomicU64::new(0),
            input: Mutex::new(Vec::new()),
            end_requested: AtomicBool::new(false),
            ended: AtomicBool::new(false),
        }
    }

    /// The newest frame and its number (0: none yet).
    pub fn frame(&self) -> (u64, Option<Arc<Frame>>) {
        let f = self.frame.lock().unwrap_or_else(|e| e.into_inner()).clone();
        (self.seq.load(Ordering::Acquire), f)
    }

    /// Queue a mouse or keyboard event for Assist. Dropped in View only mode.
    pub fn send(&self, input: &Input) {
        if self.mode != Mode::Control || self.is_ended() {
            return;
        }
        if let Ok(json) = serde_json::to_string(input) {
            self.input.lock().unwrap_or_else(|e| e.into_inner()).push(json);
        }
    }

    /// End the session: Assist is told to close and exits.
    pub fn end(&self) {
        self.end_requested.store(true, Ordering::Release);
    }

    pub fn is_ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }

    /// Run the session until it ends. The stream must have a short read timeout.
    /// `changed` is called when it ends, so the app's session list updates.
    /// (Viewer windows poll for new frames themselves.)
    pub fn run<S: Read + Write>(&self, ws: &mut WebSocket<S>, changed: &dyn Fn()) -> Ended {
        let how = self.serve(ws);
        self.ended.store(true, Ordering::Release);
        changed();
        how
    }

    fn serve<S: Read + Write>(&self, ws: &mut WebSocket<S>) -> Ended {
        loop {
            if self.end_requested.load(Ordering::Acquire) {
                let _ = ws.close(None);
                let _ = ws.flush();
                // Wait briefly for Assist's reply, so the close is clean on both sides.
                let t = Instant::now();
                while t.elapsed() < CLOSE_WAIT {
                    match ws.read() {
                        Ok(_) => {}
                        Err(e) if is_timeout(&e) => {}
                        Err(_) => break,
                    }
                }
                return Ended::ByHelper;
            }
            let queued = std::mem::take(&mut *self.input.lock().unwrap_or_else(|e| e.into_inner()));
            if !queued.is_empty() {
                for json in queued {
                    if ws.write(Message::Text(json)).is_err() {
                        return Ended::ByAssist;
                    }
                }
                if ws.flush().is_err() {
                    return Ended::ByAssist;
                }
            }
            match ws.read() {
                Ok(Message::Binary(b)) => {
                    if let Some(f) = decode(&b) {
                        *self.frame.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(f));
                        self.seq.fetch_add(1, Ordering::AcqRel);
                    }
                }
                Ok(Message::Close(_)) => return Ended::ByAssist,
                Ok(_) => {}
                Err(e) if is_timeout(&e) => {}
                Err(_) => return Ended::ByAssist,
            }
        }
    }
}

/// Repaint the app (sessions coming and going).
pub fn repaint() {
    log::changed();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};
    use std::thread;

    /// A session on the helper's side and a fake Assist over loopback.
    fn pair(mode: Mode) -> (Arc<Session>, thread::JoinHandle<Ended>, WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let sess = Arc::new(Session::new("s1".into(), "PC".into(), "windows".into(), mode, addr.ip()));
        let s2 = sess.clone();
        let h = thread::spawn(move || {
            let (stream, _) = l.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_millis(10))).unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            s2.run(&mut ws, &|| {})
        });
        let (assist, _) = tungstenite::connect(format!("ws://{addr}/ws/agent")).unwrap();
        (sess, h, assist)
    }

    fn tiny_jpeg() -> Vec<u8> {
        let mut buf = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut buf).encode_image(&image::RgbImage::new(8, 4)).unwrap();
        buf
    }

    #[test]
    fn frames_arrive_and_end_closes_assist() {
        let (sess, h, mut assist) = pair(Mode::Control);
        assist.send(Message::Binary(tiny_jpeg())).unwrap();
        let t = Instant::now();
        while sess.frame().0 == 0 && t.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(5));
        }
        let (n, f) = sess.frame();
        assert_eq!(n, 1);
        let f = f.unwrap();
        assert_eq!((f.width, f.height, f.rgba.len()), (8, 4, 8 * 4 * 4));

        sess.send(&Input::Down { b: 0 });
        assert_eq!(assist.read().unwrap(), Message::Text(r#"{"t":"down","b":0}"#.into()));

        sess.end();
        // Assist sees the close (its reply is sent automatically) ...
        assert!(matches!(assist.read().unwrap(), Message::Close(_)));
        let _ = assist.flush();
        // ... and the session reports who ended it.
        assert_eq!(h.join().unwrap(), Ended::ByHelper);
        assert!(sess.is_ended());
    }

    #[test]
    fn view_only_sends_no_input_and_assist_can_leave() {
        let (sess, h, mut assist) = pair(Mode::View);
        sess.send(&Input::Down { b: 0 });
        assist.close(None).unwrap();
        // Assist's own close: nothing else (no input) arrives before the reply.
        loop {
            match assist.read() {
                Ok(Message::Text(t)) => panic!("input sent in view only mode: {t}"),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        assert_eq!(h.join().unwrap(), Ended::ByAssist);
        assert!(sess.is_ended());
    }
}
