// 1share Remote prototype: the helper's side.
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Run:   1share-remote                      (listens on 0.0.0.0:24810)
//        1share-remote --address 100.64.0.7 (address put in links, e.g. Tailscale)
// Open:  http://localhost:24810             (dashboard: Create link, sessions, viewer)
//
// PROTOTYPE: traffic is NOT encrypted. Use only on your own computers / test network.

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        ConnectInfo, Path, Query, State,
    },
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use futures_util::{SinkExt, StreamExt};
use rand::Rng;
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::HashMap,
    io::Write,
    net::{IpAddr, SocketAddr, UdpSocket},
    path::PathBuf,
    sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{broadcast, mpsc, Notify};

const PORT: u16 = 24810;
const LINK_LIFETIME: Duration = Duration::from_secs(10 * 60);
const MAX_FAILURES: u32 = 5; // wrong or expired links from one address...
const BLOCK_FOR: Duration = Duration::from_secs(60); // ...block it for a minute

struct Session {
    name: String,
    os: String,
    mode: String,
    started: Instant,
    frames: broadcast::Sender<Arc<Vec<u8>>>,
    latest: Mutex<Option<Arc<Vec<u8>>>>,
    input: mpsc::UnboundedSender<String>,
    end: Notify,             // the helper clicked End
    ended_by_helper: AtomicBool,
}

#[derive(Default)]
struct App {
    links: Mutex<HashMap<String, Instant>>, // token -> created (removed once used)
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    failures: Mutex<HashMap<IpAddr, (u32, Instant)>>, // address -> wrong links, since
    lan_ip: String,
    assist_dir: PathBuf,
    log_path: PathBuf,
}
type Shared = Arc<App>;

fn lan_ip() -> String {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("8.8.8.8:80")?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "127.0.0.1".into())
}

fn token() -> String {
    // 8 characters, no look-alikes (0/O, 1/I), shown as XXXX-XXXX
    const A: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut r = rand::thread_rng();
    let s: String = (0..8).map(|_| A[r.gen_range(0..A.len())] as char).collect();
    format!("{}-{}", &s[..4], &s[4..])
}

fn is_local_name(host_port: &str) -> bool {
    let host = match host_port.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => h,
        _ => host_port,
    };
    matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

/// Dashboard, viewer and their APIs answer only the helper's own browser.
/// A loopback address alone isn't enough: a web page the helper has open could reach
/// localhost through DNS rebinding (checked by Host) or a cross-site WebSocket (checked by Origin).
fn local_only(addr: &SocketAddr, headers: &HeaderMap) -> Result<(), Response> {
    let text = |h| headers.get(h).and_then(|v: &header::HeaderValue| v.to_str().ok());
    let host_ok = text(header::HOST).is_some_and(is_local_name);
    let origin_ok = match text(header::ORIGIN) {
        None => headers.get(header::ORIGIN).is_none(), // absent: fine; present but unreadable: no
        Some(o) => o.strip_prefix("http://").is_some_and(is_local_name),
    };
    if addr.ip().is_loopback() && host_ok && origin_ok {
        Ok(())
    } else {
        Err((StatusCode::FORBIDDEN, "Only available on the helper's own computer").into_response())
    }
}

/// `--address`: what goes into links and Assist file names (IPv4 or a host name).
fn address_arg() -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    let a = args.iter().position(|a| a == "--address").and_then(|i| args.get(i + 1))?.clone();
    let ok = !a.is_empty() && a.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    if !ok {
        eprintln!("--address must be an IPv4 address or a host name (letters, digits, dots, dashes).");
        std::process::exit(2);
    }
    Some(a)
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

/// Session log on the helper's side: who, from where, when, how long.
fn log_line(app: &App, line: &str) {
    println!("{line}");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&app.log_path) {
        let _ = writeln!(f, "{} {line}", utc_now());
    }
}

#[tokio::main]
async fn main() {
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_default();
    let app = Arc::new(App {
        lan_ip: address_arg().unwrap_or_else(lan_ip),
        assist_dir: exe_dir.join("assist"),
        log_path: exe_dir.join("sessions.log"),
        ..Default::default()
    });

    let router = Router::new()
        .route("/", get(dashboard))
        .route("/api/link", post(create_link))
        .route("/api/sessions", get(list_sessions))
        .route("/view/:sid", get(viewer))
        .route("/ws/view/:sid", get(ws_view))
        .route("/j/:token", get(join_page))
        .route("/d/:token/:os", get(download))
        .route("/ws/agent", get(ws_agent))
        .with_state(app.clone());

    println!("1share Remote (prototype) is running.");
    println!("  Dashboard (this computer only): http://localhost:{PORT}");
    println!("  Links will use this address:     http://{}:{PORT}", app.lan_ip);
    println!("  Assist files are served from:    {}", app.assist_dir.display());
    println!("  Session log:                     {}", app.log_path.display());
    println!("  PROTOTYPE: not encrypted. Test on your own computers only.");
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", PORT)).await.expect("port 24810 is busy");
    axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
}

// ---------------------------------------------------------------- helper pages

async fn dashboard(ConnectInfo(a): ConnectInfo<SocketAddr>, h: HeaderMap) -> Response {
    if let Err(r) = local_only(&a, &h) { return r; }
    Html(include_str!("../../web/dashboard.html")).into_response()
}

async fn create_link(State(app): State<Shared>, ConnectInfo(a): ConnectInfo<SocketAddr>, h: HeaderMap) -> Response {
    if let Err(r) = local_only(&a, &h) { return r; }
    let t = token();
    app.links.lock().unwrap().insert(t.clone(), Instant::now());
    Json(json!({ "token": t, "url": format!("http://{}:{PORT}/j/{t}", app.lan_ip), "expires_in": LINK_LIFETIME.as_secs() })).into_response()
}

async fn list_sessions(State(app): State<Shared>, ConnectInfo(a): ConnectInfo<SocketAddr>, h: HeaderMap) -> Response {
    if let Err(r) = local_only(&a, &h) { return r; }
    let list: Vec<_> = app.sessions.lock().unwrap().iter().map(|(id, s)| json!({
        "id": id, "name": s.name, "os": s.os, "mode": s.mode, "seconds": s.started.elapsed().as_secs()
    })).collect();
    Json(list).into_response()
}

async fn viewer(ConnectInfo(a): ConnectInfo<SocketAddr>, h: HeaderMap) -> Response {
    if let Err(r) = local_only(&a, &h) { return r; }
    Html(include_str!("../../web/viewer.html")).into_response()
}

async fn ws_view(ws: WebSocketUpgrade, Path(sid): Path<String>, State(app): State<Shared>, ConnectInfo(a): ConnectInfo<SocketAddr>, h: HeaderMap) -> Response {
    if let Err(r) = local_only(&a, &h) { return r; }
    let Some(sess) = app.sessions.lock().unwrap().get(&sid).cloned() else {
        return (StatusCode::NOT_FOUND, "session ended").into_response();
    };
    ws.on_upgrade(move |socket| view_loop(socket, sess))
}

async fn view_loop(socket: WebSocket, sess: Arc<Session>) {
    let (mut tx, mut rx) = socket.split();
    let _ = tx.send(Message::Text(json!({"t":"info","name":sess.name,"os":sess.os,"mode":sess.mode}).to_string())).await;
    let first = sess.latest.lock().unwrap().clone();
    if let Some(f) = first { let _ = tx.send(Message::Binary(f.to_vec())).await; }
    let mut frames = sess.frames.subscribe();
    loop {
        tokio::select! {
            f = frames.recv() => match f {
                Ok(f) if f.is_empty() => { let _ = tx.send(Message::Text(r#"{"t":"ended"}"#.into())).await; break }
                Ok(f) => if tx.send(Message::Binary(f.to_vec())).await.is_err() { break },
                Err(broadcast::error::RecvError::Lagged(_)) => continue, // slow viewer: skip frames
                Err(_) => { let _ = tx.send(Message::Text(r#"{"t":"ended"}"#.into())).await; break }
            },
            m = rx.next() => match m {
                Some(Ok(Message::Text(t))) => {
                    if serde_json::from_str::<serde_json::Value>(&t).is_ok_and(|v| v["t"] == "end") {
                        sess.ended_by_helper.store(true, Ordering::Relaxed);
                        sess.end.notify_one(); // closes Assist's connection; Assist then exits
                    } else if sess.mode == "control" {
                        let _ = sess.input.send(t);
                    }
                }
                Some(Ok(_)) => {}
                _ => break,
            }
        }
    }
}

// ---------------------------------------------------------------- employee side

fn os_from_agent(ua: &str) -> &'static str {
    if ua.contains("Windows") { "windows" } else if ua.contains("Mac OS X") || ua.contains("Macintosh") { "macos" } else { "linux" }
}

fn link_valid(app: &App, t: &str) -> bool {
    let mut links = app.links.lock().unwrap();
    links.retain(|_, c| c.elapsed() < LINK_LIFETIME);
    links.contains_key(t)
}

/// Checks a link token, counting wrong ones per address: after MAX_FAILURES the address
/// is refused for BLOCK_FOR (429), even with a good token. Wrong or expired: 410.
fn check_link(app: &App, ip: IpAddr, t: &str) -> Result<(), StatusCode> {
    let mut fails = app.failures.lock().unwrap();
    fails.retain(|_, (_, since)| since.elapsed() < BLOCK_FOR);
    if fails.get(&ip).is_some_and(|(n, _)| *n >= MAX_FAILURES) {
        return Err(StatusCode::TOO_MANY_REQUESTS);
    }
    if link_valid(app, t) {
        return Ok(());
    }
    let e = fails.entry(ip).or_insert((0, Instant::now()));
    e.0 += 1;
    if e.0 == MAX_FAILURES { println!("[blocked] {ip}: {MAX_FAILURES} wrong links, refused for {} s", BLOCK_FOR.as_secs()); }
    Err(StatusCode::GONE)
}

fn link_refused(code: StatusCode) -> Response {
    let body = if code == StatusCode::TOO_MANY_REQUESTS {
        "<h1>Too many wrong links.</h1><p>Wait a minute, then open the link again.</p>"
    } else {
        "<h1>This link has expired or was already used.</h1><p>Ask for a new link.</p>"
    };
    (code, Html(body)).into_response()
}

async fn join_page(Path(t): Path<String>, State(app): State<Shared>, ConnectInfo(a): ConnectInfo<SocketAddr>, headers: HeaderMap) -> Response {
    if let Err(code) = check_link(&app, a.ip(), &t) { return link_refused(code); }
    let os = os_from_agent(headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or(""));
    let page = include_str!("../../web/join.html")
        .replace("{{TOKEN}}", &t)
        .replace("{{OS}}", os)
        .replace("{{FILE}}", &assist_file_name(&app, &t, os));
    Html(page).into_response()
}

async fn download(Path((t, os)): Path<(String, String)>, State(app): State<Shared>, ConnectInfo(a): ConnectInfo<SocketAddr>) -> Response {
    if let Err(code) = check_link(&app, a.ip(), &t) { return link_refused(code); }
    let src = match os.as_str() {
        "windows" => "1share-assist.exe",
        "macos" => "1share-assist-macos",
        _ => "1share-assist-linux",
    };
    let Ok(bytes) = tokio::fs::read(app.assist_dir.join(src)).await else {
        return (StatusCode::NOT_FOUND, format!("Put {src} in the assist folder next to 1share-remote")).into_response();
    };
    let name = assist_file_name(&app, &t, &os);
    ([(header::CONTENT_TYPE, "application/octet-stream".to_string()),
      (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\""))], bytes).into_response()
}

/// The file name carries the address and the token, so Assist needs no typing.
fn assist_file_name(app: &App, token: &str, os: &str) -> String {
    let ext = if os == "windows" { ".exe" } else { "" };
    format!("1share-assist_{}-{PORT}_{token}{ext}", app.lan_ip)
}

#[derive(Deserialize)]
struct AgentQuery { token: String, name: String, os: String, mode: String }

async fn ws_agent(ws: WebSocketUpgrade, Query(q): Query<AgentQuery>, State(app): State<Shared>, ConnectInfo(a): ConnectInfo<SocketAddr>) -> Response {
    // A token works once: remove it now.
    if let Err(code) = check_link(&app, a.ip(), &q.token) { return (code, "link expired or already used").into_response(); }
    if app.links.lock().unwrap().remove(&q.token).is_none() { return (StatusCode::GONE, "link already used").into_response(); }
    let peer: IpAddr = a.ip();
    ws.on_upgrade(move |socket| agent_loop(socket, app, q, peer))
}

async fn agent_loop(socket: WebSocket, app: Shared, q: AgentQuery, peer: IpAddr) {
    let (frames, _) = broadcast::channel(4);
    let (input, mut input_rx) = mpsc::unbounded_channel::<String>();
    let mode = if q.mode == "control" { "control" } else { "view" }.to_string();
    let name: String = q.name.chars().filter(|c| !c.is_control()).take(64).collect();
    let os: String = q.os.chars().filter(|c| c.is_ascii_alphanumeric()).take(16).collect();
    let sess = Arc::new(Session {
        name: name.clone(), os: os.clone(), mode: mode.clone(), started: Instant::now(), frames,
        latest: Mutex::new(None), input, end: Notify::new(), ended_by_helper: AtomicBool::new(false),
    });
    let sid = q.token.replace('-', "").to_lowercase();
    app.sessions.lock().unwrap().insert(sid.clone(), sess.clone());
    log_line(&app, &format!("[session {sid}] started: {name} ({os}, {peer}), {mode}"));
    println!("  Viewer: http://localhost:{PORT}/view/{sid}");

    let (mut tx, mut rx) = socket.split();
    loop {
        tokio::select! {
            m = rx.next() => match m {
                Some(Ok(Message::Binary(b))) => {
                    let f = Arc::new(b);
                    *sess.latest.lock().unwrap() = Some(f.clone());
                    let _ = sess.frames.send(f);
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => {}
            },
            i = input_rx.recv() => match i {
                Some(t) => if tx.send(Message::Text(t)).await.is_err() { break },
                None => break,
            },
            _ = sess.end.notified() => {
                let _ = tx.send(Message::Close(None)).await;
                break;
            }
        }
    }
    app.sessions.lock().unwrap().remove(&sid);
    let _ = sess.frames.send(Arc::new(Vec::new())); // tells open viewers the session ended
    let by = if sess.ended_by_helper.load(Ordering::Relaxed) { "helper clicked End" } else { "Assist closed or disconnected" };
    log_line(&app, &format!("[session {sid}] ended after {} s ({by}): {name}", sess.started.elapsed().as_secs()));
}
