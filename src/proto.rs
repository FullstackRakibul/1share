//! Wire protocol: handshake, encryption and framing.
//!
//! Every message after the handshake is JSON, sealed with ChaCha20-Poly1305.
//! The key comes from the shared password plus a random salt from each side,
//! so a wrong password simply fails to decrypt and the connection is dropped.

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key as AeadKey, Nonce};
use rdev::{Button, Key};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};

pub const PROTOCOL_VERSION: u8 = 1;
const MAGIC: &[u8; 4] = b"KVMS";
const MAX_FRAME: usize = 64 * 1024;

/// Where the guest screen sits, seen from the host.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum Msg {
    Hello { os: String },
    /// Host -> guest: cursor crossed over. `y` is 0..1 down the screen.
    Enter { side: Side, y: f64 },
    /// Guest -> host: cursor went back. `y` is 0..1 down the screen.
    Leave { y: f64 },
    Move { dx: f64, dy: f64 },
    KeyDown(Key),
    KeyUp(Key),
    ButtonDown(Button),
    ButtonUp(Button),
    /// Lines. dy > 0 scrolls up, dx > 0 scrolls right.
    Scroll { dx: i32, dy: i32 },
    Ping,
}

/// Slow, salted hash of the password, done once at start-up.
/// Makes offline password guessing from a recorded session expensive.
pub fn stretch_password(password: &str) -> [u8; 32] {
    let mut h: [u8; 32] = Sha256::digest(format!("kvmshare/v1/{password}").as_bytes()).into();
    for _ in 0..200_000 {
        let mut d = Sha256::new();
        d.update(h);
        d.update(password.as_bytes());
        h = d.finalize().into();
    }
    h
}

fn nonce(dir: u8, ctr: u64) -> Nonce {
    let mut n = [0u8; 12];
    n[0] = dir;
    n[4..].copy_from_slice(&ctr.to_le_bytes());
    *Nonce::from_slice(&n)
}

pub struct Sealer {
    cipher: ChaCha20Poly1305,
    dir: u8,
    ctr: u64,
}

pub struct Opener {
    cipher: ChaCha20Poly1305,
    dir: u8,
    ctr: u64,
}

impl Sealer {
    pub fn send<W: Write>(&mut self, w: &mut W, msg: &Msg) -> io::Result<()> {
        let plain = serde_json::to_vec(msg).map_err(io::Error::other)?;
        let sealed = self
            .cipher
            .encrypt(&nonce(self.dir, self.ctr), plain.as_slice())
            .map_err(|_| io::Error::other("encrypt failed"))?;
        self.ctr += 1;
        let mut frame = Vec::with_capacity(4 + sealed.len());
        frame.extend_from_slice(&(sealed.len() as u32).to_be_bytes());
        frame.extend_from_slice(&sealed);
        w.write_all(&frame)?;
        w.flush()
    }
}

impl Opener {
    pub fn recv<R: Read>(&mut self, r: &mut R) -> io::Result<Msg> {
        let mut len = [0u8; 4];
        r.read_exact(&mut len)?;
        let len = u32::from_be_bytes(len) as usize;
        if len == 0 || len > MAX_FRAME {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "bad frame size"));
        }
        let mut buf = vec![0u8; len];
        r.read_exact(&mut buf)?;
        let plain = self
            .cipher
            .decrypt(&nonce(self.dir, self.ctr), buf.as_slice())
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "could not decrypt - the password is probably different on the two computers",
                )
            })?;
        self.ctr += 1;
        serde_json::from_slice(&plain).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }
}

/// Exchange salts and derive the session cipher. Host uses direction 0, guest 1.
pub fn handshake<S: Read + Write>(
    s: &mut S,
    stretched: &[u8; 32],
    is_host: bool,
) -> io::Result<(Sealer, Opener)> {
    let mut mine = [0u8; 16];
    getrandom::getrandom(&mut mine).map_err(|e| io::Error::other(e.to_string()))?;
    let mut hello = Vec::with_capacity(21);
    hello.extend_from_slice(MAGIC);
    hello.push(PROTOCOL_VERSION);
    hello.extend_from_slice(&mine);
    s.write_all(&hello)?;
    s.flush()?;

    let mut theirs = [0u8; 21];
    s.read_exact(&mut theirs)?;
    if &theirs[..4] != MAGIC {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not a kvmshare peer"));
    }
    if theirs[4] != PROTOCOL_VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("version mismatch (peer v{}, me v{}) - use the same release on both", theirs[4], PROTOCOL_VERSION),
        ));
    }
    let their_salt = &theirs[5..];
    let (host_salt, guest_salt): (&[u8], &[u8]) = if is_host {
        (&mine, their_salt)
    } else {
        (their_salt, &mine)
    };
    let mut d = Sha256::new();
    d.update(b"kvmshare-session");
    d.update(stretched);
    d.update(host_salt);
    d.update(guest_salt);
    let key: [u8; 32] = d.finalize().into();
    let cipher = ChaCha20Poly1305::new(AeadKey::from_slice(&key));
    let (my_dir, their_dir) = if is_host { (0, 1) } else { (1, 0) };
    Ok((
        Sealer { cipher: cipher.clone(), dir: my_dir, ctr: 0 },
        Opener { cipher, dir: their_dir, ctr: 0 },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};
    use std::thread;

    fn pair(host_pw: &str, guest_pw: &str) -> (io::Result<Msg>, io::Result<Msg>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let hp = stretch_password(host_pw);
        let gp = stretch_password(guest_pw);
        let h = thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let (mut tx, mut rx) = handshake(&mut s, &hp, true).unwrap();
            tx.send(&mut s, &Msg::Enter { side: Side::Right, y: 0.5 }).unwrap();
            rx.recv(&mut s)
        });
        let mut s = TcpStream::connect(addr).unwrap();
        let (mut tx, mut rx) = handshake(&mut s, &gp, false).unwrap();
        let got = rx.recv(&mut s);
        let _ = tx.send(&mut s, &Msg::KeyDown(Key::KeyA));
        let _ = tx.send(&mut s, &Msg::Leave { y: 0.25 });
        (h.join().unwrap(), got)
    }

    #[test]
    fn roundtrip_same_password() {
        let (host_got, guest_got) = pair("hunter2", "hunter2");
        assert_eq!(guest_got.unwrap(), Msg::Enter { side: Side::Right, y: 0.5 });
        assert_eq!(host_got.unwrap(), Msg::KeyDown(Key::KeyA));
    }

    #[test]
    fn wrong_password_is_rejected() {
        let (host_got, guest_got) = pair("right", "wrong");
        assert_eq!(guest_got.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(host_got.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn replayed_frame_is_rejected() {
        let k = [7u8; 32];
        let c = ChaCha20Poly1305::new(AeadKey::from_slice(&k));
        let mut tx = Sealer { cipher: c.clone(), dir: 0, ctr: 0 };
        let mut rx = Opener { cipher: c, dir: 0, ctr: 0 };
        let mut buf = Vec::new();
        tx.send(&mut buf, &Msg::Ping).unwrap();
        let frame = buf.clone();
        assert_eq!(rx.recv(&mut frame.as_slice()).unwrap(), Msg::Ping);
        assert!(rx.recv(&mut frame.as_slice()).is_err());
    }
}
