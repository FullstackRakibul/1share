// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! 1share as a library: the programs in `main.rs` (1share) and `bin/` use it.
//!
//!   app/        the one UI: window, tabs, tray, theme
//!   core/       shared by all features: settings, Noise protocol, discovery, key tables, log
//!   platform/   per-OS input capture, input injection and screen info
//!   features/   share (keyboard and mouse), remote (screen share and control)
//!
//! Cargo features: `share`, `remote`, `gui` (default), and `assist` alone for 1share Assist.

#![cfg_attr(feature = "xcheck", allow(dead_code, unused_imports))]

#[cfg(feature = "gui")]
pub mod app;
pub mod core;
pub mod features;
#[cfg(feature = "share")]
pub mod platform;

/// The program's name as users see it (the Cargo package is "oneshare").
pub const APP_NAME: &str = "1share";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
