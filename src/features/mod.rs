// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! What 1share does: share one keyboard and mouse (`share`), and see and control
//! another computer's screen (`remote`; its Assist side alone with `assist`).

#[cfg(feature = "assist")]
pub mod remote;
#[cfg(feature = "share")]
pub mod share;
