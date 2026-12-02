//! Настройки пользователя.

use crate::json::Json;
use crate::memory::{MemoryMode, Policy};
use crate::update;

pub const WALLPAPERS: [&str; 9] = [
    "aurora", "dawn", "ocean", "forest", "dusk", "graphite", "solid", "custom", "windows",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub theme: String,
    pub accent: String,
    pub wallpaper: String,
    pub solid_color: String,
    pub wallpaper_dim: u32,
    /// Растёт при загрузке своей картинки, чтобы интерфейс не брал старую из кэша.
    pub wallpaper_rev: u32,
    pub slideshow: bool,
    pub slideshow_minutes: u32,
    pub animations: String,
    pub compact: bool,
    pub bookmarks_bar: bool,
    pub show_clock: bool,
    pub show_shortcuts: bool,
    pub show_memory: bool,
    pub memory_mode: MemoryMode,
    /// 0 = как задано режимом.
    pub suspend_minutes: u32,
    pub discard_minutes: u32,
    pub max_loaded_tabs: u32,
    /// Сайты, которые никогда не усыпляются.
    pub never_sleep: Vec<String>,
    pub tracking: String,
    pub search: String,
    pub restore_session: bool,
    pub clear_history_on_exit: bool,
    /// Проверять наличие новой версии самому.
    pub auto_update: bool,
    /// Откуда брать обновления: "владелец/имя" на GitHub. Пусто — нигде.
    pub update_repo: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: "system".into(),
            accent: "amber".into(),
            wallpaper: "aurora".into(),
            solid_color: "#26324a".into(),
            wallpaper_dim: 0,
            wallpaper_rev: 0,
            slideshow: false,
            slideshow_minutes: 10,
            animations: "smooth".into(),
            compact: false,
            bookmarks_bar: false,
            show_clock: true,
            show_shortcuts: true,
            show_memory: true,
            memory_mode: MemoryMode::Balance,
            suspend_minutes: 0,
            discard_minutes: 0,
            max_loaded_tabs: 0,
            never_sleep: Vec::new(),
            tracking: "balanced".into(),
            search: "google".into(),
            restore_session: true,
            clear_history_on_exit: false,
            auto_update: true,
            update_repo: update::DEFAULT_REPO.into(),
        }
    }
}

fn choice(target: &mut String, value: &Json, allowed: &[&str]) -> bool {
    match value.as_str() {
        Some(v) if allowed.contains(&v) => {
            *target = v.to_string();
            true
        }
        _ => false,
    }
}

fn boolean(target: &mut bool, value: &Json) -> bool {
    value.as_bool().map(|v| *target = v).is_some()
}

fn number(target: &mut u32, value: &Json, min: u32, max: u32) -> bool {
    match value.as_u64() {
        Some(v) if (u64::from(min)..=u64::from(max)).contains(&v) => {
            *target = v as u32;
            true
        }
        _ => false,
    }
}

fn is_color(text: &str) -> bool {
    text.len() == 7 && text.starts_with('#') && text[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// "https://www.YouTube.com/watch" -> "youtube.com"
fn clean_domain(text: &str) -> Option<String> {
    let text = text.trim().to_lowercase();
    let text = text.split_once("://").map_or(text.as_str(), |(_, rest)| rest);
    let text = text.split(['/', '?', '#', ':']).next()?;
    let text = text.strip_prefix("www.").unwrap_or(text);
    (!text.is_empty() && !text.contains(char::is_whitespace)).then(|| text.to_string())
}

impl Settings {
    /// Режим памяти плюс ручные поправки из расширенных настроек.
    pub fn policy(&self) -> Policy {
        let mut policy = self.memory_mode.policy();
        if self.suspend_minutes > 0 {
            policy.suspend_after = Some(u64::from(self.suspend_minutes) * 60);
        }
        if self.discard_minutes > 0 {
            policy.discard_after = Some(u64::from(self.discard_minutes) * 60);
        }
        if self.max_loaded_tabs > 0 {
            policy.max_loaded = Some(self.max_loaded_tabs as usize);
        }
        policy
    }

    /// Меняет одну настройку. Неверное значение отклоняется.
    pub fn set(&mut self, key: &str, value: &Json) -> bool {
        match key {
            "theme" => choice(&mut self.theme, value, &["system", "light", "dark"]),
            "accent" => choice(
                &mut self.accent,
                value,
                &["amber", "violet", "mint", "sky", "coral"],
            ),
            "wallpaper" => choice(&mut self.wallpaper, value, &WALLPAPERS),
            "solidColor" => match value.as_str() {
                Some(color) if is_color(color) => {
                    self.solid_color = color.to_string();
                    true
                }
                _ => false,
            },
            "wallpaperDim" => number(&mut self.wallpaper_dim, value, 0, 70),
            "wallpaperRev" => number(&mut self.wallpaper_rev, value, 0, u32::MAX),
            "slideshow" => boolean(&mut self.slideshow, value),
            "slideshowMinutes" => number(&mut self.slideshow_minutes, value, 1, 1440),
            "animations" => choice(&mut self.animations, value, &["smooth", "fast", "off"]),
            "compact" => boolean(&mut self.compact, value),
            "bookmarksBar" => boolean(&mut self.bookmarks_bar, value),
            "showClock" => boolean(&mut self.show_clock, value),
            "showShortcuts" => boolean(&mut self.show_shortcuts, value),
            "showMemory" => boolean(&mut self.show_memory, value),
            "memoryMode" => value
                .as_str()
                .and_then(MemoryMode::parse)
                .map(|mode| self.memory_mode = mode)
                .is_some(),
            "suspendMinutes" => number(&mut self.suspend_minutes, value, 0, 1440),
            "discardMinutes" => number(&mut self.discard_minutes, value, 0, 1440),
            "maxLoadedTabs" => number(&mut self.max_loaded_tabs, value, 0, 100),
            "neverSleep" => {
                let Json::Arr(items) = value else {
                    return false;
                };
                let mut domains: Vec<String> = items
                    .iter()
                    .filter_map(Json::as_str)
                    .filter_map(clean_domain)
                    .take(200)
                    .collect();
                domains.sort();
                domains.dedup();
                self.never_sleep = domains;
                true
            }
            "tracking" => choice(
                &mut self.tracking,
                value,
                &["off", "basic", "balanced", "strict"],
            ),
            "search" => choice(
                &mut self.search,
                value,
                &["google", "yandex", "duckduckgo", "bing"],
            ),
            "restoreSession" => boolean(&mut self.restore_session, value),
            "clearHistoryOnExit" => boolean(&mut self.clear_history_on_exit, value),
            "autoUpdate" => boolean(&mut self.auto_update, value),
            "updateRepo" => match value.as_str() {
                Some(text) if text.trim().is_empty() => {
                    self.update_repo.clear();
                    true
                }
                Some(text) => update::clean_repo(text)
                    .map(|repo| self.update_repo = repo)
                    .is_some(),
                None => false,
            },
            _ => false,
        }
    }

    pub fn to_json(&self) -> Json {
        Json::obj([
            ("theme", self.theme.as_str().into()),
            ("accent", self.accent.as_str().into()),
            ("wallpaper", self.wallpaper.as_str().into()),
            ("solidColor", self.solid_color.as_str().into()),
            ("wallpaperDim", self.wallpaper_dim.into()),
            ("wallpaperRev", self.wallpaper_rev.into()),
            ("slideshow", self.slideshow.into()),
            ("slideshowMinutes", self.slideshow_minutes.into()),
            ("animations", self.animations.as_str().into()),
            ("compact", self.compact.into()),
            ("bookmarksBar", self.bookmarks_bar.into()),
            ("showClock", self.show_clock.into()),
            ("showShortcuts", self.show_shortcuts.into()),
            ("showMemory", self.show_memory.into()),
            ("memoryMode", self.memory_mode.as_str().into()),
            ("suspendMinutes", self.suspend_minutes.into()),
            ("discardMinutes", self.discard_minutes.into()),
            ("maxLoadedTabs", self.max_loaded_tabs.into()),
            (
                "neverSleep",
                self.never_sleep.iter().map(|d| Json::from(d.as_str())).collect(),
            ),
            ("tracking", self.tracking.as_str().into()),
            ("search", self.search.as_str().into()),
            ("restoreSession", self.restore_session.into()),
            ("clearHistoryOnExit", self.clear_history_on_exit.into()),
            ("autoUpdate", self.auto_update.into()),
            ("updateRepo", self.update_repo.as_str().into()),
        ])
    }

    /// Незнакомые и испорченные поля молча заменяются значениями по умолчанию.
    pub fn from_json(json: &Json) -> Self {
        let mut settings = Settings::default();
        if let Json::Obj(pairs) = json {
            for (key, value) in pairs {
                settings.set(key, value);
            }
        }
        settings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_validation() {
        let mut s = Settings::default();
        assert!(s.set("theme", &"dark".into()));
        assert!(!s.set("theme", &"neon".into()));
        assert!(!s.set("solidColor", &"red;}".into()));
        assert!(!s.set("wallpaperDim", &Json::Num(99.0)));
        let list: Json = ["https://www.YouTube.com/x", " ", "mail.ru"]
            .iter()
            .map(|d| Json::from(*d))
            .collect();
        assert!(s.set("neverSleep", &list));
        assert_eq!(s.never_sleep, ["mail.ru", "youtube.com"]);
        let back = Settings::from_json(&Json::parse(&s.to_json().to_string()).unwrap());
        assert_eq!(back, s);
    }

    #[test]
    fn update_settings_are_validated() {
        let mut s = Settings::default();
        assert!(s.auto_update);
        assert!(s.set("updateRepo", &"https://github.com/ivan/lumi/releases".into()));
        assert_eq!(s.update_repo, "ivan/lumi");
        assert!(!s.set("updateRepo", &"не репозиторий".into()));
        assert!(!s.set("updateRepo", &Json::Num(1.0)));
        assert_eq!(s.update_repo, "ivan/lumi");
        assert!(s.set("updateRepo", &"  ".into()));
        assert_eq!(s.update_repo, "");
        assert!(s.set("autoUpdate", &Json::Bool(false)));
        assert!(!s.auto_update);
    }

    #[test]
    fn manual_overrides_win() {
        let s = Settings {
            suspend_minutes: 2,
            max_loaded_tabs: 4,
            ..Settings::default()
        };
        assert_eq!(s.policy().suspend_after, Some(120));
        assert_eq!(s.policy().max_loaded, Some(4));
    }
}
