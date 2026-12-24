// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared by all features: settings, the Noise protocol, mDNS discovery,
//! key tables and the log.

#[cfg(feature = "share")]
pub mod config;
#[cfg(feature = "share")]
pub mod discovery;
#[cfg(feature = "share")]
pub mod keymap;
pub mod log;
#[cfg(feature = "share")]
pub mod proto;
