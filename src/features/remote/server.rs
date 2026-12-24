// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! The helper's server on port 24810: one-time links, the link page, Assist
//! downloads, Assist's WebSocket, and the session log.
//!
//! Plain blocking std::net, one thread per connection, like the rest of 1share.
//! WebSockets use tungstenite on the raw `TcpStream` (short read timeouts let one
//! thread read frames and send input). Pages and downloads are answered directly:
//! `httparse` reads the request head, GET only, `Connection: close`.
//!
//! The helper's own controls (create link, sessions, viewer) live in the 1share
//! window, not on this server: nothing here is for the helper's browser.
//!
//! PREVIEW: NOT encrypted (phase 1c). Test on your own computers only.

use super::session::{self, Ended, Mode, Session};
use super::{assist_file_name, PORT};
use crate::log;
use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const LINK_LIFETIME: Duration = Duration::from_secs(10 * 60);
/// Wrong or expired links from one address...
pub const MAX_FAILURES: u32 = 5;
/// ...block it for a minute.
pub const BLOCK_FOR: Duration = Duration::from_secs(60);
/// 8 characters, no look-alikes (0/O, 1/I), shown as XXXX-XXXX.
const TOKEN_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
/// Longest request head accepted.
const MAX_HEAD: usize = 8 * 1024;
/// Time to send the request head.
const HEAD_TIMEOUT: Duration = Duration::from_secs(10);
/// Read timeout during a session: the longest input waits before going out.
const POLL: Duration = Duration::from_millis(10);

// ---------------------------------------------------------------- tokens and links

pub fn new_token() -> String {
    let mut bytes = [0u8; 8];
    getrandom::getrandom(&mut bytes).expect("system random number generator");
    // 256 is a multiple of the 32 letters, so `% 32` keeps every letter equally likely.
    let s: String = bytes.iter().map(|b| TOKEN_ALPHABET[*b as usize % TOKEN_ALPHABET.len()] as char).collect();
    format!("{}-{}", &s[..4], &s[4..])
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Refused {
    /// Wrong, expired or already used (410).
    Gone,
    /// Too many wrong links from this address (429).
    TooMany,
}

impl Refused {
    fn status(self) -> u16 {
        match self {
            Refused::Gone => 410,
            Refused::TooMany => 429,
        }
    }
}

/// What the Remote tab shows about the link it made.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LinkState {
    Waiting(Duration),
    Used,
    Expired,
}

/// One-time links and the per-address limit on wrong ones.
#[derive(Default)]
pub struct Gate {
    links: HashMap<String, Instant>,
    used: HashSet<String>,
    failures: HashMap<IpAddr, (u32, Instant)>,
}

impl Gate {
    pub fn add(&mut self, token: &str, now: Instant) {
        self.links.insert(token.to_string(), now);
    }

    /// Checks a token, counting wrong ones per address: after MAX_FAILURES the address
    /// is refused for BLOCK_FOR from its first wrong one, even with a good token.
    pub fn check(&mut self, ip: IpAddr, token: &str, now: Instant) -> Result<(), Refused> {
        self.failures.retain(|_, (_, since)| now.duration_since(*since) < BLOCK_FOR);
        if self.failures.get(&ip).is_some_and(|(n, _)| *n >= MAX_FAILURES) {
            return Err(Refused::TooMany);
        }
        self.links.retain(|_, created| now.duration_since(*created) < LINK_LIFETIME);
        if self.links.contains_key(token) {
            return Ok(());
        }
        let e = self.failures.entry(ip).or_insert((0, now));
        e.0 += 1;
        if e.0 == MAX_FAILURES {
            log!("[remote] {ip}: {MAX_FAILURES} wrong links, refused for {} s", BLOCK_FOR.as_secs());
        }
        Err(Refused::Gone)
    }

    /// Checks a token and uses it up: a link works for one Assist only.
    pub fn take(&mut self, ip: IpAddr, token: &str, now: Instant) -> Result<(), Refused> {
        self.check(ip, token, now)?;
        self.links.remove(token);
        self.used.insert(token.to_string());
        Ok(())
    }

    pub fn state(&self, token: &str, now: Instant) -> LinkState {
        if self.used.contains(token) {
            return LinkState::Used;
        }
        match self.links.get(token) {
            Some(created) => match LINK_LIFETIME.checked_sub(now.duration_since(*created)) {
                Some(left) if !left.is_zero() => LinkState::Waiting(left),
                _ => LinkState::Expired,
            },
            None => LinkState::Expired,
        }
    }
}

// ---------------------------------------------------------------- small helpers

/// This computer's main network address (the one with the default route).
pub fn lan_ip() -> String {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("8.8.8.8:80")?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "127.0.0.1".into())
}

/// `--address`: an IPv4 address or a host name (letters, digits, dots, dashes).
pub fn valid_address(a: &str) -> bool {
    !a.is_empty() && a.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// "2026-12-23 14:02:11 UTC" without a date crate.
fn utc_now() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // Civil date from days since 1970-01-01 (H. Hinnant's algorithm).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC", rem / 3600, rem % 3600 / 60, rem % 60)
}

fn home() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_default()
}

fn os_from_agent(ua: &str) -> &'static str {
    if ua.contains("Windows") {
        "windows"
    } else if ua.contains("Mac OS X") || ua.contains("Macintosh") {
        "macos"
    } else {
        "linux"
    }
}

/// `%XX` and `+` decoding for query values.
fn url_decode(s: &str) -> String {
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => match (hex(b[i + 1]), hex(b[i + 2])) {
                (Some(h), Some(l)) => {
                    out.push(h * 16 + l);
                    i += 3;
                    continue;
                }
                _ => out.push(b'%'),
            },
            b'+' => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn query_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        (k == key).then(|| url_decode(v))
    })
}

// ---------------------------------------------------------------- HTTP

/// The request head of one connection.
struct Head {
    method: String,
    path: String,
    query: String,
    user_agent: String,
    /// Everything read from the socket so far (the head and anything after it).
    raw: Vec<u8>,
}

fn read_head(stream: &mut TcpStream) -> io::Result<Head> {
    let mut raw = Vec::with_capacity(1024);
    let mut buf = [0u8; 1024];
    loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        raw.extend_from_slice(&buf[..n]);
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut req = httparse::Request::new(&mut headers);
        match req.parse(&raw) {
            Ok(httparse::Status::Complete(_)) => {
                let target = req.path.unwrap_or("/");
                let (path, query) = target.split_once('?').unwrap_or((target, ""));
                let ua = req
                    .headers
                    .iter()
                    .find(|h| h.name.eq_ignore_ascii_case("user-agent"))
                    .map(|h| String::from_utf8_lossy(h.value).into_owned())
                    .unwrap_or_default();
                return Ok(Head {
                    method: req.method.unwrap_or("").to_string(),
                    path: path.to_string(),
                    query: query.to_string(),
                    user_agent: ua,
                    raw,
                });
            }
            Ok(httparse::Status::Partial) if raw.len() < MAX_HEAD => {}
            _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "bad request head")),
        }
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        410 => "Gone",
        429 => "Too Many Requests",
        _ => "Error",
    }
}

fn respond(stream: &mut TcpStream, status: u16, content_type: &str, extra: &[(&str, String)], body: &[u8]) {
    let mut head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n",
        reason(status),
        body.len()
    );
    for (k, v) in extra {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(body)).and_then(|_| stream.flush());
    let _ = stream.shutdown(std::net::Shutdown::Write);
}

fn html(stream: &mut TcpStream, status: u16, body: &str) {
    respond(stream, status, "text/html; charset=utf-8", &[], body.as_bytes());
}

fn link_refused(stream: &mut TcpStream, r: Refused) {
    let body = match r {
        Refused::TooMany => "<h1>Too many wrong links.</h1><p>Wait a minute, then open the link again.</p>",
        Refused::Gone => "<h1>This link has expired or was already used.</h1><p>Ask for a new link.</p>",
    };
    html(stream, r.status(), body);
}

/// The socket with the bytes already read in front, for tungstenite's handshake.
struct Replay {
    pending: io::Cursor<Vec<u8>>,
    stream: TcpStream,
}

impl Read for Replay {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if (self.pending.position() as usize) < self.pending.get_ref().len() {
            return self.pending.read(buf);
        }
        self.stream.read(buf)
    }
}

impl Write for Replay {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

// ---------------------------------------------------------------- the server

/// A link the helper made.
#[derive(Debug, Clone)]
pub struct Link {
    pub token: String,
    pub url: String,
}

struct Inner {
    gate: Mutex<Gate>,
    sessions: Mutex<Vec<Arc<Session>>>,
    /// Put into links and Assist file names.
    address: String,
    port: u16,
    /// `assist/` next to 1share: the Assist builds handed out.
    assist_dir: PathBuf,
    /// The folder 1share runs from (a `cargo build` puts 1share-assist there).
    exe_dir: PathBuf,
    log_path: PathBuf,
}

impl Inner {
    fn gate(&self) -> MutexGuard<'_, Gate> {
        self.gate.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn sessions(&self) -> MutexGuard<'_, Vec<Arc<Session>>> {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The session log: in the app's log panel and in sessions.log.
    fn log_session(&self, line: &str) {
        log!("{line}");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&self.log_path) {
            let _ = writeln!(f, "{} {line}", utc_now());
        }
    }
}

#[derive(Clone)]
pub struct Server {
    inner: Arc<Inner>,
}

impl Server {
    /// Listen on port 24810 of every network interface. `address` overrides the
    /// address put into links (Tailscale, a second network card).
    pub fn start(address: Option<String>) -> io::Result<Server> {
        let listener = TcpListener::bind(("0.0.0.0", PORT))
            .map_err(|e| io::Error::new(e.kind(), format!("port {PORT} is busy or blocked: {e}")))?;
        let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_default();
        let log_path = home().join(".1share-sessions.log");
        Ok(Self::serve(listener, address.unwrap_or_else(lan_ip), exe_dir, log_path))
    }

    fn serve(listener: TcpListener, address: String, exe_dir: PathBuf, log_path: PathBuf) -> Server {
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(PORT);
        let inner = Arc::new(Inner {
            gate: Mutex::new(Gate::default()),
            sessions: Mutex::new(Vec::new()),
            address,
            port,
            assist_dir: exe_dir.join("assist"),
            exe_dir,
            log_path,
        });
        log!("[remote] listening on port {port}; links use http://{}:{port}", inner.address);
        log!("[remote] Assist files: {} ; session log: {}", inner.assist_dir.display(), inner.log_path.display());
        let i2 = inner.clone();
        thread::Builder::new()
            .name("remote-accept".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let inner = i2.clone();
                    let _ = thread::Builder::new().name("remote-conn".into()).spawn(move || handle(&inner, stream));
                }
            })
            .expect("start remote server thread");
        Server { inner }
    }

    pub fn address(&self) -> &str {
        &self.inner.address
    }

    pub fn port(&self) -> u16 {
        self.inner.port
    }

    pub fn create_link(&self) -> Link {
        let token = new_token();
        self.inner.gate().add(&token, Instant::now());
        let url = format!("http://{}:{}/j/{token}", self.inner.address, self.inner.port);
        Link { token, url }
    }

    pub fn link_state(&self, token: &str) -> LinkState {
        self.inner.gate().state(token, Instant::now())
    }

    /// Connected sessions, oldest first.
    pub fn sessions(&self) -> Vec<Arc<Session>> {
        self.inner.sessions().clone()
    }
}

fn handle(inner: &Inner, mut stream: TcpStream) {
    let Ok(peer) = stream.peer_addr().map(|a: SocketAddr| a.ip()) else { return };
    let _ = stream.set_read_timeout(Some(HEAD_TIMEOUT));
    let _ = stream.set_nodelay(true);
    let head = match read_head(&mut stream) {
        Ok(h) => h,
        Err(_) => return html(&mut stream, 400, "<h1>Bad request</h1>"),
    };
    if head.method != "GET" {
        return html(&mut stream, 405, "<h1>Method not allowed</h1>");
    }
    let parts: Vec<&str> = head.path.trim_start_matches('/').split('/').collect();
    match parts.as_slice() {
        ["j", token] => join_page(inner, &mut stream, peer, token, &head.user_agent),
        ["d", token, os] => download(inner, &mut stream, peer, token, os),
        ["ws", "agent"] => agent(inner, stream, peer, head),
        _ => html(&mut stream, 404, "<h1>Not found</h1>"),
    }
}

fn join_page(inner: &Inner, stream: &mut TcpStream, peer: IpAddr, token: &str, ua: &str) {
    if let Err(r) = inner.gate().check(peer, token, Instant::now()) {
        return link_refused(stream, r);
    }
    // The token is a known, valid one here, so it is safe to put into the page.
    let os = os_from_agent(ua);
    let page = include_str!("web/join.html")
        .replace("{{TOKEN}}", token)
        .replace("{{OS}}", os)
        .replace("{{FILE}}", &assist_file_name(&inner.address, inner.port, token, os));
    html(stream, 200, &page);
}

/// The Assist build for an OS: `assist/<name>` next to 1share, else (for this
/// computer's own OS) the 1share-assist that a `cargo build` puts beside 1share.
fn assist_build(inner: &Inner, os: &str) -> Option<(PathBuf, Vec<u8>)> {
    let name = match os {
        "windows" => "1share-assist.exe",
        "macos" => "1share-assist-macos",
        _ => "1share-assist-linux",
    };
    let mut candidates = vec![inner.assist_dir.join(name)];
    if os == std::env::consts::OS {
        candidates.push(inner.exe_dir.join(if cfg!(windows) { "1share-assist.exe" } else { "1share-assist" }));
    }
    candidates.into_iter().find_map(|p| std::fs::read(&p).ok().map(|b| (p, b)))
}

fn download(inner: &Inner, stream: &mut TcpStream, peer: IpAddr, token: &str, os: &str) {
    if let Err(r) = inner.gate().check(peer, token, Instant::now()) {
        return link_refused(stream, r);
    }
    let os = match os {
        "windows" | "macos" => os,
        _ => "linux",
    };
    let Some((_, bytes)) = assist_build(inner, os) else {
        let msg = format!("<h1>1share Assist for {os} is not available.</h1><p>Ask IT to put it in the assist folder next to 1share.</p>");
        log!("[remote] no Assist build for {os} in {}", inner.assist_dir.display());
        return html(stream, 404, &msg);
    };
    let name = assist_file_name(&inner.address, inner.port, token, os);
    respond(
        stream,
        200,
        "application/octet-stream",
        &[("Content-Disposition", format!("attachment; filename=\"{name}\""))],
        &bytes,
    );
}

fn agent(inner: &Inner, mut stream: TcpStream, peer: IpAddr, head: Head) {
    let q = |k| query_param(&head.query, k).unwrap_or_default();
    let token = q("token");
    // A token works once: it is used up here.
    if let Err(r) = inner.gate().take(peer, &token, Instant::now()) {
        let body = if r == Refused::TooMany { "too many wrong links" } else { "link expired or already used" };
        return respond(&mut stream, r.status(), "text/plain", &[], body.as_bytes());
    }
    let replay = Replay { pending: io::Cursor::new(head.raw), stream };
    let mut ws = match tungstenite::accept(replay) {
        Ok(ws) => ws,
        Err(e) => return log!("[remote] Assist from {peer}: WebSocket handshake failed: {e}"),
    };
    let _ = ws.get_mut().stream.set_read_timeout(Some(POLL));

    let mode = if q("mode") == "control" { Mode::Control } else { Mode::View };
    let name: String = q("name").chars().filter(|c| !c.is_control()).take(64).collect();
    let os: String = q("os").chars().filter(|c| c.is_ascii_alphanumeric()).take(16).collect();
    let sid = token.replace('-', "").to_lowercase();
    let sess = Arc::new(Session::new(sid.clone(), name.clone(), os.clone(), mode, peer));
    inner.sessions().push(sess.clone());
    let mode_word = if mode == Mode::Control { "control" } else { "view" };
    inner.log_session(&format!("[session {sid}] started: {name} ({os}, {peer}), {mode_word}"));

    let how = sess.run(&mut ws, &session::repaint);

    inner.sessions().retain(|s| !Arc::ptr_eq(s, &sess));
    let by = match how {
        Ended::ByHelper => "helper clicked End",
        Ended::ByAssist => "Assist closed or disconnected",
    };
    inner.log_session(&format!("[session {sid}] ended after {} s ({by}): {name}", sess.started.elapsed().as_secs()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    const A: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 30));
    const B: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 31));

    #[test]
    fn tokens_look_right() {
        let mut seen = HashSet::new();
        for _ in 0..200 {
            let t = new_token();
            assert_eq!(t.len(), 9);
            assert_eq!(t.as_bytes()[4], b'-');
            assert!(t.bytes().filter(|&b| b != b'-').all(|b| TOKEN_ALPHABET.contains(&b)), "{t}");
            assert!(!t.contains(['0', 'O', '1', 'I']));
            seen.insert(t);
        }
        assert!(seen.len() > 195, "tokens repeat too often");
    }

    #[test]
    fn links_expire_after_ten_minutes() {
        let mut g = Gate::default();
        let t0 = Instant::now();
        g.add("AAAA-BBBB", t0);
        assert_eq!(g.check(A, "AAAA-BBBB", t0 + LINK_LIFETIME - Duration::from_secs(1)), Ok(()));
        assert!(matches!(g.state("AAAA-BBBB", t0 + Duration::from_secs(60)), LinkState::Waiting(d) if d == LINK_LIFETIME - Duration::from_secs(60)));
        assert_eq!(g.check(A, "AAAA-BBBB", t0 + LINK_LIFETIME), Err(Refused::Gone));
        assert_eq!(g.state("AAAA-BBBB", t0 + LINK_LIFETIME), LinkState::Expired);
    }

    #[test]
    fn a_link_works_for_one_assist() {
        let mut g = Gate::default();
        let t0 = Instant::now();
        g.add("AAAA-BBBB", t0);
        // The page and the download can be opened again; the connection uses it up.
        assert_eq!(g.check(A, "AAAA-BBBB", t0), Ok(()));
        assert_eq!(g.check(A, "AAAA-BBBB", t0), Ok(()));
        assert_eq!(g.take(A, "AAAA-BBBB", t0), Ok(()));
        assert_eq!(g.state("AAAA-BBBB", t0), LinkState::Used);
        assert_eq!(g.take(B, "AAAA-BBBB", t0), Err(Refused::Gone));
        assert_eq!(g.check(A, "AAAA-BBBB", t0), Err(Refused::Gone));
    }

    #[test]
    fn five_wrong_links_block_that_address_for_a_minute() {
        let mut g = Gate::default();
        let t0 = Instant::now();
        g.add("GOOD-LINK", t0);
        for i in 0..MAX_FAILURES {
            assert_eq!(g.check(A, &format!("WRNG-{i:04}"), t0), Err(Refused::Gone));
        }
        // Blocked even with a good link; another address is not.
        assert_eq!(g.check(A, "GOOD-LINK", t0 + Duration::from_secs(1)), Err(Refused::TooMany));
        assert_eq!(g.check(B, "GOOD-LINK", t0 + Duration::from_secs(1)), Ok(()));
        // A minute after the first wrong one, the address is let in again.
        assert_eq!(g.check(A, "GOOD-LINK", t0 + BLOCK_FOR), Ok(()));
    }

    #[test]
    fn query_values_are_decoded() {
        let q = "token=K7Q2-9PXM&name=Sam%27s%20PC%20%26%20co&os=windows&mode=view&x=B%C3%BCro+1";
        assert_eq!(query_param(q, "name").as_deref(), Some("Sam's PC & co"));
        assert_eq!(query_param(q, "x").as_deref(), Some("Büro 1"));
        assert_eq!(query_param(q, "mode").as_deref(), Some("view"));
        assert_eq!(query_param(q, "nope"), None);
        assert_eq!(url_decode("100%"), "100%");
        assert_eq!(url_decode("%zz"), "%zz");
    }

    #[test]
    fn addresses_are_checked() {
        assert!(valid_address("100.64.0.7"));
        assert!(valid_address("my-pc.tailnet.ts.net"));
        assert!(!valid_address(""));
        assert!(!valid_address("1.2.3.4/evil"));
        assert!(!valid_address("a b"));
    }

    // ------------------------------------------------ over the network

    fn test_server() -> (Server, String, PathBuf) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let dir = std::env::temp_dir().join(format!("1share-remote-test-{}", new_token()));
        std::fs::create_dir_all(dir.join("assist")).unwrap();
        std::fs::write(dir.join("assist").join("1share-assist.exe"), b"MZ fake assist").unwrap();
        let s = Server::serve(l, "127.0.0.1".into(), dir.clone(), dir.join("sessions.log"));
        let base = format!("127.0.0.1:{}", s.port());
        (s, base, dir)
    }

    /// GET over a fresh connection; returns (status, headers + body as text).
    fn get(base: &str, path: &str, ua: &str) -> (u16, String) {
        let mut s = TcpStream::connect(base).unwrap();
        write!(s, "GET {path} HTTP/1.1\r\nHost: {base}\r\nUser-Agent: {ua}\r\n\r\n").unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        let status = out.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        (status, out)
    }

    #[test]
    fn link_page_download_and_one_assist() {
        let (srv, base, dir) = test_server();
        let link = srv.create_link();
        assert!(link.url.ends_with(&format!("/j/{}", link.token)));
        let path = format!("/j/{}", link.token);

        let (code, page) = get(&base, &path, "Mozilla/5.0 (Windows NT 10.0; Win64; x64)");
        assert_eq!(code, 200);
        assert!(page.contains(&format!("1share-assist_127.0.0.1-{}_{}.exe", srv.port(), link.token)));
        let (_, mac) = get(&base, &path, "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0)");
        assert!(mac.contains("const os='macos'"));

        let (code, file) = get(&base, &format!("/d/{}/windows", link.token), "x");
        assert_eq!(code, 200);
        assert!(file.contains(&format!("filename=\"1share-assist_127.0.0.1-{}_{}.exe\"", srv.port(), link.token)));
        assert!(file.ends_with("MZ fake assist"));

        // Assist connects: the session appears, with the computer's address.
        let url = format!("ws://{base}/ws/agent?token={}&name=Sam%27s%20PC&os=windows&mode=view", link.token);
        let (mut assist, _) = tungstenite::connect(&url).unwrap();
        let t = Instant::now();
        while srv.sessions().is_empty() && t.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(5));
        }
        let s = srv.sessions().pop().expect("session listed");
        assert_eq!((s.name.as_str(), s.os.as_str(), s.mode, s.peer), ("Sam's PC", "windows", Mode::View, IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert_eq!(srv.link_state(&link.token), LinkState::Used);

        // The link is used up: the page, a second Assist and the download are refused.
        assert_eq!(get(&base, &path, "x").0, 410);
        assert!(tungstenite::connect(&url).is_err());

        // End closes Assist and is written to the session log.
        s.end();
        assert!(matches!(assist.read().unwrap(), tungstenite::Message::Close(_)));
        let _ = assist.flush();
        let t = Instant::now();
        while !srv.sessions().is_empty() && t.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(srv.sessions().is_empty());
        let log = std::fs::read_to_string(dir.join("sessions.log")).unwrap();
        assert!(log.contains("started: Sam's PC (windows, 127.0.0.1), view"), "{log}");
        assert!(log.contains("(helper clicked End): Sam's PC"), "{log}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The whole flow with the real 1share-assist from `cargo build` and the real screen:
    /// link -> page -> download (saved under its served name) -> Assist in View only
    /// -> frames -> End -> Assist exits -> sessions.log. Run it on a desktop with
    /// `cargo build && cargo test live_session -- --ignored`.
    #[test]
    #[ignore = "needs a desktop and a built 1share-assist"]
    fn live_session_with_real_assist() {
        let exe = std::env::current_exe().unwrap();
        let file = if cfg!(windows) { "1share-assist.exe" } else { "1share-assist" };
        // The test binary sits somewhere below target/<profile>/, next to which cargo puts Assist.
        let built = exe.ancestors().map(|d| d.join(file)).find(|p| p.exists());
        let built = built.unwrap_or_else(|| panic!("build 1share-assist first (searched above {})", exe.display()));
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let dir = std::env::temp_dir().join(format!("1share-live-{}", new_token()));
        std::fs::create_dir_all(&dir).unwrap();
        // Serve the built Assist the way the app does: from the folder 1share runs in.
        std::fs::copy(&built, dir.join(built.file_name().unwrap())).unwrap();
        let srv = Server::serve(l, "127.0.0.1".into(), dir.clone(), dir.join("sessions.log"));
        let base = format!("127.0.0.1:{}", srv.port());
        let link = srv.create_link();
        let os = std::env::consts::OS;

        assert_eq!(get(&base, &format!("/j/{}", link.token), "Mozilla/5.0 (Windows NT 10.0)").0, 200);
        let mut s = TcpStream::connect(&base).unwrap();
        write!(s, "GET /d/{}/{os} HTTP/1.1\r\nHost: {base}\r\n\r\n", link.token).unwrap();
        let mut resp = Vec::new();
        s.read_to_end(&mut resp).unwrap();
        let split = resp.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&resp[..split]).to_string();
        let name = head.split("filename=\"").nth(1).unwrap().split('"').next().unwrap().to_string();
        let saved = dir.join("Downloads");
        std::fs::create_dir_all(&saved).unwrap();
        let saved = saved.join(&name);
        std::fs::write(&saved, &resp[split + 4..]).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&saved, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        let mut child = std::process::Command::new(&saved).env("ONESHARE_ASSIST_TEST_ALLOW", "view").spawn().unwrap();
        let t = Instant::now();
        let sess = loop {
            if let Some(s) = srv.sessions().pop() {
                if s.frame().0 > 0 {
                    break s;
                }
            }
            assert!(t.elapsed() < Duration::from_secs(20), "no session with a frame");
            thread::sleep(Duration::from_millis(50));
        };
        let (_, f) = sess.frame();
        let f = f.unwrap();
        assert!(f.width > 100 && f.height > 100, "frame {}x{}", f.width, f.height);
        assert_eq!(sess.mode, Mode::View);

        sess.end();
        let t = Instant::now();
        let status = loop {
            if let Some(st) = child.try_wait().unwrap() {
                break st;
            }
            assert!(t.elapsed() < Duration::from_secs(10), "Assist did not exit after End");
            thread::sleep(Duration::from_millis(50));
        };
        assert!(status.success());
        let log = std::fs::read_to_string(dir.join("sessions.log")).unwrap();
        assert!(log.contains(", view") && log.contains("(helper clicked End)"), "{log}");
        println!("frame {}x{}, Assist exited with {status}\n{log}", f.width, f.height);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn unknown_paths_and_old_helper_pages_are_not_served() {
        let (_srv, base, dir) = test_server();
        for p in ["/", "/api/link", "/api/sessions", "/view/abc", "/ws/view/abc", "/j/NOPE-NOPE/x"] {
            assert_eq!(get(&base, p, "x").0, 404, "{p}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
