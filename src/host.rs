//! Host = the computer with the physical keyboard and mouse.
//!
//! The platform capture code (win.rs / mac.rs) feeds every input event into
//! `Host`, which decides whether it stays on this computer (`Pass`) or is
//! sent to the guest and hidden from this computer (`Block`).

use crate::plat;
use crate::proto::{self, Msg, Side};
use rdev::{Button, Key};
use std::io;
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Pass,
    Block,
}

/// Mouse jumps bigger than this (in one event) are stale events from before
/// the cursor was parked, not real movement.
const MAX_STEP: f64 = 400.0;

struct State {
    remote: bool,
    tx: Option<Sender<Msg>>,
    session: u64,
    /// Keys/buttons pressed while local: their release must reach this computer.
    held_keys: Vec<Key>,
    held_buttons: Vec<Button>,
}

pub struct Host {
    side: Side,
    st: Mutex<State>,
}

static HOST: OnceLock<Host> = OnceLock::new();

pub fn get() -> &'static Host {
    HOST.get().expect("host not started")
}

enum After {
    Nothing,
    /// Put the cursor in the middle of the screen (entering, and on macOS after each move).
    Park,
    Release(f64, f64),
}

impl Host {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn at_edge(&self, x: f64) -> bool {
        let b = plat::bounds();
        match self.side {
            Side::Right => x >= b.x + b.w - 1.0,
            Side::Left => x <= b.x,
        }
    }

    fn do_after(after: After) {
        match after {
            After::Nothing => {}
            After::Park => {
                let (px, py) = plat::park_point();
                plat::warp(px, py);
            }
            After::Release(x, y) => plat::warp(x, y),
        }
    }

    fn release_point(&self, y_ratio: Option<f64>) -> After {
        match y_ratio {
            None => {
                let (px, py) = plat::park_point();
                After::Release(px, py)
            }
            Some(r) => {
                let b = plat::bounds();
                let y = (b.y + r.clamp(0.0, 1.0) * b.h).min(b.y + b.h - 1.0);
                let x = match self.side {
                    Side::Right => b.x + b.w - 4.0,
                    Side::Left => b.x + 3.0,
                };
                After::Release(x, y)
            }
        }
    }

    /// `delta` is the raw movement if the platform reports it (macOS);
    /// otherwise it is computed from the parked cursor position (Windows).
    pub fn on_mouse(&self, x: f64, y: f64, delta: Option<(f64, f64)>) -> Action {
        let mut st = self.lock();
        let after;
        let action;
        if !st.remote {
            if st.tx.is_some() && self.at_edge(x) {
                let b = plat::bounds();
                let ratio = ((y - b.y) / b.h).clamp(0.0, 1.0);
                st.remote = true;
                send(&st, Msg::Enter { side: self.side, y: ratio });
                after = After::Park;
                action = Action::Block;
            } else {
                return Action::Pass;
            }
        } else {
            let (dx, dy) = delta.unwrap_or_else(|| {
                let (px, py) = plat::park_point();
                (x - px, y - py)
            });
            if (dx != 0.0 || dy != 0.0) && dx.abs() < MAX_STEP && dy.abs() < MAX_STEP {
                send(&st, Msg::Move { dx, dy });
            }
            // Windows blocks the move, so the cursor never leaves the park point.
            // macOS may still move it, so put it back.
            after = if delta.is_some() { After::Park } else { After::Nothing };
            action = Action::Block;
        }
        drop(st);
        Self::do_after(after);
        action
    }

    pub fn on_key(&self, key: Key, down: bool) -> Action {
        let mut st = self.lock();
        if !st.remote {
            track(&mut st.held_keys, key, down);
            return Action::Pass;
        }
        if !down && st.held_keys.contains(&key) {
            track(&mut st.held_keys, key, false);
            return Action::Pass;
        }
        // Emergency exit: Scroll Lock / Pause (F14 / F15 on a Mac keyboard).
        if down && matches!(key, Key::ScrollLock | Key::Pause) {
            send(&st, Msg::Leave { y: 0.5 }); // tells the guest to let go of keys
            st.remote = false;
            let after = self.release_point(Some(0.5));
            drop(st);
            Self::do_after(after);
            eprintln!("[host] emergency key: control is back on this computer");
            return Action::Block;
        }
        send(&st, if down { Msg::KeyDown(key) } else { Msg::KeyUp(key) });
        Action::Block
    }

    pub fn on_button(&self, b: Button, down: bool) -> Action {
        let mut st = self.lock();
        if !st.remote {
            track(&mut st.held_buttons, b, down);
            return Action::Pass;
        }
        if !down && st.held_buttons.contains(&b) {
            track(&mut st.held_buttons, b, false);
            return Action::Pass;
        }
        send(&st, if down { Msg::ButtonDown(b) } else { Msg::ButtonUp(b) });
        Action::Block
    }

    pub fn on_scroll(&self, dx: i32, dy: i32) -> Action {
        let st = self.lock();
        if !st.remote {
            return Action::Pass;
        }
        if dx != 0 || dy != 0 {
            send(&st, Msg::Scroll { dx, dy });
        }
        Action::Block
    }

    /// Guest says the cursor came back (or the connection died: `None`).
    fn go_local(&self, session: u64, y_ratio: Option<f64>) {
        let mut st = self.lock();
        if st.session != session || !st.remote {
            return;
        }
        st.remote = false;
        let after = self.release_point(y_ratio);
        drop(st);
        Self::do_after(after);
    }
}

fn track<T: PartialEq>(list: &mut Vec<T>, item: T, down: bool) {
    if down {
        if !list.contains(&item) {
            list.push(item);
        }
    } else {
        list.retain(|x| *x != item);
    }
}

fn send(st: &State, msg: Msg) {
    if let Some(tx) = &st.tx {
        let _ = tx.send(msg);
    }
}

pub struct HostConfig {
    pub port: u16,
    pub side: Side,
    pub password: String,
}

/// Starts networking in the background, then runs the input capture
/// on the current (main) thread. Only returns on error.
pub fn run(cfg: HostConfig) -> io::Result<()> {
    HOST.set(Host {
        side: cfg.side,
        st: Mutex::new(State {
            remote: false,
            tx: None,
            session: 0,
            held_keys: Vec::new(),
            held_buttons: Vec::new(),
        }),
    })
    .map_err(|_| io::Error::other("host already running"))?;

    let listener = TcpListener::bind(("0.0.0.0", cfg.port))?;
    println!("kvmshare host is running.");
    println!("  On the other computer run the guest with this address: {}", local_ip_hint());
    println!("  Port: {}   Guest screen is on the {:?} side.", cfg.port, cfg.side);
    println!("  Move the mouse past the {:?} edge to control the guest.", cfg.side);
    println!("  Emergency: press Scroll Lock (F14 on a Mac keyboard) to take control back.");

    let stretched = proto::stretch_password(&cfg.password);
    thread::spawn(move || {
        for conn in listener.incoming() {
            match conn {
                Ok(stream) => {
                    thread::spawn(move || {
                        let peer = stream.peer_addr().map(|a| a.to_string()).unwrap_or_default();
                        match session(stream, &stretched) {
                            Ok(()) => eprintln!("[host] guest {peer} disconnected"),
                            Err(e) => eprintln!("[host] guest {peer}: {e}"),
                        }
                    });
                }
                Err(e) => eprintln!("[host] accept failed: {e}"),
            }
        }
    });

    plat::capture()
}

fn session(mut stream: TcpStream, stretched: &[u8; 32]) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let (mut sealer, mut opener) = proto::handshake(&mut stream, stretched, true)?;
    sealer.send(&mut stream, &Msg::Hello { os: plat::OS.into() })?;
    let guest_os = match opener.recv(&mut stream)? {
        Msg::Hello { os } => os,
        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "expected hello")),
    };

    let host = get();
    let (tx, rx) = mpsc::channel::<Msg>();
    let (id, was_remote) = {
        let mut st = host.lock();
        st.session += 1;
        let was_remote = std::mem::replace(&mut st.remote, false); // an older guest had control
        st.tx = Some(tx); // replacing the sender ends any older session's writer
        (st.session, was_remote)
    };
    if was_remote {
        Host::do_after(host.release_point(None));
    }
    eprintln!("[host] guest connected ({guest_os}) from {}", stream.peer_addr()?);

    let mut rstream = stream.try_clone()?;
    let reader = thread::spawn(move || {
        loop {
            match opener.recv(&mut rstream) {
                Ok(Msg::Leave { y }) => get().go_local(id, Some(y)),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        let _ = rstream.shutdown(Shutdown::Both);
    });

    let result = loop {
        let msg = match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(m) => m,
            Err(RecvTimeoutError::Timeout) => Msg::Ping,
            Err(RecvTimeoutError::Disconnected) => break Ok(()),
        };
        if let Err(e) = sealer.send(&mut stream, &msg) {
            break Err(e);
        }
    };

    {
        let mut st = host.lock();
        if st.session == id {
            st.tx = None;
        }
    }
    host.go_local(id, None);
    let _ = stream.shutdown(Shutdown::Both);
    let _ = reader.join();
    match result {
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe || e.kind() == io::ErrorKind::NotConnected => Ok(()),
        other => other,
    }
}

/// Best guess of this computer's LAN address (no packets are sent).
pub fn local_ip_hint() -> String {
    std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("8.8.8.8:80")?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "<this computer's IP>".into())
}

// Uses the fixed 1920x1080 test screen, so it only runs on the test platform.
#[cfg(all(test, not(any(windows, target_os = "macos"))))]
mod tests {
    use super::*;
    use crate::guest::{Guest, Inject};
    use crate::plat::Rect;

    struct Null;
    impl Inject for Null {
        fn move_to(&mut self, _: f64, _: f64) {}
        fn button(&mut self, _: Button, _: bool) {}
        fn key(&mut self, _: Key, _: bool, _: bool) {}
        fn scroll(&mut self, _: i32, _: i32) {}
    }

    #[test]
    fn full_round_trip_over_tcp() {
        let _ = HOST.set(Host {
            side: Side::Right,
            st: Mutex::new(State { remote: false, tx: None, session: 0, held_keys: vec![], held_buttons: vec![] }),
        });
        let h = get();
        let pw = proto::stretch_password("correct horse");
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let _ = session(s, &pw);
        });

        // guest side, by hand
        let mut s = TcpStream::connect(addr).unwrap();
        let (mut tx, mut rx) = proto::handshake(&mut s, &pw, false).unwrap();
        assert!(matches!(rx.recv(&mut s).unwrap(), Msg::Hello { .. }));
        tx.send(&mut s, &Msg::Hello { os: "test".into() }).unwrap();
        while h.lock().tx.is_none() {
            thread::sleep(Duration::from_millis(5));
        }

        // Shift held locally before crossing: its release must stay local.
        assert_eq!(h.on_key(Key::ShiftLeft, true), Action::Pass);
        assert_eq!(h.on_mouse(500.0, 300.0, None), Action::Pass);
        assert_eq!(h.on_mouse(1919.0, 540.0, None), Action::Block); // right edge
        let enter = rx.recv(&mut s).unwrap();
        assert_eq!(enter, Msg::Enter { side: Side::Right, y: 0.5 });
        assert_eq!(h.on_key(Key::ShiftLeft, false), Action::Pass);
        assert_eq!(h.on_key(Key::KeyA, true), Action::Block);
        assert_eq!(h.on_mouse(950.0, 545.0, None), Action::Block); // park is 960,540
        assert_eq!(h.on_mouse(1919.0, 0.0, None), Action::Block); // stale jump: dropped

        let b = Rect { x: 0.0, y: 0.0, w: 800.0, h: 600.0 };
        let mut g = Guest::new(Null, 1.0, false, false, b);
        assert_eq!(g.handle(enter, || b), None); // guest cursor at 0,300
        let mut reply = None;
        for _ in 0..2 {
            let m = rx.recv(&mut s).unwrap();
            reply = g.handle(m, || b);
        }
        assert_eq!(reply, Some(Msg::Leave { y: 305.0 / 600.0 })); // moved -10: left the guest
        tx.send(&mut s, reply.as_ref().unwrap()).unwrap();
        for _ in 0..200 {
            if !h.lock().remote {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(!h.lock().remote, "host should be local again");
        assert_eq!(h.on_key(Key::KeyB, true), Action::Pass);
    }
}
