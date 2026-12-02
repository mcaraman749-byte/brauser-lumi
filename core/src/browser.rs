//! Управление браузером: принимает события, возвращает действия для оболочки.

use crate::base64;
use crate::json::Json;
use crate::memory::{self, Action, Candidate};
use crate::settings::Settings;
use crate::store::{self, Bookmarks, History};
use crate::tabs::{Life, Tab, TabId};
use crate::update::{self, Release, UpdateEvent};
use crate::urls;

/// Высота вкладок и адресной строки до первого сообщения интерфейса.
const DEFAULT_TOP: f64 = 88.0;
/// Рамка по краям окна, за которую его растягивают мышью.
const FRAME: f64 = 4.0;
const CLOSED_LIMIT: usize = 25;
const WALLPAPER_LIMIT: usize = 12 * 1024 * 1024;
/// Как часто искать новую версию, секунды.
const UPDATE_EVERY: u64 = 6 * 60 * 60;

/// Время приходит снаружи, чтобы логику можно было проверить тестами.
#[derive(Debug, Clone, Copy, Default)]
pub struct Clock {
    /// Секунды с запуска (для таймеров).
    pub mono: u64,
    /// Секунды с 1970 года (для истории).
    pub unix: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WindowAction {
    Minimize,
    ToggleMaximize,
    Drag,
    /// "n", "s", "e", "w", "ne", "nw", "se", "sw"
    Resize(String),
    Close,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MenuItem {
    /// Пустая строка — разделитель.
    pub action: &'static str,
    pub label: &'static str,
}

/// Что должна сделать оболочка. Действия выполняются по порядку.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Создать скрытый WebView2 и открыть в нём адрес.
    Create { id: TabId, url: String, private: bool },
    Destroy { id: TabId },
    /// Показать страницу (разбудив, если спала).
    Show { id: TabId },
    Hide { id: TabId, low_memory: bool },
    Suspend { id: TabId },
    Navigate { id: TabId, url: String },
    GoBack { id: TabId },
    GoForward { id: TabId },
    Reload { id: TabId },
    Stop { id: TabId },
    SetMuted { id: TabId, muted: bool },
    FocusContent { id: TabId },
    FocusUi,
    /// Вызвать `window.lumi.<name>(<json>)` в интерфейсе.
    CallUi { name: &'static str, json: String },
    Window(WindowAction),
    Fullscreen(bool),
    /// Пересчитать размеры страницы.
    Layout,
    ApplyTheme,
    ApplyTracking,
    TabMenu { id: TabId, items: Vec<MenuItem> },
    Print { id: TabId },
    DevTools { id: TabId },
    Downloads,
    ClearSiteData,
    SaveWallpaper(Vec<u8>),
    /// Вернуть системе память, которую процессы движка держат без нужды.
    TrimMemory,
    /// Спросить у GitHub последний выпуск. Ответ приходит как `UpdateEvent`.
    CheckUpdate { repo: String },
    /// Скачать, проверить и поставить выпуск, затем перезапустить Lumi.
    /// Если не вышло, оболочка присылает `UpdateEvent::Failed`.
    InstallUpdate(Release),
}

/// Что произошло на странице.
#[derive(Debug, Clone, PartialEq)]
pub enum TabEvent {
    Title(String),
    Url(String),
    Loading(bool),
    History { back: bool, forward: bool },
    Favicon(String),
    Audio(bool),
    Fullscreen(bool),
    SuspendFailed,
    /// WebView2 для вкладки не создался.
    CreateFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Phase {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Installing,
}

/// Состояние обновления. «Есть новая версия» — это `release`, найденный
/// и более новый, чем запущенный.
#[derive(Debug, Default)]
struct Updates {
    phase: Phase,
    release: Option<Release>,
    error: Option<String>,
    last_check: Option<u64>,
}

#[derive(Debug)]
struct Closed {
    url: String,
    title: String,
    pinned: bool,
    index: usize,
}

#[derive(Debug, Default)]
struct Unsaved {
    settings: bool,
    history: bool,
    bookmarks: bool,
    session: bool,
}

pub struct Browser {
    pub settings: Settings,
    history: History,
    bookmarks: Bookmarks,
    tabs: Vec<Tab>,
    active: TabId,
    next_id: TabId,
    closed: Vec<Closed>,
    /// Вкладка, чей WebView2 сейчас на экране.
    shown: Option<TabId>,
    /// Отступы страницы сверху и справа в пикселях CSS.
    layout: (f64, f64),
    maximized: bool,
    minimized: bool,
    fullscreen: bool,
    /// Полный экран включила сама страница (например, видео).
    page_fullscreen: bool,
    memory_mb: Option<u64>,
    ui_dirty: bool,
    unsaved: Unsaved,
    updates: Updates,
    /// Первый запуск после обновления: вкладки возвращаются, что бы ни стояло в настройках.
    restore_once: bool,
}

/// Адреса, которые можно открывать из сохранённых списков и интерфейса.
fn is_openable(url: &str) -> bool {
    urls::is_http(url)
        || urls::is_internal(url)
        || ["file://", "view-source:", "about:"]
            .iter()
            .any(|prefix| url.starts_with(prefix))
}

fn focus_address(fx: &mut Vec<Effect>) {
    fx.push(Effect::FocusUi);
    fx.push(Effect::CallUi {
        name: "focusAddress",
        json: "null".to_string(),
    });
}

impl Browser {
    pub fn new(settings: Settings, bookmarks: Bookmarks, history: History) -> Self {
        Browser {
            settings,
            history,
            bookmarks,
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            closed: Vec::new(),
            shown: None,
            layout: (DEFAULT_TOP, 0.0),
            maximized: false,
            minimized: false,
            fullscreen: false,
            page_fullscreen: false,
            memory_mb: None,
            ui_dirty: true,
            unsaved: Unsaved::default(),
            updates: Updates::default(),
            restore_once: false,
        }
    }

    /// Собирает браузер из содержимого сохранённых файлов.
    pub fn from_files(settings: Option<&str>, bookmarks: Option<&str>, history: Option<&str>) -> Self {
        let parse = |text: Option<&str>| text.and_then(Json::parse).unwrap_or(Json::Null);
        Browser::new(
            Settings::from_json(&parse(settings)),
            Bookmarks::from_json(&parse(bookmarks)),
            History::from_json(&parse(history)),
        )
    }

    /// Восстанавливает прошлую сессию. Загружается только активная вкладка,
    /// остальные ждут, пока на них переключатся.
    pub fn start(&mut self, session: Option<&str>, open: Option<&str>, clock: Clock) -> Vec<Effect> {
        let mut fx = Vec::new();
        let mut wanted = None;
        let restore = self.settings.restore_session || std::mem::take(&mut self.restore_once);
        if let Some(session) = session.and_then(Json::parse) {
            let active = session.int("active").unwrap_or(0) as usize;
            let saved = session.get("tabs").map(Json::items).unwrap_or(&[]);
            for (index, item) in saved.iter().enumerate() {
                let url = item.str("url");
                let pinned = item.flag("pinned");
                if !is_openable(url) || !(restore || pinned) {
                    continue;
                }
                let id = self.insert_tab(url, self.tabs.len());
                if let Some(tab) = self.tab_mut(id) {
                    tab.pinned = pinned;
                    tab.favicon = item.str("favicon").to_string();
                    if !item.str("title").is_empty() {
                        tab.title = item.str("title").to_string();
                    }
                    tab.hidden_since = clock.mono;
                }
                if index == active {
                    wanted = Some(id);
                }
            }
        }

        let requested = open.and_then(|input| urls::resolve(input, &self.settings.search));
        if let Some(url) = requested {
            self.open_tab(&url, false, false, None, clock, &mut fx);
        } else if self.tabs.is_empty() || !restore {
            self.open_tab(urls::NEW_TAB, false, false, None, clock, &mut fx);
        } else {
            let id = wanted.unwrap_or(self.tabs[0].id);
            self.activate(id, clock, &mut fx);
        }
        self.changed();
        fx
    }

    // ───────────── доступ для оболочки ─────────────

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn active_id(&self) -> TabId {
        self.active
    }

    /// Вкладка, чья страница сейчас на экране (None на внутренних страницах).
    pub fn visible(&self) -> Option<TabId> {
        self.shown
    }

    /// Где должна стоять страница: x, y, ширина, высота в физических пикселях.
    pub fn content_rect(&self, width: u32, height: u32, scale: f64) -> (i32, i32, u32, u32) {
        if self.fullscreen {
            return (0, 0, width.max(1), height.max(1));
        }
        let px = |value: f64| (value * scale).round().max(0.0) as u32;
        let frame = if self.maximized { 0 } else { px(FRAME) };
        let top = px(self.layout.0);
        let right = px(self.layout.1);
        (
            frame as i32,
            top as i32,
            width.saturating_sub(frame * 2 + right).max(1),
            height.saturating_sub(top + frame).max(1),
        )
    }

    pub fn set_memory_usage(&mut self, megabytes: u64) {
        if self.memory_mb != Some(megabytes) {
            self.memory_mb = Some(megabytes);
            self.ui_dirty = true;
        }
    }

    /// Нужно ли заново отправить состояние в интерфейс.
    pub fn take_ui_dirty(&mut self) -> bool {
        std::mem::take(&mut self.ui_dirty)
    }

    /// Файлы, которые изменились с прошлого вызова: (имя, содержимое).
    pub fn take_unsaved(&mut self) -> Vec<(&'static str, String)> {
        let changed = std::mem::take(&mut self.unsaved);
        let mut files = Vec::new();
        if changed.settings {
            files.push(("settings.json", self.settings.to_json().to_string()));
        }
        if changed.history {
            files.push(("history.json", self.history.to_json().to_string()));
        }
        if changed.bookmarks {
            files.push(("bookmarks.json", self.bookmarks.to_json().to_string()));
        }
        if changed.session {
            files.push(("session.json", self.session_json()));
        }
        files
    }

    /// Последнее сохранение перед выходом.
    pub fn shutdown(&mut self) -> Vec<(&'static str, String)> {
        if self.settings.clear_history_on_exit {
            self.history.clear();
            self.unsaved.history = true;
        }
        self.unsaved.session = true;
        self.take_unsaved()
    }

    /// Сохранение перед перезапуском для обновления: история не стирается,
    /// даже если выбрано «очищать при выходе».
    pub fn save_for_restart(&mut self) -> Vec<(&'static str, String)> {
        self.unsaved.session = true;
        self.take_unsaved()
    }

    /// Следующий `start` вернёт вкладки, даже если восстановление выключено.
    pub fn restore_once(&mut self) {
        self.restore_once = true;
    }

    pub fn session_json(&self) -> String {
        let saved: Vec<&Tab> = self.tabs.iter().filter(|t| !t.private).collect();
        let active = saved
            .iter()
            .position(|t| t.id == self.active)
            .unwrap_or(saved.len().saturating_sub(1));
        let tabs: Json = saved
            .iter()
            .map(|t| {
                Json::obj([
                    ("url", t.url.as_str().into()),
                    ("title", t.title.as_str().into()),
                    ("favicon", t.favicon.as_str().into()),
                    ("pinned", t.pinned.into()),
                ])
            })
            .collect();
        Json::obj([("active", active.into()), ("tabs", tabs)]).to_string()
    }

    /// Всё, что рисует интерфейс.
    pub fn state_json(&self) -> String {
        let tabs: Json = self
            .tabs
            .iter()
            .map(|t| {
                let sleep = match t.life {
                    Life::Suspended if t.is_web() => "suspended",
                    Life::Unloaded if t.is_web() => "unloaded",
                    _ => "live",
                };
                Json::obj([
                    ("id", t.id.into()),
                    ("title", t.title.as_str().into()),
                    ("url", t.url.as_str().into()),
                    ("favicon", t.favicon.as_str().into()),
                    ("pinned", t.pinned.into()),
                    ("private", t.private.into()),
                    ("loading", (t.loading && t.has_view()).into()),
                    ("audible", t.audible.into()),
                    ("muted", t.muted.into()),
                    ("sleep", sleep.into()),
                ])
            })
            .collect();

        let active = self.tab(self.active);
        let can_back = active.is_some_and(|t| t.is_web() && (t.can_back || t.back_page.is_some()));
        let can_forward = active.is_some_and(|t| {
            if t.is_web() {
                t.can_forward
            } else {
                t.forward_url.is_some()
            }
        });
        let bookmarked = active.is_some_and(|t| self.bookmarks.contains(&t.url));

        let top = self.history.top_sites(60);
        let mut completions: Vec<String> = Vec::new();
        let bookmarked_hosts = self.bookmarks.items().iter().filter_map(|b| urls::host(&b.url));
        let visited_hosts = top.iter().filter_map(|s| urls::host(&s.url));
        for host in bookmarked_hosts.chain(visited_hosts) {
            let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
            if !completions.contains(&host) {
                completions.push(host);
            }
        }
        completions.truncate(80);

        let count = |life: Life| self.tabs.iter().filter(|t| t.is_web() && t.life == life).count();

        Json::obj([
            ("tabs", tabs),
            ("active", self.active.into()),
            ("canBack", can_back.into()),
            ("canForward", can_forward.into()),
            ("bookmarked", bookmarked.into()),
            (
                "bookmarks",
                self.bookmarks.items().iter().map(store::site_json).collect(),
            ),
            ("topSites", top.iter().take(8).map(store::site_json).collect()),
            (
                "completions",
                completions.into_iter().map(Json::from).collect(),
            ),
            ("settings", self.settings.to_json()),
            (
                "memory",
                Json::obj([
                    ("used", self.memory_mb.map_or(Json::Null, Json::from)),
                    ("live", count(Life::Live).into()),
                    ("suspended", count(Life::Suspended).into()),
                    ("unloaded", count(Life::Unloaded).into()),
                ]),
            ),
            (
                "window",
                Json::obj([
                    ("maximized", self.maximized.into()),
                    ("fullscreen", self.fullscreen.into()),
                ]),
            ),
            ("canReopen", (!self.closed.is_empty()).into()),
            ("update", self.update_json()),
        ])
        .to_string()
    }

    fn update_json(&self) -> Json {
        let up = &self.updates;
        let state = match (up.phase, &up.release) {
            (Phase::Installing, _) => "installing",
            (_, Some(_)) => "available",
            (Phase::Checking, None) => "checking",
            (Phase::UpToDate, None) => "uptodate",
            (Phase::Idle, None) if up.error.is_some() => "failed",
            _ => "idle",
        };
        let text = |value: Option<&str>| value.map_or(Json::Null, Json::from);
        Json::obj([
            ("state", state.into()),
            ("current", update::VERSION.into()),
            ("latest", text(up.release.as_ref().map(|r| r.version.as_str()))),
            ("notes", text(up.release.as_ref().map(|r| r.notes.as_str()))),
            ("error", text(up.error.as_deref())),
        ])
    }

    // ───────────── события ─────────────

    /// Сообщение из интерфейса (JSON).
    pub fn ui_message(&mut self, raw: &str, clock: Clock) -> Vec<Effect> {
        let mut fx = Vec::new();
        let Some(msg) = Json::parse(raw) else {
            return fx;
        };
        let id = msg
            .int("id")
            .and_then(|v| TabId::try_from(v).ok())
            .unwrap_or(0);

        match msg.str("type") {
            // Интерфейс загрузился. Всё, что просили у него раньше, повторяем.
            "ready" => {
                fx.push(Effect::Layout);
                match self.tab(self.active) {
                    Some(tab) if tab.url == urls::NEW_TAB => focus_address(&mut fx),
                    _ if self.shown.is_none() => fx.push(Effect::FocusUi),
                    _ => {}
                }
            }
            "command" => self.run(msg.str("name"), clock, &mut fx),
            "activate" => self.activate(id, clock, &mut fx),
            "close" => self.close(id, clock, &mut fx),
            "move" => {
                if let Some(to) = msg.int("index") {
                    self.move_tab(id, to as usize);
                }
            }
            "mute" => self.toggle_mute(id, &mut fx),
            "tabAction" => self.tab_action(id, msg.str("action"), clock, &mut fx),
            "navigate" => {
                if let Some(url) = urls::resolve(msg.str("input"), &self.settings.search) {
                    match url.strip_prefix("lumi://") {
                        Some(page) if url != urls::NEW_TAB => self.open_page(page, clock, &mut fx),
                        _ => self.navigate_tab(self.active, &url, clock, &mut fx),
                    }
                }
            }
            "open" => {
                let url = msg.str("url");
                if is_openable(url) {
                    if msg.flag("newTab") {
                        let private = self.tab(self.active).is_some_and(|t| t.private);
                        let background = msg.flag("background");
                        self.open_tab(url, private, background, None, clock, &mut fx);
                    } else {
                        self.navigate_tab(self.active, url, clock, &mut fx);
                    }
                }
            }
            "removeBookmark" => {
                self.bookmarks.remove(msg.str("url"));
                self.unsaved.bookmarks = true;
            }
            "setSetting" => {
                if let Some(value) = msg.get("value") {
                    self.set_setting(msg.str("key"), value, clock, &mut fx);
                }
            }
            "getHistory" => {
                let list: Json = self
                    .history
                    .search(msg.str("query"), 400)
                    .into_iter()
                    .map(store::visit_json)
                    .collect();
                fx.push(Effect::CallUi {
                    name: "history",
                    json: list.to_string(),
                });
                return fx;
            }
            "removeHistory" => {
                self.history
                    .remove(msg.str("url"), msg.int("time").unwrap_or(0));
                self.unsaved.history = true;
            }
            "clearData" => {
                if msg.flag("history") {
                    self.history.clear();
                    self.closed.clear();
                    self.unsaved.history = true;
                }
                if msg.flag("siteData") {
                    fx.push(Effect::ClearSiteData);
                }
            }
            "uploadWallpaper" => self.upload_wallpaper(msg.str("data"), &mut fx),
            "tabMenu" => {
                let items = self.menu_items(id);
                if !items.is_empty() {
                    fx.push(Effect::TabMenu { id, items });
                }
                return fx;
            }
            "layout" => {
                self.set_layout(msg.num("top"), msg.num("right"), &mut fx);
                return fx;
            }
            "window" => {
                let action = match msg.str("action") {
                    "minimize" => WindowAction::Minimize,
                    "maximize" => WindowAction::ToggleMaximize,
                    "drag" => WindowAction::Drag,
                    "resize" => WindowAction::Resize(msg.str("edge").to_string()),
                    "close" => WindowAction::Close,
                    _ => return fx,
                };
                fx.push(Effect::Window(action));
                return fx;
            }
            _ => return fx,
        }
        self.changed();
        fx
    }

    /// Команда по горячей клавише или из меню.
    pub fn command(&mut self, name: &str, clock: Clock) -> Vec<Effect> {
        let mut fx = Vec::new();
        self.run(name, clock, &mut fx);
        self.changed();
        fx
    }

    /// Выбранный пункт контекстного меню вкладки.
    pub fn menu_action(&mut self, id: TabId, action: &str, clock: Clock) -> Vec<Effect> {
        let mut fx = Vec::new();
        self.tab_action(id, action, clock, &mut fx);
        self.changed();
        fx
    }

    /// Страница попросила открыть ссылку в новом окне — открываем вкладкой.
    pub fn new_window(&mut self, opener: TabId, url: &str, background: bool, clock: Clock) -> Vec<Effect> {
        let mut fx = Vec::new();
        // Сайтам нельзя открывать файлы и внутренние страницы браузера.
        if !(urls::is_http(url) || url.starts_with("about:blank")) {
            return fx;
        }
        let private = self.tab(opener).is_some_and(|t| t.private);
        self.open_tab(url, private, background, Some(opener), clock, &mut fx);
        self.changed();
        fx
    }

    /// Ссылка или запрос из другой программы (Lumi — браузер по умолчанию).
    pub fn open_external(&mut self, input: &str, clock: Clock) -> Vec<Effect> {
        let mut fx = Vec::new();
        let url = urls::resolve(input, &self.settings.search).filter(|url| is_openable(url));
        if let Some(url) = url {
            self.open_tab(&url, false, false, None, clock, &mut fx);
            self.changed();
        }
        fx
    }

    pub fn tab_event(&mut self, id: TabId, event: TabEvent, clock: Clock) -> Vec<Effect> {
        let mut fx = Vec::new();
        let active = self.active;
        // События от уже выгруженных вкладок игнорируются.
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id && t.has_view()) else {
            return fx;
        };
        match event {
            TabEvent::Title(title) => {
                if title.is_empty() || title == "about:blank" {
                    return fx;
                }
                if !tab.private {
                    self.history.set_title(&tab.url, &title);
                    self.unsaved.history = true;
                }
                tab.title = title;
            }
            TabEvent::Url(url) => {
                if urls::is_internal(&url) || (url == "about:blank" && tab.url != url) {
                    return fx;
                }
                if urls::host(&url) != urls::host(&tab.url) {
                    tab.favicon.clear();
                    tab.title = urls::host(&url).unwrap_or_else(|| url.clone());
                }
                tab.url = url;
                if !tab.private && urls::is_http(&tab.url) {
                    self.history.add(&tab.url, clock.unix);
                    self.unsaved.history = true;
                }
            }
            TabEvent::Loading(loading) => tab.loading = loading,
            TabEvent::History { back, forward } => {
                tab.can_back = back;
                tab.can_forward = forward;
            }
            TabEvent::Favicon(url) => {
                // В приватной вкладке значок не показываем: его загрузка
                // прошла бы через обычный профиль интерфейса.
                let allowed = !tab.private && (urls::is_http(&url) || url.starts_with("data:image/"));
                tab.favicon = if allowed { url } else { String::new() };
            }
            TabEvent::Audio(audible) => tab.audible = audible,
            TabEvent::SuspendFailed => {
                if tab.life == Life::Suspended {
                    tab.life = Life::Live;
                    tab.suspend_retry_at = clock.mono + 60;
                }
            }
            TabEvent::CreateFailed => {
                // Вкладка снова «выгружена»: переход на неё или «Обновить» повторит попытку.
                tab.life = Life::Unloaded;
                tab.loading = false;
                tab.audible = false;
                tab.can_back = false;
                tab.can_forward = false;
                if self.shown == Some(id) {
                    self.shown = None;
                    fx.push(Effect::FocusUi);
                }
            }
            TabEvent::Fullscreen(on) => {
                if id == active && on && !self.fullscreen {
                    self.fullscreen = true;
                    self.page_fullscreen = true;
                    fx.push(Effect::Fullscreen(true));
                    fx.push(Effect::Layout);
                } else if id == active && !on {
                    self.leave_page_fullscreen(&mut fx);
                }
            }
        }
        self.changed();
        fx
    }

    pub fn window_changed(&mut self, maximized: bool, minimized: bool, clock: Clock) -> Vec<Effect> {
        let mut fx = Vec::new();
        if minimized != self.minimized {
            self.minimized = minimized;
            // Свёрнутое окно: страница скрывается и отдаёт память.
            self.reconcile(clock, &mut fx);
            if minimized && self.settings.policy().low_memory_hidden {
                fx.push(Effect::TrimMemory);
            }
            if let Some(id) = self.shown {
                fx.push(Effect::Layout);
                fx.push(Effect::FocusContent { id });
            }
        }
        if !minimized && maximized != self.maximized {
            self.maximized = maximized;
            self.ui_dirty = true;
            fx.push(Effect::Layout);
        }
        fx
    }

    /// Вызывается каждые несколько секунд.
    pub fn tick(&mut self, clock: Clock) -> Vec<Effect> {
        let mut fx = Vec::new();
        self.apply_policy(clock, &mut fx);
        let due = self
            .updates
            .last_check
            .is_none_or(|at| clock.mono.saturating_sub(at) >= UPDATE_EVERY);
        if self.settings.auto_update && due {
            self.check_update(clock, false, &mut fx);
        }
        if !fx.is_empty() {
            self.changed();
        }
        fx
    }

    // ───────────── внутреннее ─────────────

    fn changed(&mut self) {
        self.ui_dirty = true;
        self.unsaved.session = true;
    }

    fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    fn pinned_count(&self) -> usize {
        self.tabs.iter().filter(|t| t.pinned).count()
    }

    fn is_excluded(&self, tab: &Tab) -> bool {
        urls::host(&tab.url).is_some_and(|host| {
            self.settings
                .never_sleep
                .iter()
                .any(|rule| urls::domain_matches(&host, rule))
        })
    }

    fn insert_tab(&mut self, url: &str, index: usize) -> TabId {
        let id = self.next_id;
        self.next_id += 1;
        let index = index.min(self.tabs.len());
        self.tabs.insert(index, Tab::new(id, url));
        id
    }

    #[allow(clippy::too_many_arguments)]
    fn open_tab(
        &mut self,
        url: &str,
        private: bool,
        background: bool,
        opener: Option<TabId>,
        clock: Clock,
        fx: &mut Vec<Effect>,
    ) -> TabId {
        // Ссылки встают сразу после родителя и его прошлых «детей».
        let index = opener
            .and_then(|parent| {
                self.tabs
                    .iter()
                    .rposition(|t| t.id == parent || t.opener == Some(parent))
            })
            .map_or(self.tabs.len(), |i| (i + 1).max(self.pinned_count()));
        let id = self.insert_tab(url, index);
        if let Some(tab) = self.tab_mut(id) {
            tab.private = private;
            tab.opener = opener;
            tab.hidden_since = clock.mono;
        }
        if !background {
            self.activate(id, clock, fx);
            if url == urls::NEW_TAB {
                focus_address(fx);
            }
        } else if !self.settings.policy().lazy_background {
            self.load(id, fx);
        }
        id
    }

    /// Создаёт WebView2 для вкладки, если его ещё нет.
    fn load(&mut self, id: TabId, fx: &mut Vec<Effect>) {
        let Some(tab) = self.tab_mut(id) else {
            return;
        };
        if !tab.is_web() || tab.life != Life::Unloaded {
            return;
        }
        tab.life = Life::Live;
        tab.loading = true;
        fx.push(Effect::Create {
            id,
            url: tab.url.clone(),
            private: tab.private,
        });
        if tab.muted {
            fx.push(Effect::SetMuted { id, muted: true });
        }
    }

    fn unload(&mut self, id: TabId, fx: &mut Vec<Effect>) {
        if self.shown == Some(id) {
            self.shown = None;
        }
        let Some(tab) = self.tab_mut(id) else {
            return;
        };
        if !tab.has_view() {
            return;
        }
        tab.life = Life::Unloaded;
        tab.loading = false;
        tab.audible = false;
        tab.can_back = false;
        tab.can_forward = false;
        fx.push(Effect::Destroy { id });
    }

    /// Единственное место, где решается, какая страница видна.
    fn reconcile(&mut self, clock: Clock, fx: &mut Vec<Effect>) {
        let minimized = self.minimized;
        let desired = self
            .tab(self.active)
            .filter(|t| t.has_view() && !minimized)
            .map(|t| t.id);
        if desired == self.shown {
            return;
        }
        let low = self.settings.policy().low_memory_hidden;
        if let Some(old) = self.shown.take() {
            if let Some(tab) = self.tab_mut(old) {
                tab.hidden_since = clock.mono;
                fx.push(Effect::Hide {
                    id: old,
                    low_memory: low && !tab.audible,
                });
            }
        }
        if let Some(new) = desired {
            if let Some(tab) = self.tab_mut(new) {
                tab.life = Life::Live;
            }
            fx.push(Effect::Show { id: new });
        }
        self.shown = desired;
    }

    fn leave_page_fullscreen(&mut self, fx: &mut Vec<Effect>) {
        if self.page_fullscreen {
            self.page_fullscreen = false;
            self.fullscreen = false;
            fx.push(Effect::Fullscreen(false));
            fx.push(Effect::Layout);
        }
    }

    fn activate(&mut self, id: TabId, clock: Clock, fx: &mut Vec<Effect>) {
        if self.index_of(id).is_none() {
            return;
        }
        let previous = self.active;
        self.active = id;
        if previous != id {
            self.leave_page_fullscreen(fx);
            if let Some(tab) = self.tab_mut(previous) {
                tab.hidden_since = clock.mono;
            }
        }
        self.load(id, fx);
        self.reconcile(clock, fx);
        if self.shown == Some(id) {
            fx.push(Effect::FocusContent { id });
        } else {
            fx.push(Effect::FocusUi);
        }
    }

    fn close(&mut self, id: TabId, clock: Clock, fx: &mut Vec<Effect>) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let was_active = self.active == id;
        if was_active {
            self.leave_page_fullscreen(fx);
        }
        self.unload(id, fx);
        let tab = self.tabs.remove(index);
        if !tab.private && tab.url != urls::NEW_TAB {
            self.closed.push(Closed {
                url: tab.url,
                title: tab.title,
                pinned: tab.pinned,
                index,
            });
            if self.closed.len() > CLOSED_LIMIT {
                self.closed.remove(0);
            }
        }
        if self.tabs.is_empty() {
            fx.push(Effect::Window(WindowAction::Close));
        } else if was_active {
            let next = self.tabs[index.min(self.tabs.len() - 1)].id;
            self.activate(next, clock, fx);
        }
    }

    fn reopen(&mut self, clock: Clock, fx: &mut Vec<Effect>) {
        let Some(closed) = self.closed.pop() else {
            return;
        };
        let boundary = self.pinned_count();
        let index = if closed.pinned {
            closed.index.min(boundary)
        } else {
            closed.index.clamp(boundary, self.tabs.len())
        };
        let id = self.insert_tab(&closed.url, index);
        if let Some(tab) = self.tab_mut(id) {
            tab.pinned = closed.pinned;
            tab.title = closed.title;
        }
        self.activate(id, clock, fx);
    }

    fn navigate_tab(&mut self, id: TabId, url: &str, clock: Clock, fx: &mut Vec<Effect>) {
        if urls::is_internal(url) {
            self.show_page(id, url, clock, fx);
            return;
        }
        let Some(tab) = self.tab_mut(id) else {
            return;
        };
        if !tab.is_web() {
            tab.back_page = Some(std::mem::take(&mut tab.url));
            tab.life = Life::Unloaded;
        }
        tab.forward_url = None;
        tab.url = url.to_string();
        tab.title = urls::host(url).unwrap_or_else(|| url.to_string());
        tab.favicon.clear();
        if tab.life == Life::Unloaded {
            self.load(id, fx);
        } else {
            tab.life = Life::Live;
            tab.loading = true;
            fx.push(Effect::Navigate {
                id,
                url: url.to_string(),
            });
        }
        self.reconcile(clock, fx);
        if self.shown == Some(id) {
            fx.push(Effect::FocusContent { id });
        }
    }

    /// Показывает внутреннюю страницу; WebView2 вкладки при этом освобождается.
    fn show_page(&mut self, id: TabId, page: &str, clock: Clock, fx: &mut Vec<Effect>) {
        let Some(tab) = self.tab(id) else {
            return;
        };
        let forward = tab.is_web().then(|| tab.url.clone());
        self.unload(id, fx);
        if let Some(tab) = self.tab_mut(id) {
            tab.forward_url = forward;
            tab.back_page = None;
            tab.url = page.to_string();
            tab.title = urls::page_title(page).to_string();
            tab.favicon.clear();
        }
        self.reconcile(clock, fx);
        if id == self.active {
            fx.push(Effect::FocusUi);
        }
    }

    fn open_page(&mut self, page: &str, clock: Clock, fx: &mut Vec<Effect>) {
        let Some(url) = urls::page_url(page) else {
            return;
        };
        if url != urls::NEW_TAB {
            if let Some(existing) = self.tabs.iter().find(|t| t.url == url).map(|t| t.id) {
                self.activate(existing, clock, fx);
                return;
            }
        }
        if self.tab(self.active).is_some_and(|t| t.url == urls::NEW_TAB) {
            self.show_page(self.active, &url, clock, fx);
        } else {
            self.open_tab(&url, false, false, None, clock, fx);
        }
    }

    fn go_back(&mut self, clock: Clock, fx: &mut Vec<Effect>) {
        let id = self.active;
        let Some(tab) = self.tab_mut(id) else {
            return;
        };
        if !tab.is_web() {
            return;
        }
        if tab.can_back {
            fx.push(Effect::GoBack { id });
        } else if let Some(page) = tab.back_page.take() {
            self.show_page(id, &page, clock, fx);
        }
    }

    fn go_forward(&mut self, clock: Clock, fx: &mut Vec<Effect>) {
        let id = self.active;
        let Some(tab) = self.tab_mut(id) else {
            return;
        };
        if tab.is_web() {
            if tab.can_forward {
                fx.push(Effect::GoForward { id });
            }
        } else if let Some(url) = tab.forward_url.take() {
            self.navigate_tab(id, &url, clock, fx);
        }
    }

    fn cycle(&mut self, step: isize, clock: Clock, fx: &mut Vec<Effect>) {
        let len = self.tabs.len() as isize;
        let Some(index) = self.index_of(self.active) else {
            return;
        };
        let next = (index as isize + step).rem_euclid(len) as usize;
        self.activate(self.tabs[next].id, clock, fx);
    }

    /// Перемещение мышью. Закреплённые и обычные вкладки не смешиваются.
    fn move_tab(&mut self, id: TabId, to: usize) {
        let Some(from) = self.index_of(id) else {
            return;
        };
        let boundary = self.pinned_count();
        let (low, high) = if self.tabs[from].pinned {
            (0, boundary - 1)
        } else {
            (boundary, self.tabs.len() - 1)
        };
        let tab = self.tabs.remove(from);
        self.tabs.insert(to.clamp(low, high), tab);
    }

    fn toggle_pin(&mut self, id: TabId) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let mut tab = self.tabs.remove(index);
        tab.pinned = !tab.pinned;
        let boundary = self.pinned_count();
        self.tabs.insert(boundary, tab);
    }

    fn toggle_mute(&mut self, id: TabId, fx: &mut Vec<Effect>) {
        if let Some(tab) = self.tab_mut(id) {
            tab.muted = !tab.muted;
            if tab.has_view() {
                fx.push(Effect::SetMuted {
                    id,
                    muted: tab.muted,
                });
            }
        }
    }

    fn sleep(&mut self, id: TabId, fx: &mut Vec<Effect>) {
        if id == self.active {
            return;
        }
        if let Some(tab) = self.tab_mut(id) {
            if tab.has_view() && tab.life == Life::Live {
                tab.life = Life::Suspended;
                fx.push(Effect::Suspend { id });
            }
        }
    }

    /// «Освободить память»: фоновые вкладки выгружаются, закреплённые засыпают.
    fn free_memory(&mut self, fx: &mut Vec<Effect>) {
        let victims: Vec<(TabId, bool)> = self
            .tabs
            .iter()
            .filter(|t| t.id != self.active && t.has_view() && !t.audible && !self.is_excluded(t))
            .map(|t| (t.id, t.pinned))
            .collect();
        for (id, pinned) in victims {
            if pinned {
                self.sleep(id, fx);
            } else {
                self.unload(id, fx);
            }
        }
        fx.push(Effect::TrimMemory);
    }

    fn apply_policy(&mut self, clock: Clock, fx: &mut Vec<Effect>) {
        let policy = self.settings.policy();
        let loaded = self.tabs.iter().filter(|t| t.has_view()).count();
        let candidates: Vec<Candidate> = self
            .tabs
            .iter()
            .filter(|t| t.has_view() && t.id != self.active)
            .map(|t| {
                let idle = clock.mono.saturating_sub(t.hidden_since);
                // Музыку и видео, долгую загрузку и сайты-исключения не трогаем.
                let busy = t.audible || (t.loading && idle < 60) || self.is_excluded(t);
                Candidate {
                    id: t.id,
                    idle,
                    suspended: t.life == Life::Suspended,
                    can_suspend: !busy && clock.mono >= t.suspend_retry_at,
                    // Выгрузка приватной вкладки стёрла бы её вход на сайт.
                    can_discard: !busy && !t.pinned && !t.private,
                }
            })
            .collect();
        for action in memory::plan(&policy, &candidates, loaded) {
            match action {
                Action::Suspend(id) => self.sleep(id, fx),
                Action::Discard(id) => self.unload(id, fx),
            }
        }
    }

    fn menu_items(&self, id: TabId) -> Vec<MenuItem> {
        let Some(tab) = self.tab(id) else {
            return Vec::new();
        };
        let item = |action, label| MenuItem { action, label };
        let separator = || item("", "");
        let mut items = Vec::new();
        if tab.is_web() {
            items.push(item("reload", "Обновить"));
        }
        items.push(item("duplicate", "Дублировать"));
        items.push(item(
            "pin",
            if tab.pinned { "Открепить" } else { "Закрепить" },
        ));
        if tab.is_web() {
            items.push(item(
                "mute",
                if tab.muted { "Включить звук" } else { "Выключить звук" },
            ));
        }
        if id != self.active && tab.has_view() && tab.life == Life::Live {
            items.push(item("sleep", "Усыпить сейчас"));
        }
        items.push(separator());
        items.push(item("close", "Закрыть"));
        items.push(item("closeOthers", "Закрыть другие"));
        items.push(item("closeRight", "Закрыть вкладки справа"));
        if !self.closed.is_empty() {
            items.push(separator());
            items.push(item("reopen", "Вернуть закрытую вкладку"));
        }
        items
    }

    fn tab_action(&mut self, id: TabId, action: &str, clock: Clock, fx: &mut Vec<Effect>) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        match action {
            "reload" => {
                if self.tabs[index].has_view() {
                    fx.push(Effect::Reload { id });
                } else {
                    self.load(id, fx);
                    self.reconcile(clock, fx);
                }
            }
            "duplicate" => {
                let (url, private) = (self.tabs[index].url.clone(), self.tabs[index].private);
                self.open_tab(&url, private, false, Some(id), clock, fx);
            }
            "pin" => self.toggle_pin(id),
            "mute" => self.toggle_mute(id, fx),
            "sleep" => self.sleep(id, fx),
            "close" => self.close(id, clock, fx),
            "closeOthers" | "closeRight" => {
                let first = if action == "closeRight" { index + 1 } else { 0 };
                let victims: Vec<TabId> = self.tabs[first..]
                    .iter()
                    .filter(|t| t.id != id && !t.pinned)
                    .map(|t| t.id)
                    .collect();
                if victims.contains(&self.active) {
                    self.activate(id, clock, fx);
                }
                for victim in victims {
                    self.close(victim, clock, fx);
                }
            }
            "reopen" => self.reopen(clock, fx),
            _ => {}
        }
    }

    fn run(&mut self, name: &str, clock: Clock, fx: &mut Vec<Effect>) {
        let id = self.active;
        let visible = self.shown == Some(id);
        match name {
            "newTab" => {
                self.open_tab(urls::NEW_TAB, false, false, None, clock, fx);
            }
            "newPrivate" => {
                self.open_tab(urls::NEW_TAB, true, false, None, clock, fx);
            }
            "closeTab" => self.close(id, clock, fx),
            "reopen" => self.reopen(clock, fx),
            "nextTab" => self.cycle(1, clock, fx),
            "prevTab" => self.cycle(-1, clock, fx),
            "lastTab" => {
                if let Some(last) = self.tabs.last().map(|t| t.id) {
                    self.activate(last, clock, fx);
                }
            }
            "focusAddress" => focus_address(fx),
            "bookmark" => {
                let page = self.tab(id).filter(|t| t.is_web());
                if let Some((url, title)) = page.map(|t| (t.url.clone(), t.title.clone())) {
                    self.bookmarks.toggle(&url, &title);
                    self.unsaved.bookmarks = true;
                }
            }
            "bookmarksBar" => {
                self.settings.bookmarks_bar = !self.settings.bookmarks_bar;
                self.unsaved.settings = true;
            }
            "settings" | "history" | "bookmarks" | "about" => self.open_page(name, clock, fx),
            "back" => self.go_back(clock, fx),
            "forward" => self.go_forward(clock, fx),
            "reload" if visible => fx.push(Effect::Reload { id }),
            "reload" => {
                // Страница не создалась в прошлый раз — пробуем ещё раз.
                self.load(id, fx);
                self.reconcile(clock, fx);
            }
            "stop" if visible => fx.push(Effect::Stop { id }),
            "print" if visible => fx.push(Effect::Print { id }),
            "devtools" if visible => fx.push(Effect::DevTools { id }),
            "downloads" => fx.push(Effect::Downloads),
            "freeMemory" => self.free_memory(fx),
            "checkUpdate" => self.check_update(clock, true, fx),
            "installUpdate" => self.install_update(fx),
            "fullscreen" => {
                self.fullscreen = !self.fullscreen;
                self.page_fullscreen = false;
                fx.push(Effect::Fullscreen(self.fullscreen));
                fx.push(Effect::Layout);
            }
            _ => {
                let number = name.strip_prefix("tab").and_then(|n| n.parse::<usize>().ok());
                let tab = number.and_then(|n| n.checked_sub(1)).and_then(|i| self.tabs.get(i));
                if let Some(target) = tab.map(|t| t.id) {
                    self.activate(target, clock, fx);
                }
            }
        }
    }

    fn set_setting(&mut self, key: &str, value: &Json, clock: Clock, fx: &mut Vec<Effect>) {
        // Номер версии обоев меняет только сам браузер.
        if key == "wallpaperRev" || !self.settings.set(key, value) {
            return;
        }
        self.unsaved.settings = true;
        match key {
            "theme" => fx.push(Effect::ApplyTheme),
            "tracking" => fx.push(Effect::ApplyTracking),
            "memoryMode" | "suspendMinutes" | "discardMinutes" | "maxLoadedTabs" => {
                self.apply_policy(clock, fx);
            }
            // Другой источник: прежние находки и ошибки больше не относятся к делу.
            "updateRepo" if self.updates.phase != Phase::Installing => {
                self.updates = Updates::default();
            }
            _ => {}
        }
    }

    /// `manual`: человек нажал «Проверить», значит, и об ошибке ему нужно сказать.
    fn check_update(&mut self, clock: Clock, manual: bool, fx: &mut Vec<Effect>) {
        if matches!(self.updates.phase, Phase::Checking | Phase::Installing) {
            return;
        }
        let repo = self.settings.update_repo.clone();
        if !update::valid_repo(&repo) {
            if manual {
                self.updates.error =
                    Some("Укажите репозиторий GitHub в настройках, в разделе «Обновления».".to_string());
            }
            return;
        }
        self.updates.phase = Phase::Checking;
        self.updates.error = None;
        self.updates.last_check = Some(clock.mono);
        self.ui_dirty = true;
        fx.push(Effect::CheckUpdate { repo });
    }

    fn install_update(&mut self, fx: &mut Vec<Effect>) {
        if self.updates.phase == Phase::Installing {
            return;
        }
        if let Some(release) = self.updates.release.clone() {
            self.updates.phase = Phase::Installing;
            self.updates.error = None;
            fx.push(Effect::InstallUpdate(release));
        }
    }

    /// Ответ оболочки на `CheckUpdate` или `InstallUpdate`.
    pub fn update_event(&mut self, event: UpdateEvent) {
        let repo = self.settings.update_repo.clone();
        let up = &mut self.updates;
        match (event, up.phase) {
            (UpdateEvent::Checked(body), Phase::Checking) => {
                up.phase = Phase::Idle;
                match update::parse_release(&repo, &body) {
                    Ok(release) if update::is_newer(update::VERSION, &release.version) => {
                        up.release = Some(release);
                        up.error = None;
                    }
                    Ok(_) => {
                        up.release = None;
                        up.phase = Phase::UpToDate;
                        up.error = None;
                    }
                    Err(message) => up.error = Some(message),
                }
            }
            (UpdateEvent::NoReleases, Phase::Checking) => {
                up.phase = Phase::Idle;
                up.release = None;
                up.error = Some(
                    "Выпусков не нашлось. Репозиторий должен быть открытым и иметь хотя бы один выпуск.".to_string(),
                );
            }
            (UpdateEvent::Failed(message), Phase::Checking | Phase::Installing) => {
                up.phase = Phase::Idle;
                up.error = Some(message);
            }
            _ => return,
        }
        self.ui_dirty = true;
    }

    fn set_layout(&mut self, top: Option<f64>, right: Option<f64>, fx: &mut Vec<Effect>) {
        let valid = |v: &f64| v.is_finite() && (0.0..=2000.0).contains(v);
        if let (Some(top), Some(right)) = (top.filter(valid), right.filter(valid)) {
            if self.layout != (top, right) {
                self.layout = (top, right);
                fx.push(Effect::Layout);
            }
        }
    }

    /// Интерфейс присылает уже уменьшенный JPEG в виде data:-адреса.
    fn upload_wallpaper(&mut self, data: &str, fx: &mut Vec<Effect>) {
        let Some(encoded) = data.strip_prefix("data:image/jpeg;base64,") else {
            return;
        };
        if encoded.len() > WALLPAPER_LIMIT / 3 * 4 {
            return;
        }
        let Some(bytes) = base64::decode(encoded) else {
            return;
        };
        if !bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            return;
        }
        self.settings.wallpaper = "custom".to_string();
        self.settings.wallpaper_rev = self.settings.wallpaper_rev.wrapping_add(1);
        self.unsaved.settings = true;
        fx.push(Effect::SaveWallpaper(bytes));
    }
}
