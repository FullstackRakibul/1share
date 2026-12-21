//! Guest = the computer being controlled. It connects to the host, receives
//! input events and replays them locally.

use crate::keymap;
use crate::plat::{self, Rect};
use crate::proto::{self, Msg, Side};
use rdev::{Button, Key};
use std::io;
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

/// What each platform must provide to replay input.
pub trait Inject {
    fn move_to(&mut self, x: f64, y: f64);
    fn button(&mut self, b: Button, down: bool);
    fn key(&mut self, k: Key, down: bool, same_os: bool);
    fn scroll(&mut self, dx: i32, dy: i32);
}

pub struct GuestConfig {
    pub host: String,
    pub port: u16,
    pub password: String,
    pub speed: f64,
    pub swap: Option<bool>,
}

/// Cursor tracking and held-key bookkeeping; independent of the OS.
pub struct Guest<I: Inject> {
    pub inj: I,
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
        Guest { inj, active: false, side: Side::Right, x: 0.0, y: 0.0, b, speed, swap, same_os, keys: vec![], buttons: vec![] }
    }

    pub fn release_all(&mut self) {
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
                self.x += dx * self.speed;
                self.y = (self.y + dy * self.speed).clamp(self.b.y, self.b.y + self.b.h - 1.0);
                let left_edge = self.b.x;
                let right_edge = self.b.x + self.b.w - 1.0;
                let gone = match self.side {
                    Side::Right => self.x < left_edge,
                    Side::Left => self.x > right_edge,
                };
                if gone {
                    self.active = false;
                    self.release_all();
                    return Some(Msg::Leave { y: (self.y - self.b.y) / self.b.h });
                }
                self.x = self.x.clamp(left_edge, right_edge);
                self.inj.move_to(self.x, self.y);
            }
            Msg::Leave { .. } => {
                // Host pressed its emergency key.
                self.active = false;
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

pub fn run(cfg: GuestConfig) -> io::Result<()> {
    let stretched = proto::stretch_password(&cfg.password);
    println!("kvmshare guest: connecting to {}:{} ...", cfg.host, cfg.port);
    loop {
        match connect(&cfg) {
            Ok(s) => match session(s, &cfg, &stretched) {
                Ok(()) => eprintln!("[guest] host closed the connection"),
                Err(e) => eprintln!("[guest] {e}"),
            },
            Err(e) => eprintln!("[guest] cannot reach host {}:{}: {e}", cfg.host, cfg.port),
        }
        thread::sleep(Duration::from_secs(3));
    }
}

fn connect(cfg: &GuestConfig) -> io::Result<TcpStream> {
    let mut last = io::Error::new(io::ErrorKind::NotFound, "address not found");
    for addr in (cfg.host.as_str(), cfg.port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, Duration::from_secs(3)) {
            Ok(s) => return Ok(s),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn session(mut stream: TcpStream, cfg: &GuestConfig, stretched: &[u8; 32]) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let (mut sealer, mut opener) = proto::handshake(&mut stream, stretched, false)?;
    let host_os = match opener.recv(&mut stream)? {
        Msg::Hello { os } => os,
        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "expected hello")),
    };
    sealer.send(&mut stream, &Msg::Hello { os: plat::OS.into() })?;

    let same_os = host_os == plat::OS;
    let swap = cfg.swap.unwrap_or(!same_os);
    println!(
        "[guest] connected to {host_os} host. Ctrl/Cmd swap: {}",
        if swap { "on" } else { "off" }
    );

    let (tx, rx) = mpsc::channel::<Msg>();
    let mut wstream = stream.try_clone()?;
    let writer = thread::spawn(move || {
        loop {
            let msg = match rx.recv_timeout(Duration::from_secs(2)) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => Msg::Ping,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            if sealer.send(&mut wstream, &msg).is_err() {
                break;
            }
        }
        let _ = wstream.shutdown(Shutdown::Both);
    });

    let mut guest = Guest::new(plat::Injector::new(), cfg.speed, swap, same_os, plat::bounds());
    let result = loop {
        match opener.recv(&mut stream) {
            Ok(msg) => {
                if let Some(reply) = guest.handle(msg, plat::bounds) {
                    let _ = tx.send(reply);
                }
            }
            Err(e) => break Err(e),
        }
    };
    guest.release_all();
    drop(tx);
    let _ = stream.shutdown(Shutdown::Both);
    let _ = writer.join();
    match result {
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(()),
        other => other,
    }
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
        g.handle(Msg::Move { dx: 30.0, dy: 900.0 }, screen);
        assert_eq!(g.inj.log.last().unwrap(), "move 30 499");
        g.handle(Msg::KeyDown(Key::ControlLeft), screen);
        assert_eq!(g.inj.log.last().unwrap(), "key MetaLeft true");
        let reply = g.handle(Msg::Move { dx: -31.0, dy: -249.0 }, screen);
        assert_eq!(reply, Some(Msg::Leave { y: 0.5 }));
        // the held (swapped) key was released on leave
        assert_eq!(g.inj.log.last().unwrap(), "key MetaLeft false");
        // moves after leaving are ignored
        let n = g.inj.log.len();
        g.handle(Msg::Move { dx: 5.0, dy: 5.0 }, screen);
        assert_eq!(g.inj.log.len(), n);
    }

    #[test]
    fn leave_on_the_left_side() {
        let mut g = Guest::new(Fake::default(), 2.0, false, true, screen());
        g.handle(Msg::Enter { side: Side::Left, y: 0.0 }, screen);
        assert_eq!(g.inj.log.last().unwrap(), "move 999 0");
        g.handle(Msg::ButtonDown(Button::Left), screen);
        assert_eq!(g.handle(Msg::Move { dx: 1.0, dy: 0.0 }, screen), Some(Msg::Leave { y: 0.0 }));
        assert_eq!(g.inj.log.last().unwrap(), "btn Left false");
    }
}
