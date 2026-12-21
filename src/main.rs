//! kvmshare - one keyboard and mouse for a Windows PC and a Mac.
//!
//!   kvmshare                 first run asks 3 questions, then remembers them
//!   kvmshare setup           ask the questions again
//!   kvmshare host  [--side right|left] [--port N] [--password P]
//!   kvmshare guest --host IP [--port N] [--password P] [--speed 1.0] [--swap|--no-swap]

#![cfg_attr(feature = "xcheck", allow(dead_code, unused_imports))]

mod guest;
mod host;
mod keymap;
mod plat;
mod proto;

#[cfg(any(target_os = "macos", feature = "xcheck"))]
mod mac;
#[cfg(not(any(windows, target_os = "macos")))]
mod other;
#[cfg(any(windows, feature = "xcheck"))]
mod win;

use proto::Side;
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

const DEFAULT_PORT: u16 = 24800;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
struct Config {
    mode: String, // "host" or "guest"
    password: String,
    #[serde(default = "default_port")]
    port: u16,
    /// host only: where the guest screen is
    #[serde(default = "default_side")]
    side: Side,
    /// guest only: the host's address
    #[serde(default)]
    host: String,
    #[serde(default = "default_speed")]
    speed: f64,
    /// guest only: swap Ctrl and Cmd (default: automatic)
    #[serde(default)]
    swap: Option<bool>,
}

fn default_port() -> u16 {
    DEFAULT_PORT
}
fn default_side() -> Side {
    Side::Right
}
fn default_speed() -> f64 {
    1.0
}

fn config_path() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".kvmshare.json")
}

fn load_config() -> Option<Config> {
    let text = std::fs::read_to_string(config_path()).ok()?;
    serde_json::from_str(&text).ok()
}

fn save_config(c: &Config) {
    let path = config_path();
    match serde_json::to_string_pretty(c) {
        Ok(text) => match std::fs::write(&path, text) {
            Ok(()) => println!("Saved settings to {} (delete it to start over).", path.display()),
            Err(e) => eprintln!("Could not save settings to {}: {e}", path.display()),
        },
        Err(e) => eprintln!("Could not save settings: {e}"),
    }
}

fn ask(question: &str, default: &str) -> io::Result<String> {
    if default.is_empty() {
        print!("{question}: ");
    } else {
        print!("{question} [{default}]: ");
    }
    io::stdout().flush()?;
    let mut line = String::new();
    if io::stdin().lock().read_line(&mut line)? == 0 {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "no input"));
    }
    let line = line.trim().to_string();
    Ok(if line.is_empty() { default.to_string() } else { line })
}

fn ask_password() -> io::Result<String> {
    loop {
        let p = ask("Shared password (type the same one on both computers)", "")?;
        if p.chars().count() >= 8 {
            return Ok(p);
        }
        println!("  Please use at least 8 characters - it protects everything you type.");
    }
}

fn setup() -> io::Result<Config> {
    println!();
    println!("=== kvmshare setup ===");
    println!("The HOST is the computer whose keyboard and mouse you use.");
    println!("The GUEST is the other computer.");
    let mode = loop {
        match ask("Is THIS computer the host or the guest? (h/g)", "")?.to_lowercase().as_str() {
            "h" | "host" => break "host",
            "g" | "guest" => break "guest",
            _ => println!("  Type h or g."),
        }
    };
    let mut c = Config {
        mode: mode.into(),
        password: String::new(),
        port: DEFAULT_PORT,
        side: Side::Right,
        host: String::new(),
        speed: 1.0,
        swap: None,
    };
    if mode == "host" {
        c.side = loop {
            match ask("Is the guest screen to the RIGHT or LEFT of this one? (r/l)", "r")?.to_lowercase().as_str() {
                "r" | "right" => break Side::Right,
                "l" | "left" => break Side::Left,
                _ => println!("  Type r or l."),
            }
        };
        println!("  This computer's address is {} - you will type it on the guest.", host::local_ip_hint());
    } else {
        c.host = loop {
            let h = ask("Address of the host computer (shown when you start the host, e.g. 192.168.1.20)", "")?;
            if !h.is_empty() {
                break h;
            }
        };
    }
    c.password = ask_password()?;
    save_config(&c);
    Ok(c)
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn usage() -> ! {
    println!(
        "kvmshare {}\n\n\
         Usage:\n  \
         kvmshare                 start with saved settings (asks on first run)\n  \
         kvmshare setup           change the saved settings\n  \
         kvmshare host  [--side right|left] [--port {DEFAULT_PORT}] [--password P]\n  \
         kvmshare guest --host IP [--port {DEFAULT_PORT}] [--password P] [--speed 1.0] [--swap|--no-swap]",
        env!("CARGO_PKG_VERSION")
    );
    std::process::exit(0);
}

fn config_from_args(args: &[String]) -> io::Result<Config> {
    let mode = args[0].clone();
    let saved = load_config().filter(|c| c.mode == mode);
    let port = match flag(args, "--port") {
        Some(p) => p.parse().map_err(|_| io::Error::other("--port must be a number"))?,
        None => saved.as_ref().map_or(DEFAULT_PORT, |c| c.port),
    };
    let password = match flag(args, "--password").or_else(|| saved.as_ref().map(|c| c.password.clone())) {
        Some(p) => p,
        None => ask_password()?,
    };
    let mut c = Config {
        mode: mode.clone(),
        password,
        port,
        side: saved.as_ref().map_or(Side::Right, |c| c.side),
        host: saved.as_ref().map(|c| c.host.clone()).unwrap_or_default(),
        speed: saved.as_ref().map_or(1.0, |c| c.speed),
        swap: saved.as_ref().and_then(|c| c.swap),
    };
    if let Some(s) = flag(args, "--side") {
        c.side = match s.to_lowercase().as_str() {
            "right" | "r" => Side::Right,
            "left" | "l" => Side::Left,
            _ => return Err(io::Error::other("--side must be right or left")),
        };
    }
    if let Some(h) = flag(args, "--host") {
        c.host = h;
    }
    if let Some(s) = flag(args, "--speed") {
        c.speed = s.parse().map_err(|_| io::Error::other("--speed must be a number like 1.5"))?;
    }
    if args.iter().any(|a| a == "--swap") {
        c.swap = Some(true);
    }
    if args.iter().any(|a| a == "--no-swap") {
        c.swap = Some(false);
    }
    if mode == "guest" && c.host.is_empty() {
        c.host = ask("Address of the host computer", "")?;
    }
    Ok(c)
}

fn start(c: Config) -> io::Result<()> {
    match c.mode.as_str() {
        "host" => host::run(host::HostConfig { port: c.port, side: c.side, password: c.password }),
        "guest" => guest::run(guest::GuestConfig {
            host: c.host,
            port: c.port,
            password: c.password,
            speed: if c.speed > 0.0 { c.speed } else { 1.0 },
            swap: c.swap,
        }),
        other => Err(io::Error::other(format!("unknown mode '{other}' in settings - run `kvmshare setup`"))),
    }
}

fn main() {
    plat::init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let interactive = args.is_empty();

    let result = match args.first().map(String::as_str) {
        None => match load_config() {
            Some(c) => {
                println!("Using saved settings ({} mode). Run `kvmshare setup` to change them.", c.mode);
                start(c)
            }
            None => setup().and_then(start),
        },
        Some("setup") => setup().and_then(start),
        Some("host") | Some("guest") => config_from_args(&args).and_then(start),
        Some("-h") | Some("--help") | Some("help") => usage(),
        Some("-V") | Some("--version") => {
            println!("kvmshare {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some(other) => {
            eprintln!("Unknown command '{other}'.\n");
            usage()
        }
    };

    if let Err(e) = result {
        eprintln!("\nError: {e}");
        if interactive {
            // Keep a double-clicked window open long enough to read the error.
            print!("Press Enter to close...");
            let _ = io::stdout().flush();
            let _ = io::stdin().lock().read_line(&mut String::new());
        }
        std::process::exit(1);
    }
}
