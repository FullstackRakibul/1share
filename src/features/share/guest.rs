// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! Guest = the computer being controlled. It finds the host (mDNS or a typed
//! address), connects, receives input events and replays them locally.

use crate::features::share::clipboard as clip;
use crate::core::discovery::{self as discover, Browser, Found};
use crate::core::keymap;
use crate::log;
use crate::platform::{self as plat, Rect};
use crate::core::proto::{self, Msg, Psk, SeqFilter, Side, UdpCrypt, UDP_FROM_GUEST, UDP_FROM_HOST};
use crate::features::share::status::{self, Phase};
use rdev::{Button, Key};
use std::io;
use std::net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// What each platform must provide to replay input.
pub trait Inject {
    fn move_to(&mut self, x: f64, y: f64);
    fn button(&mut self, b: Button, down: bool);
    fn key(&mut self, k: Key, down: bool, same_os: bool);
    /// In 1/120 notch units (see scroll.rs).
    fn scroll(&mut self, dx: i32, dy: i32);
}

/// Picks one of several hosts found (CLI: asks on the terminal).
pub type Chooser = Box<dyn Fn(&[Found]) -> Option<usize> + Send>;

pub struct GuestConfig {
    /// Address or name of the host; empty or "auto" = find it on the network.
    pub host: String,
    pub port: u16,
    pub password: String,
    pub speed: f64,
    pub swap: Option<bool>,
    /// What to do when several hosts are found. `None`: wait for the user to pick one in the app.
    pub chooser: Option<Chooser>,
}

/// Pause sharing: control offered by the host is handed straight back.
static PAUSED: AtomicBool = AtomicBool::new(false);

pub fn set_paused(p: bool) {
    PAUSED.store(p, Ordering::SeqCst);
}

/// Cursor tracking and held-key bookkeeping; independent of the OS.
pub struct Guest<I: Inject> {
    pub inj: I,
    pub paused: bool,
    active: bool,
    side: Side,
    x: f64,
    y: f64,
    b: Rect,
    speed: f64,
    swap: bool,
    same_os: bool,
    keys: Vec<Key>,
    buttons: Vec<Button>,
}

impl<I: Inject> Guest<I> {
    pub fn new(inj: I, speed: f64, swap: bool, same_os: bool, b: Rect) -> Self {
        Guest {
            inj,
            paused: false,
            active: false,
            side: Side::Right,
            x: 0.0,
            y: 0.0,
            b,
            speed,
            swap,
            same_os,
            keys: vec![],
            buttons: vec![],
        }
    }

    pub fn configure(&mut self, swap: bool, same_os: bool) {
        self.swap = swap;
        self.same_os = same_os;
        self.active = false;
    }

    pub fn release_all(&mut self) {
        self.active = false;
        for k in std::mem::take(&mut self.keys) {
            self.inj.key(k, false, self.same_os);
        }
        for b in std::mem::take(&mut self.buttons) {
            self.inj.button(b, false);
        }
    }

    /// Handle one message. Returns a message to send back, if any.
    pub fn handle(&mut self, msg: Msg, bounds: impl Fn() -> Rect) -> Option<Msg> {
        match msg {
            Msg::Enter { y, .. } if self.paused => return Some(Msg::Leave { y }),
            Msg::Enter { side, y } => {
                self.b = bounds();
                self.active = true;
                self.side = side;
                // Guest is on the host's right => we enter at our left edge.
                self.x = match side {
                    Side::Right => self.b.x,
                    Side::Left => self.b.x + self.b.w - 1.0,
                };
                self.y = (self.b.y + y.clamp(0.0, 1.0) * self.b.h).min(self.b.y + self.b.h - 1.0);
                self.inj.move_to(self.x, self.y);
            }
            Msg::Move { dx, dy } if self.active => {
                self.x += dx as f64 * self.speed;
                self.y = (self.y + dy as f64 * self.speed).clamp(self.b.y, self.b.y + self.b.h - 1.0);
                let left_edge = self.b.x;
                let right_edge = self.b.x + self.b.w - 1.0;
                let gone = match self.side {
                    Side::Right => self.x < left_edge,
                    Side::Left => self.x > right_edge,
                };
                if gone {
                    self.release_all();
                    return Some(Msg::Leave { y: (self.y - self.b.y) / self.b.h });
                }
                self.x = self.x.clamp(left_edge, right_edge);
                self.inj.move_to(self.x, self.y);
            }
            Msg::Leave { .. } => {
                // Host pressed its emergency key (or paused).
                self.release_all();
            }
            Msg::KeyDown(k) | Msg::KeyUp(k) => {
                let down = matches!(msg, Msg::KeyDown(_));
                let k = if self.swap { keymap::swap_ctrl_cmd(k) } else { k };
                if down {
                    if !self.keys.contains(&k) {
                        self.keys.push(k);
                    }
                } else {
                    self.keys.retain(|x| *x != k);
                }
                self.inj.key(k, down, self.same_os);
            }
            Msg::ButtonDown(b) => {
                if !self.buttons.contains(&b) {
                    self.buttons.push(b);
                }
                self.inj.button(b, true);
            }
            Msg::ButtonUp(b) => {
                self.buttons.retain(|x| *x != b);
                self.inj.button(b, false);
            }
            Msg::Scroll { dx, dy } => self.inj.scroll(dx, dy),
            _ => {}
        }
        None
    }
}

// ---------------------------------------------------------------- start / stop

/// A running guest. `stop()` (or dropping it) ends sharing.
pub struct Handle {
    stop: Arc<AtomicBool>,
    conn: Arc<Mutex<Option<TcpStream>>>,
    thread: Option<JoinHandle<()>>,
}

impl Handle {
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(s) = self.conn.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = s.shutdown(Shutdown::Both);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
            log!("[guest] stopped");
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub fn start(cfg: GuestConfig) -> io::Result<Handle> {
    let inj = plat::Injector::new()?;
    let psk = proto::derive_psk(&cfg.password);
    let browser = match Browser::start() {
        Ok(b) => Some(b),
        Err(e) => {
            log!("[guest] {e}");
            None
        }
    };
    let stop = Arc::new(AtomicBool::new(false));
    let conn = Arc::new(Mutex::new(None));
    let thread = {
        let (stop, conn) = (stop.clone(), conn.clone());
        thread::Builder::new()
            .name("guest".into())
            .spawn(move || run_loop(cfg, psk, inj, browser, stop, conn))?
    };
    Ok(Handle { stop, conn, thread: Some(thread) })
}

/// CLI: run until the process ends. Only returns on a start-up error.
pub fn run(cfg: GuestConfig) -> io::Result<()> {
    let _running = start(cfg)?;
    loop {
        thread::park();
    }
}

fn sleep_unless_stopped(stop: &AtomicBool, d: Duration) {
    let end = Instant::now() + d;
    while !stop.load(Ordering::SeqCst) && Instant::now() < end {
        thread::sleep(Duration::from_millis(100));
    }
}

fn run_loop(
    cfg: GuestConfig,
    psk: Psk,
    inj: plat::Injector,
    browser: Option<Browser>,
    stop: Arc<AtomicBool>,
    conn: Arc<Mutex<Option<TcpStream>>>,
) {
    let mut guest = Guest::new(inj, if cfg.speed > 0.0 { cfg.speed } else { 1.0 }, false, false, plat::bounds());
    let auto = cfg.host.trim().is_empty() || cfg.host.trim().eq_ignore_ascii_case("auto");
    // After a wrong password or version, keep showing that error while retrying.
    let mut error_shown = false;
    while !stop.load(Ordering::SeqCst) {
        let Some(target) = pick(&cfg, browser.as_ref(), &stop, error_shown) else { break };
        if !error_shown {
            status::set_phase(Phase::Connecting(target.label.clone()));
        }
        log!("[guest] connecting to {} ({}:{}) ...", target.label, target.addr, target.port);
        match connect(&target) {
            Ok(s) => {
                *conn.lock().unwrap_or_else(|e| e.into_inner()) = s.try_clone().ok();
                let r = session(s, &cfg, &psk, &mut guest);
                *conn.lock().unwrap_or_else(|e| e.into_inner()) = None;
                error_shown = false;
                match r {
                    Ok(()) if stop.load(Ordering::SeqCst) => {}
                    Ok(()) => log!("[guest] the host closed the connection"),
                    Err(e) => {
                        log!("[guest] {e}");
                        let serious = matches!(e.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::InvalidData);
                        if serious {
                            status::set_phase(Phase::Error(e.to_string()));
                            error_shown = true;
                        }
                    }
                }
            }
            Err(e) => log!("[guest] cannot reach {} ({}:{}): {e}", target.label, target.addr, target.port),
        }
        if stop.load(Ordering::SeqCst) {
            break;
        }
        if let (true, Some(b)) = (auto, browser.as_ref()) {
            b.refresh(); // look again: the host may have a new address
        }
        sleep_unless_stopped(&stop, Duration::from_secs(3));
    }
}

struct Target {
    addr: String,
    port: u16,
    label: String,
}

impl Target {
    fn from_found(f: &Found) -> Target {
        Target { addr: f.address(), port: f.port, label: f.name.clone() }
    }
}

/// Decide where to connect. `None` = stopped while waiting.
fn pick(cfg: &GuestConfig, browser: Option<&Browser>, stop: &AtomicBool, quiet: bool) -> Option<Target> {
    let want = cfg.host.trim();
    if !want.is_empty() && !want.eq_ignore_ascii_case("auto") {
        // A name of a host found on the network, or else an address (which always wins).
        if let Some(f) = browser.and_then(|b| b.hosts().into_iter().find(|f| f.name.eq_ignore_ascii_case(want))) {
            return Some(Target::from_found(&f));
        }
        let (addr, port) = match want.rsplit_once(':') {
            Some((a, p)) if !a.contains(':') && p.parse::<u16>().is_ok() => (a.to_string(), p.parse().unwrap_or(cfg.port)),
            _ => (want.to_string(), cfg.port),
        };
        return Some(Target { addr, port, label: want.to_string() });
    }
    let Some(b) = browser else {
        status::set_phase(Phase::Error("network discovery is not available: type the host's address".into()));
        while !stop.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(200));
        }
        return None;
    };
    if !quiet {
        status::set_phase(Phase::Searching);
    }
    let mut asked = false;
    while !stop.load(Ordering::SeqCst) {
        let hosts = b.hosts();
        match hosts.len() {
            0 => {}
            1 => return Some(Target::from_found(&hosts[0])),
            _ => match &cfg.chooser {
                Some(choose) if !asked => {
                    asked = true;
                    if let Some(i) = choose(&hosts).filter(|i| *i < hosts.len()) {
                        return Some(Target::from_found(&hosts[i]));
                    }
                }
                Some(_) => {}
                None => {
                    if status::lock().phase != Phase::ChooseHost {
                        status::set_phase(Phase::ChooseHost);
                    }
                }
            },
        }
        thread::sleep(Duration::from_millis(200));
    }
    None
}

fn connect(t: &Target) -> io::Result<TcpStream> {
    let mut last = io::Error::new(io::ErrorKind::NotFound, "address not found");
    for addr in (t.addr.as_str(), t.port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, Duration::from_secs(3)) {
            Ok(s) => return Ok(s),
            Err(e) => last = e,
        }
    }
    Err(last)
}

enum In {
    Msg(Msg),
    Closed(io::Error),
}

fn session<I: Inject>(mut stream: TcpStream, cfg: &GuestConfig, psk: &Psk, guest: &mut Guest<I>) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let proto::Session { tx: mut sealer, rx: mut opener, udp_key } = proto::handshake(&mut stream, psk, false)?;
    let (host_os, host_name) = match opener.recv(&mut stream)? {
        Msg::Hello { os, name } => (os, name),
        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "expected hello")),
    };
    sealer.send(&mut stream, &Msg::Hello { os: plat::OS.into(), name: discover::computer_name() })?;

    let same_os = host_os == plat::OS;
    let swap = cfg.swap.unwrap_or(keymap::swap_needed(&host_os, plat::OS));
    guest.configure(swap, same_os);
    log!("[guest] connected to {host_name} ({host_os}). Ctrl/Cmd swap: {}", if swap { "on" } else { "off" });
    status::set_phase(Phase::Connected(host_name));

    // Writer: replies (Leave, UdpReady) and pings. Sends the clipboard before Leave.
    let (out_tx, out_rx) = mpsc::channel::<Msg>();
    let mut wstream = stream.try_clone()?;
    let writer = thread::spawn(move || {
        let mut clip_id = 0u32;
        loop {
            let msg = match out_rx.recv_timeout(Duration::from_secs(2)) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => Msg::Ping,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            if matches!(msg, Msg::Leave { .. }) {
                for m in clip::outgoing(&mut clip_id) {
                    if sealer.send(&mut wstream, &m).is_err() {
                        break;
                    }
                }
            }
            if sealer.send(&mut wstream, &msg).is_err() {
                break;
            }
        }
        let _ = wstream.shutdown(Shutdown::Both);
    });

    let (in_tx, in_rx) = mpsc::channel::<In>();
    let mut rstream = stream.try_clone()?;
    let reader = {
        let in_tx = in_tx.clone();
        thread::spawn(move || loop {
            match opener.recv(&mut rstream) {
                Ok(m) => {
                    if in_tx.send(In::Msg(m)).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = in_tx.send(In::Closed(e));
                    break;
                }
            }
        })
    };
    let udp_alive = Arc::new(AtomicBool::new(true));
    let udp = stream
        .peer_addr()
        .ok()
        .and_then(|host| udp_receiver(host, &udp_key, in_tx, out_tx.clone(), udp_alive.clone()));

    let mut asm = clip::Assembler::default();
    let result = loop {
        match in_rx.recv() {
            Ok(In::Msg(m @ (Msg::ClipBegin { .. } | Msg::ClipChunk { .. }))) => clip::incoming(&mut asm, m),
            Ok(In::Msg(m)) => {
                guest.paused = PAUSED.load(Ordering::SeqCst);
                if let Some(reply) = guest.handle(m, plat::bounds) {
                    let _ = out_tx.send(reply);
                }
            }
            Ok(In::Closed(e)) => break Err(e),
            Err(_) => break Ok(()),
        }
    };
    guest.release_all();
    udp_alive.store(false, Ordering::SeqCst);
    drop(out_tx);
    let _ = stream.shutdown(Shutdown::Both);
    let _ = writer.join();
    let _ = reader.join();
    if let Some(u) = udp {
        let _ = u.join();
    }
    match result {
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted
            ) =>
        {
            Ok(())
        }
        other => other,
    }
}

/// Mouse moves over UDP. Says hello to the host's UDP port (same number as
/// TCP) for up to 2 s; once the host's answer arrives, tells the host to send
/// moves over UDP. Without an answer, moves stay on TCP.
fn udp_receiver(
    host: SocketAddr,
    key: &[u8; 32],
    in_tx: Sender<In>,
    out_tx: Sender<Msg>,
    alive: Arc<AtomicBool>,
) -> Option<JoinHandle<()>> {
    let sock = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    sock.connect(host).ok()?;
    sock.set_read_timeout(Some(Duration::from_millis(200))).ok()?;
    let crypt = UdpCrypt::new(key);
    thread::Builder::new()
        .name("guest-udp".into())
        .spawn(move || {
            let start = Instant::now();
            let mut hello_seq = 0u64;
            let mut last_hello: Option<Instant> = None;
            let mut ready = false;
            let mut filter = SeqFilter::default();
            let mut buf = [0u8; 1500];
            while alive.load(Ordering::SeqCst) {
                if !ready {
                    if start.elapsed() > Duration::from_secs(2) {
                        log!("[guest] no UDP from the host: mouse moves stay on TCP");
                        return;
                    }
                    if last_hello.is_none_or(|t| t.elapsed() >= Duration::from_millis(250)) {
                        if let Ok(d) = crypt.seal(UDP_FROM_GUEST, hello_seq, &Msg::Ping) {
                            let _ = sock.send(&d);
                        }
                        hello_seq += 1;
                        last_hello = Some(Instant::now());
                    }
                }
                let Ok(n) = sock.recv(&mut buf) else { continue };
                let Some((seq, msg)) = crypt.open(UDP_FROM_HOST, &buf[..n]) else { continue };
                if !filter.accept(seq) {
                    continue;
                }
                if !ready {
                    ready = true;
                    let _ = out_tx.send(Msg::UdpReady);
                }
                if let Msg::Move { dx, dy } = msg {
                    if (dx != 0 || dy != 0) && in_tx.send(In::Msg(msg)).is_err() {
                        return;
                    }
                }
            }
        })
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        log: Vec<String>,
    }
    impl Inject for Fake {
        fn move_to(&mut self, x: f64, y: f64) {
            self.log.push(format!("move {x} {y}"));
        }
        fn button(&mut self, b: Button, down: bool) {
            self.log.push(format!("btn {b:?} {down}"));
        }
        fn key(&mut self, k: Key, down: bool, _: bool) {
            self.log.push(format!("key {k:?} {down}"));
        }
        fn scroll(&mut self, dx: i32, dy: i32) {
            self.log.push(format!("scroll {dx} {dy}"));
        }
    }

    fn screen() -> Rect {
        Rect { x: 0.0, y: 0.0, w: 1000.0, h: 500.0 }
    }

    #[test]
    fn enter_move_and_leave_on_the_right() {
        let mut g = Guest::new(Fake::default(), 1.0, true, false, screen());
        assert_eq!(g.handle(Msg::Enter { side: Side::Right, y: 0.5 }, screen), None);
        assert_eq!(g.inj.log.last().unwrap(), "move 0 250");
        g.handle(Msg::Move { dx: 30, dy: 900 }, screen);
        assert_eq!(g.inj.log.last().unwrap(), "move 30 499");
        g.handle(Msg::KeyDown(Key::ControlLeft), screen);
        assert_eq!(g.inj.log.last().unwrap(), "key MetaLeft true");
        g.handle(Msg::Scroll { dx: 0, dy: 15 }, screen);
        assert_eq!(g.inj.log.last().unwrap(), "scroll 0 15");
        let reply = g.handle(Msg::Move { dx: -31, dy: -249 }, screen);
        assert_eq!(reply, Some(Msg::Leave { y: 0.5 }));
        // the held (swapped) key was released on leave
        assert_eq!(g.inj.log.last().unwrap(), "key MetaLeft false");
        // moves after leaving are ignored
        let n = g.inj.log.len();
        g.handle(Msg::Move { dx: 5, dy: 5 }, screen);
        assert_eq!(g.inj.log.len(), n);
    }

    #[test]
    fn leave_on_the_left_side() {
        let mut g = Guest::new(Fake::default(), 2.0, false, true, screen());
        g.handle(Msg::Enter { side: Side::Left, y: 0.0 }, screen);
        assert_eq!(g.inj.log.last().unwrap(), "move 999 0");
        g.handle(Msg::ButtonDown(Button::Left), screen);
        assert_eq!(g.handle(Msg::Move { dx: 1, dy: 0 }, screen), Some(Msg::Leave { y: 0.0 }));
        assert_eq!(g.inj.log.last().unwrap(), "btn Left false");
    }

    #[test]
    fn paused_guest_hands_control_back() {
        let mut g = Guest::new(Fake::default(), 1.0, false, true, screen());
        g.paused = true;
        assert_eq!(g.handle(Msg::Enter { side: Side::Right, y: 0.3 }, screen), Some(Msg::Leave { y: 0.3 }));
        assert!(g.inj.log.is_empty());
    }
}
