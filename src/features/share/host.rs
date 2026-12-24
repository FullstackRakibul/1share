// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! Host = the computer with the physical keyboard and mouse.
//!
//! The platform capture code (win.rs / mac.rs / linux.rs) feeds every input
//! event into `Host`, which decides whether it stays on this computer (`Pass`)
//! or is sent to the guest and hidden from this computer (`Block`).
//!
//! The capture callbacks only update state and push messages into a channel.
//! A writer thread per connection does the rest: it adds up mouse moves and
//! sends at most one every 4 ms (over UDP when it works), and reads the
//! clipboard when the cursor crosses over.

use crate::features::share::clipboard as clip;
use crate::core::discovery::{self as discover, Advert};
use crate::log;
use crate::platform::{self as plat, Rect};
use crate::core::proto::{self, Msg, Psk, SeqFilter, Side, UdpCrypt, UDP_FROM_GUEST, UDP_FROM_HOST};
use crate::features::share::status::{self, Phase};
use rdev::{Button, Key};
use std::io;
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Pass,
    Block,
}

/// Mouse jumps bigger than this (in one event) are stale events from before
/// the cursor was parked, not real movement.
const MAX_STEP: i32 = 400;
/// At most one Move per this interval.
const MOVE_INTERVAL: Duration = Duration::from_millis(4);
const PING_INTERVAL: Duration = Duration::from_secs(2);

struct State {
    /// Sharing is on (capture is running).
    enabled: bool,
    paused: bool,
    side: Side,
    remote: bool,
    tx: Option<Sender<Msg>>,
    session: u64,
    /// Keys/buttons pressed while local: their release must reach this computer.
    held_keys: Vec<Key>,
    held_buttons: Vec<Button>,
}

pub struct Host {
    st: Mutex<State>,
}

static HOST: Host = Host {
    st: Mutex::new(State {
        enabled: false,
        paused: false,
        side: Side::Right,
        remote: false,
        tx: None,
        session: 0,
        held_keys: Vec::new(),
        held_buttons: Vec::new(),
    }),
};

pub fn get() -> &'static Host {
    &HOST
}

// Tests use a fixed screen and never move the real cursor.
#[cfg(test)]
static TEST_SCREEN: Mutex<Option<Rect>> = Mutex::new(None);

fn screen() -> Rect {
    #[cfg(test)]
    if let Some(r) = *TEST_SCREEN.lock().unwrap() {
        return r;
    }
    plat::bounds()
}

fn park_point() -> (f64, f64) {
    #[cfg(test)]
    if let Some(r) = *TEST_SCREEN.lock().unwrap() {
        return (r.x + r.w / 2.0, r.y + r.h / 2.0);
    }
    plat::park_point()
}

fn warp(x: f64, y: f64) {
    #[cfg(test)]
    if TEST_SCREEN.lock().unwrap().is_some() {
        return;
    }
    plat::warp(x, y)
}

enum After {
    Nothing,
    /// Put the cursor in the middle of the screen (entering, and on macOS after each move).
    Park,
    Release(f64, f64),
}

fn do_after(after: After) {
    match after {
        After::Nothing => {}
        After::Park => {
            let (px, py) = park_point();
            warp(px, py);
        }
        After::Release(x, y) => warp(x, y),
    }
}

fn release_point(side: Side, y_ratio: Option<f64>) -> After {
    match y_ratio {
        None => {
            let (px, py) = park_point();
            After::Release(px, py)
        }
        Some(r) => {
            let b = screen();
            let y = (b.y + r.clamp(0.0, 1.0) * b.h).min(b.y + b.h - 1.0);
            let x = match side {
                Side::Right => b.x + b.w - 4.0,
                Side::Left => b.x + 3.0,
            };
            After::Release(x, y)
        }
    }
}

impl Host {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn at_edge(side: Side, x: f64) -> bool {
        let b = screen();
        match side {
            Side::Right => x >= b.x + b.w - 1.0,
            Side::Left => x <= b.x,
        }
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn is_remote(&self) -> bool {
        self.lock().remote
    }

    /// Linux: grab the input devices only while the guest is controlled and
    /// nothing pressed locally is still held (its release must reach this desktop).
    #[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
    pub fn wants_grab(&self) -> bool {
        let st = self.lock();
        st.enabled && st.remote && st.held_keys.is_empty() && st.held_buttons.is_empty()
    }

    /// `delta` is the raw movement if the platform reports it (macOS, Linux);
    /// otherwise it is computed from the parked cursor position (Windows).
    pub fn on_mouse(&self, x: f64, y: f64, delta: Option<(f64, f64)>) -> Action {
        let mut st = self.lock();
        if !st.enabled {
            return Action::Pass;
        }
        let after;
        if !st.remote {
            if st.tx.is_some() && !st.paused && Self::at_edge(st.side, x) {
                let b = screen();
                let ratio = ((y - b.y) / b.h).clamp(0.0, 1.0);
                st.remote = true;
                send(&st, Msg::Enter { side: st.side, y: ratio });
                after = After::Park;
            } else {
                return Action::Pass;
            }
        } else {
            let (dx, dy) = delta.unwrap_or_else(|| {
                let (px, py) = park_point();
                (x - px, y - py)
            });
            let (dx, dy) = (dx.round() as i32, dy.round() as i32);
            if (dx != 0 || dy != 0) && dx.abs() < MAX_STEP && dy.abs() < MAX_STEP {
                send(&st, Msg::Move { dx, dy });
            }
            // Windows blocks the move, so the cursor never leaves the park point.
            // macOS may still move it, so put it back.
            after = if delta.is_some() { After::Park } else { After::Nothing };
        }
        drop(st);
        do_after(after);
        Action::Block
    }

    pub fn on_key(&self, key: Key, down: bool) -> Action {
        let mut st = self.lock();
        if !st.enabled {
            return Action::Pass;
        }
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
            let after = release_point(st.side, Some(0.5));
            drop(st);
            do_after(after);
            log!("[host] emergency key: control is back on this computer");
            return Action::Block;
        }
        send(&st, if down { Msg::KeyDown(key) } else { Msg::KeyUp(key) });
        Action::Block
    }

    pub fn on_button(&self, b: Button, down: bool) -> Action {
        let mut st = self.lock();
        if !st.enabled {
            return Action::Pass;
        }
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

    /// `dx`, `dy` in 1/120 notch units (see scroll.rs).
    pub fn on_scroll(&self, dx: i32, dy: i32) -> Action {
        let st = self.lock();
        if !st.enabled || !st.remote {
            return Action::Pass;
        }
        if dx != 0 || dy != 0 {
            send(&st, Msg::Scroll { dx, dy });
        }
        Action::Block
    }

    /// Pause: no crossing over; if the guest has control, take it back.
    pub fn set_paused(&self, paused: bool) {
        let mut st = self.lock();
        st.paused = paused;
        if paused && st.remote {
            send(&st, Msg::Leave { y: 0.5 });
            st.remote = false;
            let after = release_point(st.side, Some(0.5));
            drop(st);
            do_after(after);
        }
    }

    /// Guest says the cursor came back (or the connection died: `None`).
    /// Returns true if control came back.
    fn go_local(&self, session: u64, y_ratio: Option<f64>) -> bool {
        let mut st = self.lock();
        if st.session != session || !st.remote {
            return false;
        }
        st.remote = false;
        let after = release_point(st.side, y_ratio);
        drop(st);
        do_after(after);
        true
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

// ---------------------------------------------------------------- UDP

/// The current guest's UDP channel.
struct UdpLink {
    crypt: UdpCrypt,
    guest_ip: IpAddr,
    /// Where the guest's datagrams come from (set by its first valid hello).
    peer: Mutex<Option<SocketAddr>>,
    hellos: Mutex<SeqFilter>,
    /// The guest confirmed that our datagrams arrive.
    ready: AtomicBool,
    seq: AtomicU64,
}

static CURRENT_UDP: Mutex<Option<Arc<UdpLink>>> = Mutex::new(None);

fn current_udp() -> Option<Arc<UdpLink>> {
    CURRENT_UDP.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Answers the guest's hello datagrams, so the guest knows UDP works.
fn udp_loop(sock: Arc<UdpSocket>, stop: Arc<AtomicBool>) {
    let mut buf = [0u8; 1500];
    while !stop.load(Ordering::SeqCst) {
        let Ok((n, src)) = sock.recv_from(&mut buf) else { continue }; // timeouts, ICMP resets
        let Some(link) = current_udp() else { continue };
        if src.ip() != link.guest_ip {
            continue;
        }
        let Some((seq, _)) = link.crypt.open(UDP_FROM_GUEST, &buf[..n]) else { continue };
        if !link.hellos.lock().unwrap_or_else(|e| e.into_inner()).accept(seq) {
            continue;
        }
        *link.peer.lock().unwrap_or_else(|e| e.into_inner()) = Some(src);
        let seq = link.seq.fetch_add(1, Ordering::SeqCst);
        if let Ok(d) = link.crypt.seal(UDP_FROM_HOST, seq, &Msg::Move { dx: 0, dy: 0 }) {
            let _ = sock.send_to(&d, src);
        }
    }
}

// ---------------------------------------------------------------- start / stop

pub struct HostConfig {
    pub port: u16,
    pub side: Side,
    pub password: String,
}

/// A running host. `stop()` (or dropping it) ends sharing.
pub struct Handle {
    stop: Arc<AtomicBool>,
    capture: Option<plat::Capture>,
    threads: Vec<JoinHandle<()>>,
    advert: Option<Advert>,
}

/// Start listening, announcing and capturing. Returns once everything runs.
pub fn start(cfg: HostConfig) -> io::Result<Handle> {
    let listener = TcpListener::bind(("0.0.0.0", cfg.port)).map_err(|e| {
        io::Error::new(e.kind(), format!("cannot use port {}: {e} (is 1share already running?)", cfg.port))
    })?;
    listener.set_nonblocking(true)?;
    let udp = match UdpSocket::bind(("0.0.0.0", cfg.port)) {
        Ok(s) => {
            s.set_read_timeout(Some(Duration::from_millis(300)))?;
            Some(Arc::new(s))
        }
        Err(e) => {
            log!("[host] UDP port {} unavailable ({e}); mouse moves use TCP", cfg.port);
            None
        }
    };
    let psk = proto::derive_psk(&cfg.password);

    {
        let mut st = HOST.lock();
        st.side = cfg.side;
        st.remote = false;
        st.tx = None;
        st.held_keys.clear();
        st.held_buttons.clear();
        st.enabled = true;
    }
    let capture = match plat::start_capture() {
        Ok(c) => c,
        Err(e) => {
            HOST.lock().enabled = false;
            return Err(e);
        }
    };
    let advert = match Advert::start(cfg.port, plat::OS) {
        Ok(a) => Some(a),
        Err(e) => {
            log!("[host] {e}. Guests must type this computer's address.");
            None
        }
    };

    log!("1share host is running on {} ({}).", discover::computer_name(), local_ip_hint());
    log!("  Guest screen is on the {:?} side: move the mouse past that edge to control it.", cfg.side);
    log!("  Emergency: press Scroll Lock (F14 on a Mac keyboard) to take control back.");
    status::set_phase(Phase::Waiting);

    let stop = Arc::new(AtomicBool::new(false));
    let mut threads = Vec::new();
    if let Some(sock) = udp.clone() {
        let stop = stop.clone();
        threads.push(thread::Builder::new().name("host-udp".into()).spawn(move || udp_loop(sock, stop))?);
    }
    {
        let stop = stop.clone();
        threads.push(thread::Builder::new().name("host-accept".into()).spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, peer)) => {
                        let udp = udp.clone();
                        thread::spawn(move || {
                            let _ = stream.set_nonblocking(false);
                            match session(stream, &psk, udp) {
                                Ok(()) => log!("[host] guest {peer} disconnected"),
                                Err(e) => log!("[host] guest {peer}: {e}"),
                            }
                        });
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(100)),
                    Err(e) => {
                        log!("[host] accept failed: {e}");
                        thread::sleep(Duration::from_millis(500));
                    }
                }
            }
        })?);
    }
    Ok(Handle { stop, capture: Some(capture), threads, advert })
}

impl Handle {
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        if self.stop.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(c) = self.capture.take() {
            c.stop();
        }
        let after = {
            let mut st = HOST.lock();
            st.enabled = false;
            st.tx = None; // ends the session's writer, which closes the connection
            if std::mem::replace(&mut st.remote, false) {
                release_point(st.side, None)
            } else {
                After::Nothing
            }
        };
        do_after(after);
        *CURRENT_UDP.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.advert = None;
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        log!("[host] stopped");
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// CLI: start and keep running. Only returns on a start-up error.
pub fn run(cfg: HostConfig) -> io::Result<()> {
    let _running = start(cfg)?;
    loop {
        thread::park();
    }
}

// ---------------------------------------------------------------- one connection

fn session(mut stream: TcpStream, psk: &Psk, udp: Option<Arc<UdpSocket>>) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let proto::Session { tx: mut sealer, rx: mut opener, udp_key } = proto::handshake(&mut stream, psk, true)?;
    sealer.send(&mut stream, &Msg::Hello { os: plat::OS.into(), name: discover::computer_name() })?;
    let (guest_os, guest_name) = match opener.recv(&mut stream)? {
        Msg::Hello { os, name } => (os, name),
        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "expected hello")),
    };
    let peer = stream.peer_addr()?;
    let link = Arc::new(UdpLink {
        crypt: UdpCrypt::new(&udp_key),
        guest_ip: peer.ip(),
        peer: Mutex::new(None),
        hellos: Mutex::new(SeqFilter::default()),
        ready: AtomicBool::new(false),
        seq: AtomicU64::new(0),
    });

    let host = get();
    let (tx, rx) = mpsc::channel::<Msg>();
    let (id, after) = {
        let mut st = host.lock();
        if !st.enabled {
            return Ok(());
        }
        st.session += 1;
        st.tx = Some(tx); // replacing the sender ends any older session's writer
        let after = if std::mem::replace(&mut st.remote, false) {
            release_point(st.side, None) // an older guest had control
        } else {
            After::Nothing
        };
        (st.session, after)
    };
    do_after(after);
    if udp.is_some() {
        *CURRENT_UDP.lock().unwrap_or_else(|e| e.into_inner()) = Some(link.clone());
    }
    log!("[host] guest {guest_name} ({guest_os}) connected from {peer}");
    status::set_phase(Phase::Connected(guest_name.clone()));

    let mut rstream = stream.try_clone()?;
    let reader = {
        let link = link.clone();
        let name = guest_name.clone();
        thread::spawn(move || {
            let mut asm = clip::Assembler::default();
            loop {
                match opener.recv(&mut rstream) {
                    Ok(Msg::Leave { y }) => {
                        if get().go_local(id, Some(y)) {
                            status::set_phase(Phase::Connected(name.clone()));
                        }
                    }
                    Ok(Msg::UdpReady) => {
                        if link.peer.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
                            link.ready.store(true, Ordering::SeqCst);
                            log!("[host] mouse moves go over UDP");
                        }
                    }
                    Ok(m @ (Msg::ClipBegin { .. } | Msg::ClipChunk { .. })) => clip::incoming(&mut asm, m),
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            let _ = rstream.shutdown(Shutdown::Both);
        })
    };

    let mut w = Writer {
        stream: &mut stream,
        sealer: &mut sealer,
        link: &link,
        udp: udp.as_deref(),
        pending: None,
        last_move: Instant::now(),
        last_tcp: Instant::now(),
        clip_id: 0,
        name: &guest_name,
    };
    let result = w.run(&rx);

    let still_current = {
        let mut st = host.lock();
        let cur = st.session == id;
        if cur {
            st.tx = None;
        }
        cur && st.enabled
    };
    host.go_local(id, None);
    {
        let mut cur = CURRENT_UDP.lock().unwrap_or_else(|e| e.into_inner());
        if cur.as_ref().is_some_and(|l| Arc::ptr_eq(l, &link)) {
            *cur = None;
        }
    }
    if still_current {
        status::set_phase(Phase::Waiting);
    }
    let _ = stream.shutdown(Shutdown::Both);
    let _ = reader.join();
    match result {
        Err(e) if matches!(e.kind(), io::ErrorKind::BrokenPipe | io::ErrorKind::NotConnected | io::ErrorKind::ConnectionAborted) => Ok(()),
        other => other,
    }
}

/// Sends what the capture callbacks queued: moves added up and paced,
/// the clipboard before `Enter`, a ping when idle.
struct Writer<'a> {
    stream: &'a mut TcpStream,
    sealer: &'a mut proto::Sealer,
    link: &'a UdpLink,
    udp: Option<&'a UdpSocket>,
    pending: Option<(i32, i32)>,
    last_move: Instant,
    last_tcp: Instant,
    clip_id: u32,
    name: &'a str,
}

impl Writer<'_> {
    fn tcp(&mut self, msg: &Msg) -> io::Result<()> {
        self.sealer.send(self.stream, msg)?;
        self.last_tcp = Instant::now();
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        let Some((dx, dy)) = self.pending.take() else { return Ok(()) };
        if dx == 0 && dy == 0 {
            return Ok(());
        }
        self.last_move = Instant::now();
        let msg = Msg::Move { dx, dy };
        if self.link.ready.load(Ordering::Relaxed) {
            let peer = *self.link.peer.lock().unwrap_or_else(|e| e.into_inner());
            if let (Some(sock), Some(peer)) = (self.udp, peer) {
                let seq = self.link.seq.fetch_add(1, Ordering::SeqCst);
                let d = self.link.crypt.seal(UDP_FROM_HOST, seq, &msg)?;
                if sock.send_to(&d, peer).is_ok() {
                    return Ok(());
                }
            }
        }
        self.tcp(&msg)
    }

    fn run(&mut self, rx: &Receiver<Msg>) -> io::Result<()> {
        loop {
            let now = Instant::now();
            let wait = if self.pending.is_some() {
                (self.last_move + MOVE_INTERVAL).saturating_duration_since(now)
            } else {
                (self.last_tcp + PING_INTERVAL).saturating_duration_since(now)
            };
            match rx.recv_timeout(wait) {
                Ok(Msg::Move { dx, dy }) => {
                    let p = self.pending.get_or_insert((0, 0));
                    p.0 = p.0.saturating_add(dx);
                    p.1 = p.1.saturating_add(dy);
                    if Instant::now() >= self.last_move + MOVE_INTERVAL {
                        self.flush()?;
                    }
                }
                Ok(msg) => {
                    self.flush()?; // keep the order: moves first
                    match &msg {
                        Msg::Enter { .. } => {
                            for m in clip::outgoing(&mut self.clip_id) {
                                self.tcp(&m)?;
                            }
                            status::set_phase(Phase::Controlling(self.name.to_string()));
                        }
                        Msg::Leave { .. } => status::set_phase(Phase::Connected(self.name.to_string())),
                        _ => {}
                    }
                    self.tcp(&msg)?;
                }
                Err(RecvTimeoutError::Timeout) => {
                    if self.pending.is_some() {
                        self.flush()?;
                    } else {
                        self.tcp(&Msg::Ping)?;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
        }
    }
}

/// Best guess of this computer's LAN address (no packets are sent).
pub fn local_ip_hint() -> String {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("8.8.8.8:80")?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "<this computer's IP>".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::share::guest::{Guest, Inject};

    struct Null;
    impl Inject for Null {
        fn move_to(&mut self, _: f64, _: f64) {}
        fn button(&mut self, _: Button, _: bool) {}
        fn key(&mut self, _: Key, _: bool, _: bool) {}
        fn scroll(&mut self, _: i32, _: i32) {}
    }

    #[test]
    fn full_round_trip_over_tcp() {
        *TEST_SCREEN.lock().unwrap() = Some(Rect { x: 0.0, y: 0.0, w: 1920.0, h: 1080.0 });
        {
            let mut st = HOST.lock();
            st.enabled = true;
            st.side = Side::Right;
        }
        let h = get();
        let psk: Psk = [3u8; 32];
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let _ = session(s, &psk, None);
        });

        // guest side, by hand
        let mut s = TcpStream::connect(addr).unwrap();
        let proto::Session { mut tx, mut rx, .. } = proto::handshake(&mut s, &psk, false).unwrap();
        assert!(matches!(rx.recv(&mut s).unwrap(), Msg::Hello { .. }));
        tx.send(&mut s, &Msg::Hello { os: "test".into(), name: "test".into() }).unwrap();
        while h.lock().tx.is_none() {
            thread::sleep(Duration::from_millis(5));
        }

        // Shift held locally before crossing: its release must stay local.
        assert_eq!(h.on_key(Key::ShiftLeft, true), Action::Pass);
        assert_eq!(h.on_mouse(500.0, 300.0, None), Action::Pass);
        assert_eq!(h.on_mouse(1919.0, 540.0, None), Action::Block); // right edge
        let enter = rx.recv(&mut s).unwrap();
        assert_eq!(enter, Msg::Enter { side: Side::Right, y: 0.5 });
        assert!(!h.wants_grab(), "shift is still held locally");
        assert_eq!(h.on_key(Key::ShiftLeft, false), Action::Pass);
        assert!(h.wants_grab());
        assert_eq!(h.on_key(Key::KeyA, true), Action::Block);
        // Two moves within 4 ms are combined into one.
        assert_eq!(h.on_mouse(955.0, 542.0, None), Action::Block); // park is 960,540
        assert_eq!(h.on_mouse(955.0, 543.0, None), Action::Block);
        assert_eq!(h.on_mouse(1919.0, 0.0, None), Action::Block); // stale jump: dropped
        assert_eq!(h.on_scroll(0, 30), Action::Block);

        let b = Rect { x: 0.0, y: 0.0, w: 800.0, h: 600.0 };
        let mut g = Guest::new(Null, 1.0, false, false, b);
        assert_eq!(g.handle(enter, || b), None); // guest cursor at 0,300
        assert_eq!(rx.recv(&mut s).unwrap(), Msg::KeyDown(Key::KeyA));
        let mut moves = Vec::new();
        loop {
            match rx.recv(&mut s).unwrap() {
                Msg::Move { dx, dy } => moves.push((dx, dy)),
                Msg::Scroll { dx: 0, dy: 30 } => break,
                other => panic!("unexpected {other:?}"),
            }
        }
        let total = moves.iter().fold((0, 0), |a, m| (a.0 + m.0, a.1 + m.1));
        assert_eq!(total, (-10, 5));
        assert!(moves.len() <= 2);
        let reply = g.handle(Msg::Move { dx: total.0, dy: total.1 }, || b);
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
        HOST.lock().enabled = false;
    }
}
