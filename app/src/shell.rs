//! Окно Lumi: связывает ядро, интерфейс и страницы.
//!
//! Все события WebView2 только кладутся в очередь [`UserEvent`], а состояние
//! меняется в одном месте — в цикле событий окна.

use std::collections::HashMap;
use std::error::Error;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use lumi_core::json::Json;
use lumi_core::{Browser, Clock, Effect, TabEvent, TabId, UpdateEvent, WindowAction};
use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy};
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Fullscreen, Icon, ResizeDirection, Theme, Window, WindowBuilder};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{FocusChangedEventHandler, ProcessFailedEventHandler};
use windows::Win32::Foundation::{HWND, RECT};
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::{
    NewWindowResponse, Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows,
    WebViewExtWindows,
};

use crate::page::{self, Page, PageEvent, Sender};
use crate::storage::Storage;
use crate::{assets, native, update};

/// Как часто проверять фоновые вкладки, мерить память и сохранять файлы.
const TICK: Duration = Duration::from_secs(5);
/// Как часто смотреть, не просит ли другой запуск Lumi открыть ссылку.
const WATCH: Duration = Duration::from_millis(500);
/// Через сколько после сворачивания возвращать память системе:
/// движок успевает сам скрыть страницы.
const TRIM_DELAY: Duration = Duration::from_secs(4);

pub enum UserEvent {
    /// Сообщение из интерфейса.
    Ui(String),
    UiFocused,
    /// Другой запуск Lumi просит открыть ссылку (пусто — показать окно).
    OpenRequest(String),
    Page(TabId, PageEvent),
    Tick,
    EngineExited,
    /// Итог проверки обновления или сбой установки.
    Update(UpdateEvent),
    /// Новый Lumi.exe лёг на место: пора перезапуститься.
    Updated,
}

struct App {
    core: Browser,
    // Страницы и интерфейс объявлены раньше окна, чтобы закрыться раньше него.
    pages: HashMap<TabId, Page>,
    ui: WebView,
    environment: ICoreWebView2Environment,
    storage: Storage,
    proxy: EventLoopProxy<UserEvent>,
    started: Instant,
    /// Интерфейс загрузился и принимает состояние.
    ui_ready: bool,
    /// Страница, где сейчас фокус ввода (None — фокус в интерфейсе).
    focused: Option<TabId>,
    minimized: bool,
    /// Когда вернуть системе память процессов движка.
    trim_at: Option<Instant>,
    /// Закрываемся ради обновления, а не по просьбе человека.
    restarting: bool,
    window: Window,
}

/// Новый Lumi после обновления ждёт, пока прежний отпустит блокировку.
fn wait_for_lock(storage: &Storage) -> Option<std::fs::File> {
    for _ in 0..100 {
        if let Some(lock) = storage.lock() {
            // Движок прежнего Lumi завершается чуть дольше самого окна.
            std::thread::sleep(Duration::from_millis(1500));
            return Some(lock);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    None
}

pub fn run() -> Result<(), Box<dyn Error>> {
    let storage = Storage::open()?;
    // `--restart` ставит Lumi сам после обновления; всё остальное — ссылка для открытия.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let restarted = args.iter().any(|arg| arg == "--restart");
    let open = args.iter().find(|arg| !arg.starts_with("--")).cloned();
    let lock = if restarted { wait_for_lock(&storage) } else { storage.lock() };
    let Some(_lock) = lock else {
        // Lumi уже работает: отдаём ему ссылку и выходим.
        storage.request_open(open.as_deref().unwrap_or(""));
        return Ok(());
    };
    // Просьба, оставшаяся от прошлого запуска, уже не нужна.
    let _ = storage.take_open_request();
    // Старый файл после обновления теперь никому не нужен.
    update::clean_up();
    let mut core = Browser::from_files(
        storage.read("settings.json").as_deref(),
        storage.read("bookmarks.json").as_deref(),
        storage.read("history.json").as_deref(),
    );
    if restarted {
        core.restore_once();
    }

    let event_loop: EventLoop<UserEvent> = EventLoopBuilder::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let window = WindowBuilder::new()
        .with_title("Lumi")
        .with_inner_size(LogicalSize::new(1280.0, 820.0))
        .with_min_inner_size(LogicalSize::new(560.0, 420.0))
        .with_decorations(false)
        .with_undecorated_shadow(true)
        .with_window_icon(icon(32))
        .with_taskbar_icon(icon(256))
        .build(&event_loop)?;

    let mut context = WebContext::new(Some(storage.profile()));
    let wallpaper = storage.wallpaper();
    let ipc = proxy.clone();
    let size = window.inner_size();
    let ui = WebViewBuilder::new_with_web_context(&mut context)
        .with_custom_protocol("lumi".into(), move |_, request| {
            assets::respond(request.uri().path(), &wallpaper)
        })
        .with_ipc_handler(move |request| {
            // Команды браузеру может давать только сам интерфейс.
            if assets::is_ui(&request.uri().to_string()) {
                let _ = ipc.send_event(UserEvent::Ui(request.into_body()));
            }
        })
        .with_navigation_handler(|url| assets::is_ui(&url))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_bounds(bounds(size.width, size.height))
        .with_background_color(background(&core.settings.theme, &window))
        .with_hotkeys_zoom(false)
        .with_devtools(cfg!(debug_assertions))
        .with_browser_accelerator_keys(false)
        // Эти параметры получают и все страницы: окружение WebView2 общее.
        // Заодно они не дают wry выключить защиту SmartScreen.
        .with_additional_browser_args(core.settings.memory_mode.browser_args())
        .with_url("lumi://localhost/index.html")
        .build_as_child(&window)
        .map_err(|error| {
            format!(
                "Не запустился WebView2: {error}\n\n\
                 Проверьте, что установлен Microsoft Edge WebView2 Runtime.\n\
                 Если вы только что закрыли Lumi, подождите несколько секунд."
            )
        })?;
    let environment = ui.environment();

    // SAFETY: объекты WebView2 используются в потоке, где созданы.
    unsafe {
        let mut token = 0;
        let focus = proxy.clone();
        ui.controller().add_GotFocus(
            &FocusChangedEventHandler::create(Box::new(move |_, _| {
                let _ = focus.send_event(UserEvent::UiFocused);
                Ok(())
            })),
            &mut token,
        )?;
        let failed = proxy.clone();
        ui.webview().add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                args.ProcessFailedKind(&mut kind)?;
                if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                    let _ = failed.send_event(UserEvent::EngineExited);
                }
                Ok(())
            })),
            &mut token,
        )?;
    }

    // Один поток на всё: раз в полсекунды смотрит, не просили ли открыть ссылку,
    // и раз в TICK будит браузер для проверки фоновых вкладок.
    let ticker = proxy.clone();
    let watched = storage.clone();
    std::thread::spawn(move || {
        let mut since_tick = Duration::ZERO;
        loop {
            std::thread::sleep(WATCH);
            since_tick += WATCH;
            if let Some(text) = watched.take_open_request() {
                if ticker.send_event(UserEvent::OpenRequest(text)).is_err() {
                    break;
                }
            }
            if since_tick >= TICK {
                since_tick = Duration::ZERO;
                if ticker.send_event(UserEvent::Tick).is_err() {
                    break;
                }
            }
        }
    });

    let session = storage.read("session.json");
    let mut app = App {
        core,
        pages: HashMap::new(),
        ui,
        environment,
        storage,
        proxy,
        started: Instant::now(),
        ui_ready: false,
        focused: None,
        minimized: false,
        trim_at: None,
        restarting: false,
        window,
    };

    event_loop.run(move |event, _, control_flow| {
        if *control_flow != ControlFlow::Exit {
            *control_flow = ControlFlow::Wait;
        }
        match event {
            Event::NewEvents(StartCause::Init) => {
                app.configure();
                let clock = app.clock();
                let effects = app.core.start(session.as_deref(), open.as_deref(), clock);
                app.apply(effects, control_flow);
            }
            Event::UserEvent(event) => app.user_event(event, control_flow),
            Event::WindowEvent { event, .. } => app.window_event(event, control_flow),
            Event::MainEventsCleared => app.push_state(),
            Event::LoopDestroyed => app.close(),
            _ => {}
        }
    })
}

impl App {
    fn clock(&self) -> Clock {
        Clock {
            mono: self.started.elapsed().as_secs(),
            unix: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |passed| passed.as_secs()),
        }
    }

    fn user_event(&mut self, event: UserEvent, control_flow: &mut ControlFlow) {
        let clock = self.clock();
        let effects = match event {
            UserEvent::Ui(message) => {
                if Json::parse(&message).is_some_and(|m| m.str("type") == "ready") {
                    self.ui_ready = true;
                    self.measure_memory();
                }
                self.core.ui_message(&message, clock)
            }
            UserEvent::UiFocused => {
                self.focused = None;
                return;
            }
            UserEvent::OpenRequest(text) => {
                self.window.set_minimized(false);
                self.window.set_focus();
                self.core.open_external(&text, clock)
            }
            UserEvent::Page(id, event) => match event {
                PageEvent::Tab(event) => self.core.tab_event(id, event, clock),
                PageEvent::NewWindow { url, background } => {
                    self.core.new_window(id, &url, background, clock)
                }
                PageEvent::Command(name) => self.core.command(name, clock),
                PageEvent::Close => self.core.menu_action(id, "close", clock),
                PageEvent::Focused => {
                    self.focused = Some(id);
                    self.call_ui("blurAddress", "");
                    return;
                }
            },
            UserEvent::Tick => {
                let effects = self.core.tick(clock);
                if self.trim_at.is_some_and(|at| Instant::now() >= at) {
                    self.trim_at = None;
                    self.trim_memory();
                }
                if !self.minimized {
                    self.measure_memory();
                }
                for (name, data) in self.core.take_unsaved() {
                    self.save(name, data.as_bytes());
                }
                effects
            }
            UserEvent::EngineExited => {
                native::alert("Движок WebView2 неожиданно остановился. Запустите Lumi ещё раз.");
                *control_flow = ControlFlow::Exit;
                return;
            }
            UserEvent::Update(event) => {
                self.core.update_event(event);
                return;
            }
            UserEvent::Updated => {
                self.restart_for_update(control_flow);
                return;
            }
        };
        self.apply(effects, control_flow);
    }

    fn window_event(&mut self, event: WindowEvent, control_flow: &mut ControlFlow) {
        match event {
            WindowEvent::CloseRequested => *control_flow = ControlFlow::Exit,
            WindowEvent::Resized(size) => {
                // Свёрнутое окно приходит с нулевым размером.
                let minimized = size.width == 0 || size.height == 0;
                if minimized != self.minimized {
                    self.minimized = minimized;
                    // Свёрнутому окну интерфейс нужен в урезанном виде.
                    page::set_low_memory(&self.ui.webview(), minimized);
                }
                let maximized = self.window.is_maximized();
                let clock = self.clock();
                let effects = self.core.window_changed(maximized, minimized, clock);
                self.apply(effects, control_flow);
                self.layout();
            }
            WindowEvent::Moved(_) => {
                for page in self.pages.values() {
                    page.moved();
                }
            }
            // Другой монитор с другим масштабом: пересчитать место страницы.
            WindowEvent::ScaleFactorChanged { .. } => self.layout(),
            // Вернулись в окно: фокус отдаём туда, где он был.
            WindowEvent::Focused(true) => {
                let visible = self.core.visible();
                match self.focused.filter(|id| visible == Some(*id)) {
                    Some(id) => self.with_page(id, Page::focus),
                    None => {
                        let _ = self.ui.focus();
                    }
                }
            }
            _ => {}
        }
    }

    /// Выполняет то, что решило ядро.
    fn apply(&mut self, effects: Vec<Effect>, control_flow: &mut ControlFlow) {
        for effect in effects {
            match effect {
                Effect::Create { id, url, private } => self.create_page(id, &url, private),
                Effect::Destroy { id } => {
                    self.pages.remove(&id);
                }
                Effect::Show { id } => {
                    let rect = self.page_rect();
                    self.with_page(id, |page| {
                        page.set_bounds(rect);
                        page.show();
                    });
                }
                Effect::Hide { id, low_memory } => self.with_page(id, |page| page.hide(low_memory)),
                Effect::Suspend { id } => self.with_page(id, Page::suspend),
                Effect::Navigate { id, url } => self.with_page(id, |page| page.navigate(&url)),
                Effect::GoBack { id } => self.with_page(id, Page::back),
                Effect::GoForward { id } => self.with_page(id, Page::forward),
                Effect::Reload { id } => self.with_page(id, Page::reload),
                Effect::Stop { id } => self.with_page(id, Page::stop),
                Effect::SetMuted { id, muted } => self.with_page(id, |page| page.set_muted(muted)),
                Effect::FocusContent { id } => {
                    self.focused = Some(id);
                    self.with_page(id, Page::focus);
                }
                Effect::FocusUi => {
                    self.focused = None;
                    let _ = self.ui.focus();
                }
                Effect::CallUi { name, json } => {
                    // Сначала свежее состояние, потом команда.
                    self.push_state();
                    self.call_ui(name, &json);
                }
                Effect::Window(action) => self.window_action(action, control_flow),
                Effect::Fullscreen(on) => self
                    .window
                    .set_fullscreen(on.then_some(Fullscreen::Borderless(None))),
                Effect::Layout => self.layout(),
                Effect::ApplyTheme | Effect::ApplyTracking => self.configure(),
                Effect::TabMenu { id, items } => {
                    let labels: Vec<&str> = items
                        .iter()
                        .map(|item| if item.action.is_empty() { "" } else { item.label })
                        .collect();
                    if let Some(index) = native::popup_menu(self.hwnd(), &labels) {
                        let clock = self.clock();
                        let effects = self.core.menu_action(id, items[index].action, clock);
                        self.apply(effects, control_flow);
                    }
                }
                Effect::Print { id } => self.with_page(id, Page::print),
                Effect::DevTools { id } => self.with_page(id, Page::devtools),
                Effect::Downloads => {
                    match self.core.visible().and_then(|id| self.pages.get(&id)) {
                        Some(page) => page.downloads(),
                        None => page::open_downloads(&self.ui.webview()),
                    }
                }
                Effect::ClearSiteData => {
                    let _ = self.ui.clear_all_browsing_data();
                }
                Effect::SaveWallpaper(data) => self.save("wallpaper.jpg", &data),
                Effect::TrimMemory => self.trim_at = Some(Instant::now() + TRIM_DELAY),
                Effect::CheckUpdate { repo } => {
                    let proxy = self.proxy.clone();
                    std::thread::spawn(move || {
                        let _ = proxy.send_event(UserEvent::Update(update::check(&repo)));
                    });
                }
                Effect::InstallUpdate(release) => {
                    let proxy = self.proxy.clone();
                    std::thread::spawn(move || {
                        let event = match update::install(&release) {
                            Ok(()) => UserEvent::Updated,
                            Err(message) => UserEvent::Update(UpdateEvent::Failed(message)),
                        };
                        let _ = proxy.send_event(event);
                    });
                }
            }
        }
    }

    /// Новый Lumi.exe уже на месте: запускаем его и закрываемся. Вкладки
    /// сохранит `close`, а новый Lumi вернёт их.
    fn restart_for_update(&mut self, control_flow: &mut ControlFlow) {
        match update::restart() {
            Ok(()) => {
                self.restarting = true;
                *control_flow = ControlFlow::Exit;
            }
            Err(error) => {
                let message = format!("Обновление установлено, но Lumi не перезапустился ({error}). Закройте Lumi и запустите заново.");
                self.core.update_event(UpdateEvent::Failed(message));
            }
        }
    }

    fn with_page(&self, id: TabId, action: impl FnOnce(&Page)) {
        if let Some(page) = self.pages.get(&id) {
            action(page);
        }
    }

    fn create_page(&mut self, id: TabId, url: &str, private: bool) {
        let proxy = self.proxy.clone();
        let send: Sender = Rc::new(move |event| {
            let _ = proxy.send_event(UserEvent::Page(id, event));
        });
        match Page::create(&self.environment, self.hwnd(), private, send) {
            Ok(page) => {
                page.configure(&self.core.settings.theme, &self.core.settings.tracking);
                page.set_bounds(self.page_rect());
                page.navigate(url);
                self.pages.insert(id, page);
                // Интерфейс всегда лежит под страницами.
                native::send_to_back(self.ui.hwnd());
            }
            Err(error) => {
                let failed = UserEvent::Page(id, PageEvent::Tab(TabEvent::CreateFailed));
                let _ = self.proxy.send_event(failed);
                native::alert(&format!("Не удалось открыть вкладку: {error:?}"));
            }
        }
    }

    fn hwnd(&self) -> HWND {
        HWND(self.window.hwnd() as *mut _)
    }

    fn page_rect(&self) -> RECT {
        let size = self.window.inner_size();
        let scale = self.window.scale_factor();
        let (x, y, width, height) = self.core.content_rect(size.width, size.height, scale);
        RECT {
            left: x,
            top: y,
            right: x + width as i32,
            bottom: y + height as i32,
        }
    }

    fn layout(&self) {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let _ = self.ui.set_bounds(bounds(size.width, size.height));
        if let Some(page) = self.core.visible().and_then(|id| self.pages.get(&id)) {
            page.set_bounds(self.page_rect());
        }
    }

    /// Тема и защита от слежки для интерфейса и всех страниц.
    fn configure(&self) {
        let settings = &self.core.settings;
        page::configure(&self.ui.webview(), &settings.theme, &settings.tracking);
        for page in self.pages.values() {
            page.configure(&settings.theme, &settings.tracking);
        }
        let _ = self
            .ui
            .set_background_color(background(&settings.theme, &self.window));
    }

    fn window_action(&mut self, action: WindowAction, control_flow: &mut ControlFlow) {
        match action {
            WindowAction::Minimize => self.window.set_minimized(true),
            WindowAction::ToggleMaximize => {
                self.window.set_maximized(!self.window.is_maximized());
            }
            WindowAction::Drag => {
                let _ = self.window.drag_window();
            }
            WindowAction::Resize(edge) => {
                if let Some(direction) = direction(&edge) {
                    let _ = self.window.drag_resize_window(direction);
                }
            }
            WindowAction::Close => *control_flow = ControlFlow::Exit,
        }
    }

    /// Отправляет интерфейсу состояние, если оно изменилось.
    fn push_state(&mut self) {
        if !self.ui_ready || !self.core.take_ui_dirty() {
            return;
        }
        let state = self.core.state_json();
        self.call_ui("receive", &state);
        let active = self.core.active_id();
        if let Some(tab) = self.core.tabs().iter().find(|tab| tab.id == active) {
            self.window.set_title(&format!("{} — Lumi", tab.title));
        }
    }

    fn call_ui(&self, name: &str, json: &str) {
        if self.ui_ready {
            let script = format!("window.lumi && window.lumi.{name}({json})");
            let _ = self.ui.evaluate_script(&script);
        }
    }

    /// Самого Lumi и всех процессов движка.
    fn processes(&self) -> Vec<u32> {
        std::iter::once(std::process::id())
            .chain(page::engine_processes(&self.environment))
            .collect()
    }

    /// Память самого Lumi и всех процессов движка, в мегабайтах.
    fn measure_memory(&mut self) {
        let bytes: u64 = self.processes().into_iter().map(native::private_bytes).sum();
        self.core.set_memory_usage(bytes / (1024 * 1024));
    }

    /// Возвращает системе то, что процессы движка держат без дела.
    fn trim_memory(&mut self) {
        for process in self.processes() {
            native::trim_working_set(process);
        }
        self.measure_memory();
    }

    fn save(&self, name: &str, data: &[u8]) {
        if let Err(error) = self.storage.write(name, data) {
            eprintln!("Не удалось сохранить {name}: {error}");
        }
    }

    fn close(&mut self) {
        let files = if self.restarting {
            self.core.save_for_restart()
        } else {
            self.core.shutdown()
        };
        for (name, data) in files {
            self.save(name, data.as_bytes());
        }
        self.pages.clear();
    }
}

fn bounds(width: u32, height: u32) -> Rect {
    Rect {
        position: PhysicalPosition::new(0, 0).into(),
        size: PhysicalSize::new(width, height).into(),
    }
}

/// Цвет окна, пока интерфейс ещё не нарисовался.
fn background(theme: &str, window: &Window) -> (u8, u8, u8, u8) {
    let dark = match theme {
        "dark" => true,
        "light" => false,
        _ => matches!(window.theme(), Theme::Dark),
    };
    if dark {
        (27, 30, 46, 255)
    } else {
        (230, 232, 241, 255)
    }
}

fn direction(edge: &str) -> Option<ResizeDirection> {
    Some(match edge {
        "n" => ResizeDirection::North,
        "s" => ResizeDirection::South,
        "e" => ResizeDirection::East,
        "w" => ResizeDirection::West,
        "ne" => ResizeDirection::NorthEast,
        "nw" => ResizeDirection::NorthWest,
        "se" => ResizeDirection::SouthEast,
        "sw" => ResizeDirection::SouthWest,
        _ => return None,
    })
}

/// Значок окна: янтарный огонёк на тёмном скруглённом квадрате.
fn icon(size: u32) -> Option<Icon> {
    let half = size as f32 / 2.0;
    let corner = half * 0.45;
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - half;
            let dy = y as f32 + 0.5 - half;
            let outside_x = (dx.abs() - half + corner).max(0.0);
            let outside_y = (dy.abs() - half + corner).max(0.0);
            let alpha = (corner - outside_x.hypot(outside_y) + 0.5).clamp(0.0, 1.0);
            let distance = dx.hypot(dy) / half;
            let lamp = ((0.4 - distance) * half + 0.5).clamp(0.0, 1.0);
            let glow = (1.0 - distance).max(0.0).powi(2) * 0.8;
            let light = lamp.max(glow);
            let mix = |dark: f32, warm: f32| (dark + (warm - dark) * light) as u8;
            pixels.extend([
                mix(27.0, 255.0),
                mix(30.0, 190.0),
                mix(46.0, 82.0),
                (alpha * 255.0) as u8,
            ]);
        }
    }
    Icon::from_rgba(pixels, size, size).ok()
}
