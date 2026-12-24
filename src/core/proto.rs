// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! Wire protocol v2: Noise handshake, encryption and framing.
//!
//! A connection starts with a 5-byte plain-text prefix (`1SHR` + protocol
//! version) from each side, so version problems give a readable error. Then a
//! Noise `NNpsk0` handshake runs: the pre-shared key comes from the password
//! (Argon2id), the session keys from fresh X25519 keys, so a recorded session
//! can't be decrypted later even if the password leaks (forward secrecy).
//!
//! After the handshake every TCP frame is `u16 BE length + Noise message`.
//! Each direction has its own counter that is used as the nonce, and the
//! receiver only accepts the next one, so replayed or reordered frames fail.
//! Messages are `postcard`-encoded `Msg` values.
//!
//! Mouse moves can also travel over UDP, sealed with a key derived from the
//! handshake hash (see `UdpCrypt`).

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key as AeadKey, Nonce};
use rdev::{Button, Key};
use serde::{Deserialize, Serialize};
use snow::StatelessTransportState;
use std::io::{self, Read, Write};
use std::sync::Arc;

pub const PROTOCOL_VERSION: u8 = 2;
pub const MAGIC: &[u8; 4] = b"1SHR";
/// The magic of protocol v1 (1share v0.1), recognized only to give a clear error.
const OLD_MAGIC: &[u8; 4] = b"KVMS";
const NOISE_PARAMS: &str = "Noise_NNpsk0_25519_ChaChaPoly_BLAKE2s";
const TAG_LEN: usize = 16;
/// Largest Noise message (and so the largest frame body).
pub const MAX_NOISE: usize = 65535;
/// Largest encoded `Msg` that fits in one frame.
pub const MAX_PLAIN: usize = MAX_NOISE - TAG_LEN;

pub const WRONG_PASSWORD: &str = "the password is different on the two computers";
pub const OLDER_PEER: &str = "the other computer runs an older 1share, update both";
pub const NEWER_PEER: &str = "the other computer runs a newer 1share, update both";

/// Where the guest screen sits, seen from the host.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// What a clipboard transfer carries.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipKind {
    /// UTF-8 text.
    Text,
    /// A PNG image of `w` x `h` pixels.
    Png { w: u32, h: u32 },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum Msg {
    /// Relative pointer movement in pixels (host -> guest).
    Move { dx: i32, dy: i32 },
    /// First message from each side: its OS and computer name.
    Hello { os: String, name: String },
    /// Host -> guest: cursor crossed over. `y` is 0..1 down the screen.
    Enter { side: Side, y: f64 },
    /// Guest -> host: cursor went back. `y` is 0..1 down the screen.
    /// Host -> guest: the emergency key was pressed.
    Leave { y: f64 },
    KeyDown(Key),
    KeyUp(Key),
    ButtonDown(Button),
    ButtonUp(Button),
    /// In 1/120 of a wheel notch (Windows WHEEL_DELTA units).
    /// dy > 0 scrolls up, dx > 0 scrolls right.
    Scroll { dx: i32, dy: i32 },
    Ping,
    /// Guest -> host: UDP datagrams arrive, send moves over UDP from now on.
    UdpReady,
    /// Start of a clipboard transfer of `total` bytes.
    ClipBegin { id: u32, kind: ClipKind, total: u32 },
    /// Part `idx` (0, 1, 2, ...) of clipboard transfer `id`.
    ClipChunk { id: u32, idx: u32, bytes: Vec<u8> },
}

pub fn encode(msg: &Msg) -> io::Result<Vec<u8>> {
    postcard::to_allocvec(msg).map_err(|e| io::Error::other(format!("encode: {e}")))
}

pub fn decode(bytes: &[u8]) -> io::Result<Msg> {
    postcard::from_bytes(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("bad message: {e}")))
}

// ---------------------------------------------------------------- password

pub type Psk = [u8; 32];

/// Argon2id of the password: slow on purpose (64 MiB, 3 passes), done once at
/// start-up. It makes guessing the password from a recorded handshake costly.
pub fn derive_psk(password: &str) -> Psk {
    use argon2::{Algorithm, Argon2, Params, Version};
    let params = Params::new(64 * 1024, 3, 1, Some(32)).expect("valid argon2 parameters");
    let mut out = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), b"1share/v2", &mut out)
        .expect("argon2 with a fixed salt cannot fail");
    out
}

// ---------------------------------------------------------------- framing

fn write_frame<W: Write>(w: &mut W, body: &[u8]) -> io::Result<()> {
    let len = u16::try_from(body.len()).map_err(|_| io::Error::other("frame too big"))?;
    let mut frame = Vec::with_capacity(2 + body.len());
    frame.extend_from_slice(&len.to_be_bytes());
    frame.extend_from_slice(body);
    w.write_all(&frame)?;
    w.flush()
}

fn read_frame<R: Read>(r: &mut R) -> io::Result<Vec<u8>> {
    let mut len = [0u8; 2];
    r.read_exact(&mut len)?;
    let mut buf = vec![0u8; u16::from_be_bytes(len) as usize];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

fn wrong_password() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, WRONG_PASSWORD)
}

fn noise_err(e: snow::Error) -> io::Error {
    io::Error::other(format!("noise: {e}"))
}

/// Check the other side's 5-byte prefix.
fn check_prefix(theirs: &[u8; 5]) -> io::Result<()> {
    let bad = |msg: &str| Err(io::Error::new(io::ErrorKind::InvalidData, msg.to_string()));
    if &theirs[..4] == OLD_MAGIC {
        return bad(OLDER_PEER);
    }
    if &theirs[..4] != MAGIC {
        return bad("the other side is not 1share (wrong address or port?)");
    }
    match theirs[4].cmp(&PROTOCOL_VERSION) {
        std::cmp::Ordering::Less => bad(OLDER_PEER),
        std::cmp::Ordering::Greater => bad(NEWER_PEER),
        std::cmp::Ordering::Equal => Ok(()),
    }
}

// ---------------------------------------------------------------- session

/// Seals outgoing messages. Owns the counter of its direction.
pub struct Sealer {
    st: Arc<StatelessTransportState>,
    ctr: u64,
}

/// Opens incoming messages. Accepts only the next counter value.
pub struct Opener {
    st: Arc<StatelessTransportState>,
    ctr: u64,
}

/// What a finished handshake gives.
pub struct Session {
    pub tx: Sealer,
    pub rx: Opener,
    /// Key for the UDP channel (HKDF of the handshake hash).
    pub udp_key: [u8; 32],
}

impl Sealer {
    pub fn send<W: Write>(&mut self, w: &mut W, msg: &Msg) -> io::Result<()> {
        let plain = encode(msg)?;
        if plain.len() > MAX_PLAIN {
            return Err(io::Error::other("message too big"));
        }
        let mut sealed = vec![0u8; plain.len() + TAG_LEN];
        let n = self.st.write_message(self.ctr, &plain, &mut sealed).map_err(noise_err)?;
        self.ctr += 1;
        write_frame(w, &sealed[..n])
    }
}

impl Opener {
    pub fn recv<R: Read>(&mut self, r: &mut R) -> io::Result<Msg> {
        let sealed = read_frame(r)?;
        if sealed.len() < TAG_LEN {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "bad frame size"));
        }
        let mut plain = vec![0u8; sealed.len()];
        let n = self.st.read_message(self.ctr, &sealed, &mut plain).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidData, "a message failed to decrypt (corrupted or replayed)")
        })?;
        self.ctr += 1;
        decode(&plain[..n])
    }
}

/// Run the handshake. The guest is the Noise initiator, the host the responder.
pub fn handshake<S: Read + Write>(s: &mut S, psk: &Psk, is_host: bool) -> io::Result<Session> {
    let mut prefix = [0u8; 5];
    prefix[..4].copy_from_slice(MAGIC);
    prefix[4] = PROTOCOL_VERSION;
    s.write_all(&prefix)?;
    s.flush()?;
    let mut theirs = [0u8; 5];
    s.read_exact(&mut theirs)?;
    check_prefix(&theirs)?;

    let params = NOISE_PARAMS.parse().map_err(noise_err)?;
    let builder = snow::Builder::new(params).psk(0, psk).map_err(noise_err)?;
    let mut hs = if is_host { builder.build_responder() } else { builder.build_initiator() }.map_err(noise_err)?;
    let mut msg = vec![0u8; MAX_NOISE];
    let mut payload = vec![0u8; MAX_NOISE];

    if is_host {
        let m = read_frame(s)?;
        if hs.read_message(&m, &mut payload).is_err() {
            // An empty frame tells the guest why we hang up.
            let _ = write_frame(s, &[]);
            return Err(wrong_password());
        }
        let n = hs.write_message(&[], &mut msg).map_err(noise_err)?;
        write_frame(s, &msg[..n])?;
    } else {
        let n = hs.write_message(&[], &mut msg).map_err(noise_err)?;
        write_frame(s, &msg[..n])?;
        let m = read_frame(s)?;
        if m.is_empty() {
            return Err(wrong_password());
        }
        hs.read_message(&m, &mut payload).map_err(|_| wrong_password())?;
    }

    let udp_key = udp_key_from(hs.get_handshake_hash());
    let st = Arc::new(hs.into_stateless_transport_mode().map_err(noise_err)?);
    Ok(Session { tx: Sealer { st: st.clone(), ctr: 0 }, rx: Opener { st, ctr: 0 }, udp_key })
}

fn udp_key_from(handshake_hash: &[u8]) -> [u8; 32] {
    let mut key = [0u8; 32];
    hkdf::Hkdf::<sha2::Sha256>::new(None, handshake_hash)
        .expand(b"1share udp", &mut key)
        .expect("32 bytes is a valid HKDF length");
    key
}

// ---------------------------------------------------------------- UDP

/// Direction byte of a datagram's nonce.
pub const UDP_FROM_HOST: u8 = 0;
pub const UDP_FROM_GUEST: u8 = 1;

/// Seals and opens datagrams: `u64 BE sequence + ChaCha20-Poly1305(Msg)`.
pub struct UdpCrypt {
    cipher: ChaCha20Poly1305,
}

fn udp_nonce(dir: u8, seq: u64) -> Nonce {
    let mut n = [0u8; 12];
    n[0] = dir;
    n[4..].copy_from_slice(&seq.to_be_bytes());
    *Nonce::from_slice(&n)
}

impl UdpCrypt {
    pub fn new(key: &[u8; 32]) -> Self {
        UdpCrypt { cipher: ChaCha20Poly1305::new(AeadKey::from_slice(key)) }
    }

    pub fn seal(&self, dir: u8, seq: u64, msg: &Msg) -> io::Result<Vec<u8>> {
        let plain = encode(msg)?;
        let sealed = self
            .cipher
            .encrypt(&udp_nonce(dir, seq), plain.as_slice())
            .map_err(|_| io::Error::other("encrypt failed"))?;
        let mut out = Vec::with_capacity(8 + sealed.len());
        out.extend_from_slice(&seq.to_be_bytes());
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    /// `None` for anything that doesn't decrypt.
    pub fn open(&self, dir: u8, datagram: &[u8]) -> Option<(u64, Msg)> {
        if datagram.len() < 8 + TAG_LEN {
            return None;
        }
        let seq = u64::from_be_bytes(datagram[..8].try_into().ok()?);
        let plain = self.cipher.decrypt(&udp_nonce(dir, seq), &datagram[8..]).ok()?;
        decode(&plain).ok().map(|m| (seq, m))
    }
}

/// Drops datagrams that are not newer than the last one accepted.
#[derive(Default)]
pub struct SeqFilter {
    last: Option<u64>,
}

impl SeqFilter {
    pub fn accept(&mut self, seq: u64) -> bool {
        if self.last.is_some_and(|l| seq <= l) {
            return false;
        }
        self.last = Some(seq);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};
    use std::thread;

    const PSK_A: Psk = [1u8; 32];
    const PSK_B: Psk = [2u8; 32];

    /// Handshake over loopback; returns (host result, guest result, guest stream).
    fn pair(host_psk: Psk, guest_psk: Psk) -> (io::Result<(Session, TcpStream)>, io::Result<(Session, TcpStream)>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let h = thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            handshake(&mut s, &host_psk, true).map(|sess| (sess, s))
        });
        let mut s = TcpStream::connect(addr).unwrap();
        let g = handshake(&mut s, &guest_psk, false).map(|sess| (sess, s));
        (h.join().unwrap(), g)
    }

    #[test]
    fn roundtrip_same_password() {
        let (h, g) = pair(PSK_A, PSK_A);
        let (mut hs, mut hst) = h.unwrap();
        let (mut gs, mut gst) = g.unwrap();
        assert_eq!(hs.udp_key, gs.udp_key);
        hs.tx.send(&mut hst, &Msg::Enter { side: Side::Right, y: 0.5 }).unwrap();
        assert_eq!(gs.rx.recv(&mut gst).unwrap(), Msg::Enter { side: Side::Right, y: 0.5 });
        gs.tx.send(&mut gst, &Msg::KeyDown(Key::KeyA)).unwrap();
        gs.tx.send(&mut gst, &Msg::Leave { y: 0.25 }).unwrap();
        assert_eq!(hs.rx.recv(&mut hst).unwrap(), Msg::KeyDown(Key::KeyA));
        assert_eq!(hs.rx.recv(&mut hst).unwrap(), Msg::Leave { y: 0.25 });
    }

    #[test]
    fn wrong_password_is_rejected() {
        let (h, g) = pair(PSK_A, PSK_B);
        for r in [h.err().unwrap(), g.err().unwrap()] {
            assert_eq!(r.kind(), io::ErrorKind::PermissionDenied);
            assert_eq!(r.to_string(), WRONG_PASSWORD);
        }
    }

    #[test]
    fn replayed_frame_is_rejected() {
        let (h, g) = pair(PSK_A, PSK_A);
        let (mut hs, _hst) = h.unwrap();
        let (mut gs, _gst) = g.unwrap();
        let mut buf = Vec::new();
        hs.tx.send(&mut buf, &Msg::Ping).unwrap();
        assert_eq!(gs.rx.recv(&mut buf.as_slice()).unwrap(), Msg::Ping);
        assert!(gs.rx.recv(&mut buf.as_slice()).is_err());
    }

    #[test]
    fn v1_peer_is_rejected() {
        // A v1 peer sends "KVMS", version 1 and a 16-byte salt.
        for is_host in [true, false] {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = l.local_addr().unwrap();
            let old = thread::spawn(move || {
                let (mut s, _) = l.accept().unwrap();
                let mut hello = b"KVMS\x01".to_vec();
                hello.extend_from_slice(&[9u8; 16]);
                let _ = s.write_all(&hello);
                let mut sink = [0u8; 5];
                let _ = s.read_exact(&mut sink);
            });
            let mut s = TcpStream::connect(addr).unwrap();
            let err = handshake(&mut s, &PSK_A, is_host).err().unwrap();
            assert_eq!(err.to_string(), OLDER_PEER);
            old.join().unwrap();
        }
        // And a 1SHR peer with version 1.
        assert_eq!(check_prefix(b"1SHR\x01").unwrap_err().to_string(), OLDER_PEER);
        assert_eq!(check_prefix(b"1SHR\x03").unwrap_err().to_string(), NEWER_PEER);
        assert!(check_prefix(b"1SHR\x02").is_ok());
    }

    #[test]
    fn every_message_round_trips() {
        let all = vec![
            Msg::Move { dx: -3, dy: 7 },
            Msg::Hello { os: "linux".into(), name: "desk".into() },
            Msg::Enter { side: Side::Left, y: 0.75 },
            Msg::Leave { y: 0.1 },
            Msg::KeyDown(Key::KeyA),
            Msg::KeyUp(Key::Unknown(300)),
            Msg::ButtonDown(Button::Left),
            Msg::ButtonUp(Button::Unknown(2)),
            Msg::Scroll { dx: -120, dy: 30 },
            Msg::Ping,
            Msg::UdpReady,
            Msg::ClipBegin { id: 4, kind: ClipKind::Png { w: 640, h: 480 }, total: 1234 },
            Msg::ClipBegin { id: 5, kind: ClipKind::Text, total: 1 },
            Msg::ClipChunk { id: 4, idx: 2, bytes: vec![1, 2, 3] },
        ];
        for m in all {
            assert_eq!(decode(&encode(&m).unwrap()).unwrap(), m);
        }
        let worst = encode(&Msg::Move { dx: i32::MIN, dy: i32::MAX }).unwrap();
        assert!(worst.len() <= 12, "Move is {} bytes", worst.len());
    }

    #[test]
    fn udp_seal_open_and_order() {
        let c = UdpCrypt::new(&[5u8; 32]);
        let d = c.seal(UDP_FROM_HOST, 9, &Msg::Move { dx: 1, dy: -1 }).unwrap();
        assert_eq!(c.open(UDP_FROM_HOST, &d), Some((9, Msg::Move { dx: 1, dy: -1 })));
        assert_eq!(c.open(UDP_FROM_GUEST, &d), None, "direction is part of the nonce");
        let mut tampered = d.clone();
        tampered[0] ^= 1;
        assert_eq!(c.open(UDP_FROM_HOST, &tampered), None, "sequence is authenticated");
        let mut f = SeqFilter::default();
        assert!(f.accept(3));
        assert!(!f.accept(3));
        assert!(!f.accept(2));
        assert!(f.accept(10));
    }

    #[test]
    fn psk_depends_on_password() {
        let a = derive_psk("correct horse");
        assert_eq!(a, derive_psk("correct horse"));
        assert_ne!(a, derive_psk("correct horsf"));
    }
}
