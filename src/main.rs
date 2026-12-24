// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! 1share - one keyboard and mouse for Windows, macOS and Linux computers.
//!
//!   1share                 the app (window + tray icon)
//!   1share --tray          the app, starting hidden in the tray
//!   1share --address A     the app; Remote links use address A (Tailscale, a second network card)
//!   1share setup           ask the setup questions on the terminal, then run
//!   1share assist [LINK]   Assist mode: share this screen with a helper (asks for the link)
//!   1share host  [--side right|left] [--port N] [--password P] [--clipboard MODE]
//!   1share guest [--host ADDRESS|auto] [--port N] [--password P] [--speed 1.0]
//!                [--swap|--no-swap] [--clipboard MODE] [--screen WxH]
//!
//! Named like `1share_<ip>-<port>_<TOKEN>(.exe)` (a download from a Remote link),
//! 1share starts in Assist mode instead: see `features::remote`.

// A GUI program on Windows: no console window. CLI commands attach to the
// console they were started from.
#![cfg_attr(all(windows, feature = "gui", not(test)), windows_subsystem = "windows")]
#![cfg_attr(feature = "xcheck", allow(dead_code, unused_imports))]

#[cfg(feature = "gui")]
use oneshare::app;
use oneshare::core::config::{self as settings, Config, DEFAULT_PORT};
use oneshare::core::discovery::Found;
use oneshare::core::proto::Side;
use oneshare::features::share::clipboard::{self as clip, ClipMode};
use oneshare::features::share::{guest, host};
use oneshare::platform as plat;
use oneshare::{APP_NAME, VERSION};
use std::io::{self, BufRead, Write};

#[cfg(windows)]
mod console {
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::System::Console::{AllocConsole, AttachConsole, FreeConsole, ATTACH_PARENT_PROCESS};

    static OWN: AtomicBool = AtomicBool::new(false);

    /// Show CLI output in the terminal 1share was started from.
    pub fn attach() {
        unsafe {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }

    /// Questions need a console of our own: the parent terminal keeps reading its own input.
    pub fn for_input() {
        if cfg!(feature = "gui") && !OWN.swap(true, Ordering::SeqCst) {
            unsafe {
                FreeConsole();
                AllocConsole();
            }
        }
    }
}

#[cfg(not(windows))]
mod console {
    pub fn attach() {}
    pub fn for_input() {}
}

fn ask(question: &str, default: &str) -> io::Result<String> {
    console::for_input();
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
    console::for_input();
    println!();
    println!("=== {APP_NAME} setup ===");
    println!("The HOST is the computer whose keyboard and mouse you use.");
    println!("The GUEST is the other computer.");
    let mode = loop {
        match ask("Is THIS computer the host or the guest? (h/g)", "")?.to_lowercase().as_str() {
            "h" | "host" => break "host",
            "g" | "guest" => break "guest",
            _ => println!("  Type h or g."),
        }
    };
    let mut c = Config { mode: mode.into(), ..Config::default() };
    if mode == "host" {
        c.side = loop {
            match ask("Is the guest screen to the RIGHT or LEFT of this one? (r/l)", "r")?.to_lowercase().as_str() {
                "r" | "right" => break Side::Right,
                "l" | "left" => break Side::Left,
                _ => println!("  Type r or l."),
            }
        };
        println!("  This computer's address is {}.", host::local_ip_hint());
    } else {
        c.host = ask("Address of the host computer (leave empty to find it automatically)", "")?;
    }
    c.password = ask_password()?;
    settings::save(&c);
    println!("Saved settings to {}.", settings::config_path().display());
    Ok(c)
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn usage() -> ! {
    println!(
        "{APP_NAME} {VERSION}\n\n\
         Usage:\n  \
         {APP_NAME}                 open the app (window and tray icon)\n  \
         {APP_NAME} --tray          open the app hidden in the tray\n  \
         {APP_NAME} --address A     with either of those: Remote links use address A\n  \
         {APP_NAME} setup           answer the setup questions here, then run\n  \
         {APP_NAME} assist [LINK]   share this screen with a helper (Remote)\n  \
         {APP_NAME} host  [--side right|left] [--port {DEFAULT_PORT}] [--password P] [--clipboard MODE]\n  \
         {APP_NAME} guest [--host ADDRESS|auto] [--port {DEFAULT_PORT}] [--password P] [--speed 1.0]\n  \
         {:w$}       [--swap|--no-swap] [--clipboard MODE] [--screen WIDTHxHEIGHT]\n\n\
         MODE is off, text or text+images (default). Without --host the guest finds the host itself.\n\
         Settings: {}",
        "",
        settings::config_path().display(),
        w = APP_NAME.len()
    );
    std::process::exit(0);
}

fn config_from_args(args: &[String]) -> io::Result<Config> {
    let mode = args[0].clone();
    let saved = settings::load().filter(|c| c.mode == mode);
    let mut c = saved.clone().unwrap_or_else(|| Config { mode: mode.clone(), ..Config::default() });
    if let Some(p) = flag(args, "--port") {
        c.port = p.parse().map_err(|_| io::Error::other("--port must be a number"))?;
    }
    if let Some(p) = flag(args, "--password") {
        c.password = p;
    }
    if c.password.is_empty() {
        c.password = ask_password()?;
    }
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
    if let Some(m) = flag(args, "--clipboard") {
        c.clipboard = ClipMode::parse(&m).ok_or_else(|| io::Error::other("--clipboard must be off, text or text+images"))?;
    }
    if let Some(s) = flag(args, "--screen") {
        settings::parse_screen(&s).ok_or_else(|| io::Error::other("--screen must look like 1920x1080"))?;
        c.screen = s;
    }
    if args.iter().any(|a| a == "--swap") {
        c.swap = Some(true);
    }
    if args.iter().any(|a| a == "--no-swap") {
        c.swap = Some(false);
    }
    Ok(c)
}

/// CLI: several hosts were found, ask which one.
fn choose_on_terminal(hosts: &[Found]) -> Option<usize> {
    println!("Several 1share hosts are on the network:");
    for (i, h) in hosts.iter().enumerate() {
        println!("  {}. {} ({}, {})", i + 1, h.name, h.address(), h.os);
    }
    let n = ask("Which one? Type its number", "1").ok()?;
    n.trim().parse::<usize>().ok().filter(|n| *n >= 1 && *n <= hosts.len()).map(|n| n - 1)
}

/// Run headless with these settings (CLI).
fn run_cli(c: Config) -> io::Result<()> {
    if c.password.chars().count() < 8 {
        return Err(io::Error::other("the password must have at least 8 characters"));
    }
    clip::set_mode(c.clipboard);
    if let Some(help) = plat::check_access(c.mode != "guest") {
        eprintln!("{help}");
    }
    match c.mode.as_str() {
        "host" => host::run(host::HostConfig { port: c.port, side: c.side, password: c.password }),
        "guest" => {
            plat::set_screen(settings::parse_screen(&c.screen));
            if c.host_is_auto() {
                println!("{APP_NAME} guest: looking for the host on the network...");
            }
            guest::run(guest::GuestConfig {
                host: c.host,
                port: c.port,
                password: c.password,
                speed: c.speed,
                swap: c.swap,
                chooser: Some(Box::new(choose_on_terminal)),
            })
        }
        other => Err(io::Error::other(format!("unknown mode '{other}' in settings - run `{APP_NAME} setup`"))),
    }
}

/// Removes `name VALUE` from the arguments and returns VALUE.
fn take_flag(args: &mut Vec<String>, name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name)?;
    let v = args.get(i + 1).cloned();
    args.drain(i..(i + 2).min(args.len()));
    v
}

fn main() {
    plat::init();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // A copy downloaded from a Remote link carries its session in its file name: it runs
    // Assist mode only (no tray, no tabs, no settings) and exits when the session ends.
    #[cfg(feature = "remote")]
    {
        use oneshare::features::remote::{self, assist, Launch};
        match remote::launch(&remote::own_file_name(), &args) {
            Launch::App => {}
            start => return assist::run(start),
        }
    }
    // Remote: the address put into links. Like the prototype's --address.
    let remote_address = take_flag(&mut args, "--address");
    #[cfg(feature = "remote")]
    if let Some(a) = &remote_address {
        if !oneshare::features::remote::server::valid_address(a) {
            console::attach();
            eprintln!("--address must be an IPv4 address or a host name (letters, digits, dots, dashes).");
            std::process::exit(2);
        }
    }
    #[cfg(not(feature = "gui"))]
    let _ = remote_address; // Remote links are made in the app only.
    let first = args.first().map(String::as_str);

    #[cfg(feature = "gui")]
    if matches!(first, None | Some("--tray")) {
        if let Err(e) = app::run(first == Some("--tray"), remote_address) {
            console::attach();
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
        return;
    }

    console::attach();
    let interactive = args.is_empty();
    let result = match first {
        None | Some("--tray") => match settings::load() {
            Some(c) if !c.password.is_empty() => {
                println!("Using saved settings ({} mode). Run `{APP_NAME} setup` to change them.", c.mode);
                run_cli(c)
            }
            _ => setup().and_then(run_cli),
        },
        Some("setup") => setup().and_then(run_cli),
        Some("host") | Some("guest") => config_from_args(&args).and_then(run_cli),
        Some("-h") | Some("--help") | Some("help") => usage(),
        Some("-V") | Some("--version") => {
            println!("{APP_NAME} {VERSION}");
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
