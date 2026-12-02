//! Горячие клавиши, нажатые внутри сайта (коды виртуальных клавиш Windows).
//!
//! Всё, чего здесь нет (Ctrl+F, Ctrl+P, Ctrl+плюс/минус, F5, F12), обрабатывает
//! сам WebView2.

pub fn shortcut(vk: u32, ctrl: bool, shift: bool, alt: bool) -> Option<&'static str> {
    // Ctrl+Alt — это AltGr на многих раскладках, не перехватываем.
    if ctrl && alt {
        return None;
    }
    if alt {
        return match vk {
            0x25 => Some("back"),
            0x27 => Some("forward"),
            0x44 => Some("focusAddress"),
            _ => None,
        };
    }
    if !ctrl {
        return match vk {
            0x75 => Some("focusAddress"), // F6
            0x7A => Some("fullscreen"),   // F11
            _ => None,
        };
    }
    Some(match (vk, shift) {
        (0x54, false) | (0x4E, false) => "newTab", // T, N
        (0x54, true) => "reopen",
        (0x4E, true) => "newPrivate",
        (0x57, false) | (0x73, false) => "closeTab", // W, F4
        (0x09, false) | (0x22, false) => "nextTab",  // Tab, PageDown
        (0x09, true) | (0x21, false) => "prevTab",
        (0x31, false) => "tab1",
        (0x32, false) => "tab2",
        (0x33, false) => "tab3",
        (0x34, false) => "tab4",
        (0x35, false) => "tab5",
        (0x36, false) => "tab6",
        (0x37, false) => "tab7",
        (0x38, false) => "tab8",
        (0x39, false) => "lastTab",
        (0x4C, false) => "focusAddress", // L
        (0x44, false) => "bookmark",     // D
        (0x48, false) => "history",      // H
        (0x4F, true) => "bookmarks",     // Shift+O
        (0x42, true) => "bookmarksBar",  // Shift+B
        (0x4A, false) => "downloads",    // J
        (0xBC, false) => "settings",     // запятая
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::shortcut;

    #[test]
    fn mapping() {
        assert_eq!(shortcut(0x54, true, false, false), Some("newTab"));
        assert_eq!(shortcut(0x54, true, true, false), Some("reopen"));
        assert_eq!(shortcut(0x25, false, false, true), Some("back"));
        assert_eq!(shortcut(0x54, true, false, true), None);
        assert_eq!(shortcut(0x43, true, false, false), None); // Ctrl+C остаётся сайту
        assert_eq!(shortcut(0x54, false, false, false), None);
    }
}
