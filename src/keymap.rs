//! Key code tables. `rdev::Key` is the common language on the wire.
//! Tables are taken from rdev 0.5.3 (MIT) and extended with the keys it lacks.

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

/// Fill the gaps of rdev's Windows table (e.g. right Windows key).
pub fn normalize_win(key: Key) -> Key {
    match key {
        Key::Unknown(c) => u16::try_from(c)
            .ok()
            .and_then(|c| find_key(WIN, c))
            .unwrap_or(key),
        k => k,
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
    fn swaps() {
        assert_eq!(swap_ctrl_cmd(Key::ControlLeft), Key::MetaLeft);
        assert_eq!(swap_ctrl_cmd(swap_ctrl_cmd(Key::MetaRight)), Key::MetaRight);
        assert_eq!(normalize_win(Key::Unknown(92)), Key::MetaRight);
        assert_eq!(key_to_win(Key::Unknown(200), false), None);
        assert_eq!(key_to_win(Key::Unknown(200), true), Some((200, false)));
    }
}
