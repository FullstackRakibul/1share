// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! Key code tables. `rdev::Key` is the common language on the wire.
//! Tables are taken from rdev 0.5.3 (MIT) and extended with the keys it lacks.

// Each OS uses only its own tables; tests use all of them.
#![allow(dead_code)]

use rdev::Key;

/// macOS virtual key code <-> Key
pub const MAC: &[(u16, Key)] = &[
    (58, Key::Alt), (61, Key::AltGr), (51, Key::Backspace), (57, Key::CapsLock),
    (59, Key::ControlLeft), (62, Key::ControlRight), (125, Key::DownArrow), (53, Key::Escape),
    (122, Key::F1), (120, Key::F2), (99, Key::F3), (118, Key::F4), (96, Key::F5), (97, Key::F6),
    (98, Key::F7), (100, Key::F8), (101, Key::F9), (109, Key::F10), (103, Key::F11), (111, Key::F12),
    (123, Key::LeftArrow), (55, Key::MetaLeft), (54, Key::MetaRight), (36, Key::Return),
    (124, Key::RightArrow), (56, Key::ShiftLeft), (60, Key::ShiftRight), (49, Key::Space),
    (48, Key::Tab), (126, Key::UpArrow), (50, Key::BackQuote),
    (18, Key::Num1), (19, Key::Num2), (20, Key::Num3), (21, Key::Num4), (23, Key::Num5),
    (22, Key::Num6), (26, Key::Num7), (28, Key::Num8), (25, Key::Num9), (29, Key::Num0),
    (27, Key::Minus), (24, Key::Equal),
    (12, Key::KeyQ), (13, Key::KeyW), (14, Key::KeyE), (15, Key::KeyR), (17, Key::KeyT),
    (16, Key::KeyY), (32, Key::KeyU), (34, Key::KeyI), (31, Key::KeyO), (35, Key::KeyP),
    (33, Key::LeftBracket), (30, Key::RightBracket),
    (0, Key::KeyA), (1, Key::KeyS), (2, Key::KeyD), (3, Key::KeyF), (5, Key::KeyG), (4, Key::KeyH),
    (38, Key::KeyJ), (40, Key::KeyK), (37, Key::KeyL), (41, Key::SemiColon), (39, Key::Quote),
    (42, Key::BackSlash), (10, Key::IntlBackslash),
    (6, Key::KeyZ), (7, Key::KeyX), (8, Key::KeyC), (9, Key::KeyV), (11, Key::KeyB),
    (45, Key::KeyN), (46, Key::KeyM), (43, Key::Comma), (47, Key::Dot), (44, Key::Slash),
    (63, Key::Function),
    // Navigation block (missing in rdev's macOS table)
    (117, Key::Delete), (115, Key::Home), (119, Key::End), (116, Key::PageUp),
    (121, Key::PageDown), (114, Key::Insert),
    // PC keys that Apple maps to F13/F14/F15
    (105, Key::PrintScreen), (107, Key::ScrollLock), (113, Key::Pause),
    // Keypad
    (71, Key::NumLock), (76, Key::KpReturn), (78, Key::KpMinus), (69, Key::KpPlus),
    (67, Key::KpMultiply), (75, Key::KpDivide), (65, Key::KpDelete),
    (82, Key::Kp0), (83, Key::Kp1), (84, Key::Kp2), (85, Key::Kp3), (86, Key::Kp4),
    (87, Key::Kp5), (88, Key::Kp6), (89, Key::Kp7), (91, Key::Kp8), (92, Key::Kp9),
];

/// Windows virtual key <-> Key (same values rdev uses on Windows, plus MetaRight).
pub const WIN: &[(u16, Key)] = &[
    (164, Key::Alt), (165, Key::AltGr), (8, Key::Backspace), (20, Key::CapsLock),
    (162, Key::ControlLeft), (163, Key::ControlRight), (46, Key::Delete), (40, Key::DownArrow),
    (35, Key::End), (27, Key::Escape),
    (112, Key::F1), (113, Key::F2), (114, Key::F3), (115, Key::F4), (116, Key::F5), (117, Key::F6),
    (118, Key::F7), (119, Key::F8), (120, Key::F9), (121, Key::F10), (122, Key::F11), (123, Key::F12),
    (36, Key::Home), (37, Key::LeftArrow), (91, Key::MetaLeft), (92, Key::MetaRight),
    (34, Key::PageDown), (33, Key::PageUp), (13, Key::Return), (39, Key::RightArrow),
    (160, Key::ShiftLeft), (161, Key::ShiftRight), (32, Key::Space), (9, Key::Tab),
    (38, Key::UpArrow), (44, Key::PrintScreen), (145, Key::ScrollLock), (19, Key::Pause),
    (144, Key::NumLock), (192, Key::BackQuote),
    (49, Key::Num1), (50, Key::Num2), (51, Key::Num3), (52, Key::Num4), (53, Key::Num5),
    (54, Key::Num6), (55, Key::Num7), (56, Key::Num8), (57, Key::Num9), (48, Key::Num0),
    (189, Key::Minus), (187, Key::Equal),
    (81, Key::KeyQ), (87, Key::KeyW), (69, Key::KeyE), (82, Key::KeyR), (84, Key::KeyT),
    (89, Key::KeyY), (85, Key::KeyU), (73, Key::KeyI), (79, Key::KeyO), (80, Key::KeyP),
    (219, Key::LeftBracket), (221, Key::RightBracket),
    (65, Key::KeyA), (83, Key::KeyS), (68, Key::KeyD), (70, Key::KeyF), (71, Key::KeyG),
    (72, Key::KeyH), (74, Key::KeyJ), (75, Key::KeyK), (76, Key::KeyL), (186, Key::SemiColon),
    (222, Key::Quote), (220, Key::BackSlash), (226, Key::IntlBackslash),
    (90, Key::KeyZ), (88, Key::KeyX), (67, Key::KeyC), (86, Key::KeyV), (66, Key::KeyB),
    (78, Key::KeyN), (77, Key::KeyM), (188, Key::Comma), (190, Key::Dot), (191, Key::Slash),
    (45, Key::Insert), (109, Key::KpMinus), (107, Key::KpPlus), (106, Key::KpMultiply),
    (111, Key::KpDivide), (110, Key::KpDelete),
    (96, Key::Kp0), (97, Key::Kp1), (98, Key::Kp2), (99, Key::Kp3), (100, Key::Kp4),
    (101, Key::Kp5), (102, Key::Kp6), (103, Key::Kp7), (104, Key::Kp8), (105, Key::Kp9),
];

/// Linux evdev key code (KEY_*) <-> Key
pub const LINUX: &[(u16, Key)] = &[
    (56, Key::Alt), (100, Key::AltGr), (14, Key::Backspace), (58, Key::CapsLock),
    (29, Key::ControlLeft), (97, Key::ControlRight), (111, Key::Delete), (108, Key::DownArrow),
    (107, Key::End), (1, Key::Escape),
    (59, Key::F1), (60, Key::F2), (61, Key::F3), (62, Key::F4), (63, Key::F5), (64, Key::F6),
    (65, Key::F7), (66, Key::F8), (67, Key::F9), (68, Key::F10), (87, Key::F11), (88, Key::F12),
    (102, Key::Home), (105, Key::LeftArrow), (125, Key::MetaLeft), (126, Key::MetaRight),
    (109, Key::PageDown), (104, Key::PageUp), (28, Key::Return), (106, Key::RightArrow),
    (42, Key::ShiftLeft), (54, Key::ShiftRight), (57, Key::Space), (15, Key::Tab),
    (103, Key::UpArrow), (99, Key::PrintScreen), (70, Key::ScrollLock), (119, Key::Pause),
    (69, Key::NumLock), (41, Key::BackQuote),
    (2, Key::Num1), (3, Key::Num2), (4, Key::Num3), (5, Key::Num4), (6, Key::Num5),
    (7, Key::Num6), (8, Key::Num7), (9, Key::Num8), (10, Key::Num9), (11, Key::Num0),
    (12, Key::Minus), (13, Key::Equal),
    (16, Key::KeyQ), (17, Key::KeyW), (18, Key::KeyE), (19, Key::KeyR), (20, Key::KeyT),
    (21, Key::KeyY), (22, Key::KeyU), (23, Key::KeyI), (24, Key::KeyO), (25, Key::KeyP),
    (26, Key::LeftBracket), (27, Key::RightBracket),
    (30, Key::KeyA), (31, Key::KeyS), (32, Key::KeyD), (33, Key::KeyF), (34, Key::KeyG),
    (35, Key::KeyH), (36, Key::KeyJ), (37, Key::KeyK), (38, Key::KeyL), (39, Key::SemiColon),
    (40, Key::Quote), (43, Key::BackSlash), (86, Key::IntlBackslash),
    (44, Key::KeyZ), (45, Key::KeyX), (46, Key::KeyC), (47, Key::KeyV), (48, Key::KeyB),
    (49, Key::KeyN), (50, Key::KeyM), (51, Key::Comma), (52, Key::Dot), (53, Key::Slash),
    (110, Key::Insert), (96, Key::KpReturn), (74, Key::KpMinus), (78, Key::KpPlus),
    (55, Key::KpMultiply), (98, Key::KpDivide), (83, Key::KpDelete),
    (82, Key::Kp0), (79, Key::Kp1), (80, Key::Kp2), (81, Key::Kp3), (75, Key::Kp4),
    (76, Key::Kp5), (77, Key::Kp6), (71, Key::Kp7), (72, Key::Kp8), (73, Key::Kp9),
    (464, Key::Function),
];

fn find_key(table: &[(u16, Key)], code: u16) -> Option<Key> {
    table.iter().find(|(c, _)| *c == code).map(|(_, k)| *k)
}

fn find_code(table: &[(u16, Key)], key: Key) -> Option<u16> {
    table.iter().find(|(_, k)| *k == key).map(|(c, _)| *c)
}

/// macOS key code -> Key (unknown codes stay `Unknown`).
pub fn mac_to_key(code: u16) -> Key {
    find_key(MAC, code).unwrap_or(Key::Unknown(code as u32))
}

/// Key -> macOS key code. Raw `Unknown` codes only make sense between two Macs.
pub fn key_to_mac(key: Key, same_os: bool) -> Option<u16> {
    match key {
        Key::Unknown(c) if same_os => u16::try_from(c).ok(),
        Key::Unknown(_) => None,
        k => find_code(MAC, k),
    }
}

/// Low-level keyboard hook data -> Key. Generic Shift/Ctrl/Alt codes are split
/// into left/right with the scan code and the extended flag, and Enter with the
/// extended flag is the keypad Enter.
pub fn win_vk_to_key(vk: u32, scan: u32, extended: bool) -> Key {
    match vk {
        13 if extended => Key::KpReturn,
        16 => if scan == 0x36 { Key::ShiftRight } else { Key::ShiftLeft },
        17 => if extended { Key::ControlRight } else { Key::ControlLeft },
        18 => if extended { Key::AltGr } else { Key::Alt },
        // Some keyboards report right Ctrl/Alt as the left code with the extended flag.
        162 if extended => Key::ControlRight,
        164 if extended => Key::AltGr,
        v => u16::try_from(v).ok().and_then(|c| find_key(WIN, c)).unwrap_or(Key::Unknown(v)),
    }
}

/// Key -> (Windows virtual key, needs EXTENDEDKEY flag).
pub fn key_to_win(key: Key, same_os: bool) -> Option<(u16, bool)> {
    let vk = match key {
        Key::KpReturn => return Some((13, true)),
        Key::Unknown(c) if same_os => u16::try_from(c).ok()?,
        Key::Unknown(_) => return None,
        k => find_code(WIN, k)?,
    };
    // Right Alt/Ctrl, Insert/Delete/Home/End/PgUp/PgDn, arrows, NumLock,
    // keypad divide, PrintScreen, Windows keys, Apps key.
    let extended = matches!(vk, 165 | 163 | 45 | 46 | 36 | 35 | 33 | 34 | 37..=40 | 144 | 111 | 44 | 91 | 92 | 93);
    Some((vk, extended))
}

/// Linux key code -> Key (unknown codes stay `Unknown`).
pub fn linux_to_key(code: u16) -> Key {
    find_key(LINUX, code).unwrap_or(Key::Unknown(code as u32))
}

/// Key -> Linux key code. Raw `Unknown` codes only make sense between two Linux computers.
pub fn key_to_linux(key: Key, same_os: bool) -> Option<u16> {
    match key {
        Key::Unknown(c) if same_os => u16::try_from(c).ok(),
        Key::Unknown(_) => None,
        k => find_code(LINUX, k),
    }
}

/// Ctrl and Cmd change places between a Mac and a PC (Windows or Linux), so the
/// shortcut keys stay where the fingers expect them. `os` values as `std::env::consts::OS`.
pub fn swap_needed(this_os: &str, other_os: &str) -> bool {
    this_os != other_os && (this_os == "macos" || other_os == "macos")
}

/// So Ctrl+C on Windows becomes Cmd+C on the Mac (and back).
pub fn swap_ctrl_cmd(key: Key) -> Key {
    match key {
        Key::ControlLeft => Key::MetaLeft,
        Key::MetaLeft => Key::ControlLeft,
        Key::ControlRight => Key::MetaRight,
        Key::MetaRight => Key::ControlRight,
        k => k,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_duplicates(table: &[(u16, Key)]) {
        for (i, (c, k)) in table.iter().enumerate() {
            for (c2, k2) in &table[i + 1..] {
                assert_ne!(c, c2, "duplicate code {c}");
                assert_ne!(k, k2, "duplicate key {k:?}");
            }
        }
    }

    #[test]
    fn tables_are_one_to_one() {
        no_duplicates(MAC);
        no_duplicates(WIN);
        no_duplicates(LINUX);
    }

    #[test]
    fn every_windows_key_reaches_a_mac_and_back() {
        for (_, k) in WIN {
            assert!(key_to_mac(*k, false).is_some(), "{k:?} has no mac code");
        }
        for (_, k) in MAC {
            if *k != Key::Function {
                assert!(key_to_win(*k, false).is_some(), "{k:?} has no windows code");
            }
        }
    }

    #[test]
    fn every_key_reaches_linux_and_back() {
        for (_, k) in WIN.iter().chain(MAC) {
            assert!(key_to_linux(*k, false).is_some(), "{k:?} has no linux code");
        }
        for (_, k) in LINUX {
            assert!(key_to_mac(*k, false).is_some(), "{k:?} has no mac code");
            if *k != Key::Function {
                assert!(key_to_win(*k, false).is_some(), "{k:?} has no windows code");
            }
        }
        assert_eq!(linux_to_key(30), Key::KeyA);
        assert_eq!(linux_to_key(999), Key::Unknown(999));
        assert_eq!(key_to_linux(Key::Unknown(999), true), Some(999));
        assert_eq!(key_to_linux(Key::Unknown(999), false), None);
    }

    #[test]
    fn windows_hook_keys() {
        assert_eq!(win_vk_to_key(13, 0x1c, false), Key::Return);
        assert_eq!(win_vk_to_key(13, 0x1c, true), Key::KpReturn);
        assert_eq!(win_vk_to_key(17, 0x1d, true), Key::ControlRight);
        assert_eq!(win_vk_to_key(17, 0x1d, false), Key::ControlLeft);
        assert_eq!(win_vk_to_key(18, 0x38, true), Key::AltGr);
        assert_eq!(win_vk_to_key(163, 0x1d, true), Key::ControlRight);
        assert_eq!(win_vk_to_key(165, 0x38, true), Key::AltGr);
        assert_eq!(win_vk_to_key(16, 0x36, false), Key::ShiftRight);
        assert_eq!(win_vk_to_key(92, 0x5c, true), Key::MetaRight);
        assert_eq!(win_vk_to_key(255, 0, false), Key::Unknown(255));
    }

    #[test]
    fn swaps() {
        assert!(swap_needed("windows", "macos") && swap_needed("macos", "linux"));
        assert!(!swap_needed("windows", "linux") && !swap_needed("macos", "macos"));
        assert_eq!(swap_ctrl_cmd(Key::ControlLeft), Key::MetaLeft);
        assert_eq!(swap_ctrl_cmd(swap_ctrl_cmd(Key::MetaRight)), Key::MetaRight);
        assert_eq!(key_to_win(Key::Unknown(200), false), None);
        assert_eq!(key_to_win(Key::Unknown(200), true), Some((200, false)));
    }
}
