// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! 1share Assist: the portable program the person being helped runs.
//! A console program on purpose: its window shows that the screen is shared
//! (until the sharing bar of phase 1b), and closing it stops the session.

fn main() {
    oneshare::features::remote::assist::run();
}
