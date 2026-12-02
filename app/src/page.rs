//! Страница одной вкладки: WebView2 напрямую, без обёртки.
//!
//! wry добавляет на каждый открытый сайт свой скрипт `window.ipc`. Lumi сайты
//! не меняет, поэтому их страницы создаются здесь вызовами WebView2.

use std::rc::Rc;
use std::sync::mpsc;

use lumi_core::{keys, TabEvent};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, AcceleratorKeyPressedEventHandler, ContainsFullScreenElementChangedEventHandler,
    CreateCoreWebView2ControllerCompletedHandler, DocumentTitleChangedEventHandler,
    FaviconChangedEventHandler, FocusChangedEventHandler, HistoryChangedEventHandler,
    IsDocumentPlayingAudioChangedEventHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler, SourceChangedEventHandler,
    TrySuspendCompletedHandler, WindowCloseRequestedEventHandler,
};
use windows::core::{Interface, HSTRING, PWSTR};
use windows::Win32::Foundation::{E_POINTER, HWND, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_MBUTTON, VK_MENU, VK_SHIFT};

use crate::assets;
use crate::native::key_down;

/// Что страница сообщает браузеру.
pub enum PageEvent {
    Tab(TabEvent),
    NewWindow { url: String, background: bool },
    Command(&'static str),
    /// Сайт сам попросил закрыть своё окно.
    Close,
    Focused,
}

pub type Sender = Rc<dyn Fn(PageEvent)>;

/// Читает строковое свойство COM и освобождает память.
fn text(get: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut value = PWSTR::null();
    match get(&mut value) {
        Ok(()) => take_pwstr(value),
        Err(_) => String::new(),
    }
}

/// Читает логическое свойство COM.
macro_rules! flag {
    ($object:expr, $getter:ident) => {{
        let mut value = Default::default();
        $object.$getter(&mut value).is_ok() && value.as_bool()
    }};
}

pub struct Page {
    controller: ICoreWebView2Controller,
    view: ICoreWebView2,
    send: Sender,
}

impl Page {
    /// Создаёт скрытую пустую страницу внутри окна.
    pub fn create(
        environment: &ICoreWebView2Environment,
        window: HWND,
        private: bool,
        send: Sender,
    ) -> webview2_com::Result<Self> {
        let controller = create_controller(environment, window, private)?;
        // SAFETY: объекты WebView2 созданы и используются только в потоке окна.
        unsafe {
            controller.SetIsVisible(false)?;
            let view = controller.CoreWebView2()?;
            // Никакой связи между сайтом и браузером.
            let settings = view.Settings()?;
            settings.SetIsWebMessageEnabled(false)?;
            settings.SetAreHostObjectsAllowed(false)?;
            let page = Self {
                controller,
                view,
                send,
            };
            page.listen()?;
            Ok(page)
        }
    }

    /// Подписка на события страницы. Обработчики берут страницу из `sender`,
    /// а не хранят у себя, чтобы не получилась ссылка по кругу.
    fn listen(&self) -> windows::core::Result<()> {
        // SAFETY: см. `create`.
        unsafe {
            let view = &self.view;
            let mut token = 0;

            let send = self.send.clone();
            view.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let url = text(|v| args.Uri(v));
                    if url.starts_with("lumi:") || assets::is_ui(&url) {
                        args.SetCancel(true)?;
                    } else {
                        send(PageEvent::Tab(TabEvent::Loading(true)));
                    }
                    Ok(())
                })),
                &mut token,
            )?;

            let send = self.send.clone();
            view.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_, _| {
                    send(PageEvent::Tab(TabEvent::Loading(false)));
                    Ok(())
                })),
                &mut token,
            )?;

            let send = self.send.clone();
            view.add_SourceChanged(
                &SourceChangedEventHandler::create(Box::new(move |sender, _| {
                    if let Some(view) = sender {
                        send(PageEvent::Tab(TabEvent::Url(text(|v| view.Source(v)))));
                    }
                    Ok(())
                })),
                &mut token,
            )?;

            let send = self.send.clone();
            view.add_HistoryChanged(
                &HistoryChangedEventHandler::create(Box::new(move |sender, _| {
                    if let Some(view) = sender {
                        send(PageEvent::Tab(TabEvent::History {
                            back: flag!(view, CanGoBack),
                            forward: flag!(view, CanGoForward),
                        }));
                    }
                    Ok(())
                })),
                &mut token,
            )?;

            let send = self.send.clone();
            view.add_DocumentTitleChanged(
                &DocumentTitleChangedEventHandler::create(Box::new(move |sender, _| {
                    if let Some(view) = sender {
                        let title = text(|v| view.DocumentTitle(v));
                        send(PageEvent::Tab(TabEvent::Title(title)));
                    }
                    Ok(())
                })),
                &mut token,
            )?;

            let send = self.send.clone();
            view.add_ContainsFullScreenElementChanged(
                &ContainsFullScreenElementChangedEventHandler::create(Box::new(
                    move |sender, _| {
                        if let Some(view) = sender {
                            let on = flag!(view, ContainsFullScreenElement);
                            send(PageEvent::Tab(TabEvent::Fullscreen(on)));
                        }
                        Ok(())
                    },
                )),
                &mut token,
            )?;

            let send = self.send.clone();
            view.add_WindowCloseRequested(
                &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                    send(PageEvent::Close);
                    Ok(())
                })),
                &mut token,
            )?;

            let send = self.send.clone();
            view.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    // Как в Chrome: без действия человека окна не открываются.
                    if !flag!(args, IsUserInitiated) {
                        args.SetHandled(true)?;
                        return Ok(());
                    }
                    let url = text(|v| args.Uri(v));
                    let sized = args
                        .WindowFeatures()
                        .is_ok_and(|features| flag!(features, HasSize));
                    // Окно заданного размера (вход через Google и подобное) и пустое
                    // окно открывает сам WebView2: сайту нужна связь с ним.
                    if sized || url.is_empty() || url.starts_with("about:") {
                        return Ok(());
                    }
                    args.SetHandled(true)?;
                    let background = (key_down(VK_CONTROL) || key_down(VK_MBUTTON))
                        && !key_down(VK_SHIFT);
                    send(PageEvent::NewWindow { url, background });
                    Ok(())
                })),
                &mut token,
            )?;

            if let Ok(view) = view.cast::<ICoreWebView2_15>() {
                let send = self.send.clone();
                view.add_FaviconChanged(
                    &FaviconChangedEventHandler::create(Box::new(move |sender, _| {
                        if let Some(view) = sender.and_then(|s| s.cast::<ICoreWebView2_15>().ok()) {
                            let icon = text(|v| view.FaviconUri(v));
                            send(PageEvent::Tab(TabEvent::Favicon(icon)));
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            }

            if let Ok(view) = view.cast::<ICoreWebView2_8>() {
                let send = self.send.clone();
                view.add_IsDocumentPlayingAudioChanged(
                    &IsDocumentPlayingAudioChangedEventHandler::create(Box::new(
                        move |sender, _| {
                            if let Some(view) =
                                sender.and_then(|s| s.cast::<ICoreWebView2_8>().ok())
                            {
                                let playing = flag!(view, IsDocumentPlayingAudio);
                                send(PageEvent::Tab(TabEvent::Audio(playing)));
                            }
                            Ok(())
                        },
                    )),
                    &mut token,
                )?;
            }

            let send = self.send.clone();
            self.controller.add_AcceleratorKeyPressed(
                &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                    args.KeyEventKind(&mut kind)?;
                    if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                        && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
                    {
                        return Ok(());
                    }
                    let mut key = 0;
                    args.VirtualKey(&mut key)?;
                    let command = keys::shortcut(
                        key,
                        key_down(VK_CONTROL),
                        key_down(VK_SHIFT),
                        key_down(VK_MENU),
                    );
                    if let Some(command) = command {
                        args.SetHandled(true)?;
                        send(PageEvent::Command(command));
                    }
                    Ok(())
                })),
                &mut token,
            )?;

            let send = self.send.clone();
            self.controller.add_GotFocus(
                &FocusChangedEventHandler::create(Box::new(move |_, _| {
                    send(PageEvent::Focused);
                    Ok(())
                })),
                &mut token,
            )?;
        }
        Ok(())
    }

    // Ошибки ниже не обрабатываются: они бывают, только когда страница уже
    // закрывается, и тогда делать нечего.

    pub fn set_bounds(&self, rect: RECT) {
        // SAFETY: см. `create`.
        unsafe {
            let _ = self.controller.SetBounds(rect);
        }
    }

    pub fn configure(&self, theme: &str, tracking: &str) {
        configure(&self.view, theme, tracking);
    }

    fn resume(&self) {
        // SAFETY: см. `create`.
        unsafe {
            if let Ok(view) = self.view.cast::<ICoreWebView2_3>() {
                let _ = view.Resume();
            }
        }
    }

    fn set_low_memory(&self, low: bool) {
        set_low_memory(&self.view, low);
    }

    pub fn show(&self) {
        self.resume();
        self.set_low_memory(false);
        // SAFETY: см. `create`.
        unsafe {
            let _ = self.controller.SetIsVisible(true);
        }
    }

    pub fn hide(&self, low_memory: bool) {
        // SAFETY: см. `create`.
        unsafe {
            let _ = self.controller.SetIsVisible(false);
        }
        if low_memory {
            self.set_low_memory(true);
        }
    }

    /// Усыпляет скрытую страницу. Если WebView2 отказал, сообщает об этом.
    pub fn suspend(&self) {
        let failed = || PageEvent::Tab(TabEvent::SuspendFailed);
        let send = self.send.clone();
        let handler = TrySuspendCompletedHandler::create(Box::new(move |result, success| {
            if result.is_err() || !success {
                send(failed());
            }
            Ok(())
        }));
        // SAFETY: см. `create`.
        unsafe {
            let _ = self.controller.SetIsVisible(false);
            let started = self
                .view
                .cast::<ICoreWebView2_3>()
                .and_then(|view| view.TrySuspend(&handler));
            if started.is_err() {
                (self.send)(failed());
            }
        }
    }

    pub fn navigate(&self, url: &str) {
        self.resume();
        // SAFETY: см. `create`.
        unsafe {
            let _ = self.view.Navigate(&HSTRING::from(url));
        }
    }

    pub fn back(&self) {
        self.resume();
        // SAFETY: см. `create`.
        unsafe {
            let _ = self.view.GoBack();
        }
    }

    pub fn forward(&self) {
        self.resume();
        // SAFETY: см. `create`.
        unsafe {
            let _ = self.view.GoForward();
        }
    }

    pub fn reload(&self) {
        self.resume();
        // SAFETY: см. `create`.
        unsafe {
            let _ = self.view.Reload();
        }
    }

    pub fn stop(&self) {
        // SAFETY: см. `create`.
        unsafe {
            let _ = self.view.Stop();
        }
    }

    pub fn set_muted(&self, muted: bool) {
        // SAFETY: см. `create`.
        unsafe {
            if let Ok(view) = self.view.cast::<ICoreWebView2_8>() {
                let _ = view.SetIsMuted(muted);
            }
        }
    }

    pub fn focus(&self) {
        // SAFETY: см. `create`.
        unsafe {
            let _ = self
                .controller
                .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }

    /// Нужно после перемещения окна, чтобы всплывающие списки сайта не отставали.
    pub fn moved(&self) {
        // SAFETY: см. `create`.
        unsafe {
            let _ = self.controller.NotifyParentWindowPositionChanged();
        }
    }

    pub fn print(&self) {
        // SAFETY: см. `create`.
        unsafe {
            if let Ok(view) = self.view.cast::<ICoreWebView2_16>() {
                let _ = view.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER);
            }
        }
    }

    pub fn devtools(&self) {
        // SAFETY: см. `create`.
        unsafe {
            let _ = self.view.OpenDevToolsWindow();
        }
    }

    pub fn downloads(&self) {
        open_downloads(&self.view);
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        // SAFETY: см. `create`. Закрытие освобождает процесс страницы.
        unsafe {
            let _ = self.controller.Close();
        }
    }
}

fn create_controller(
    environment: &ICoreWebView2Environment,
    window: HWND,
    private: bool,
) -> webview2_com::Result<ICoreWebView2Controller> {
    let (sender, receiver) = mpsc::channel();
    let environment = environment.clone();
    CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| {
            // SAFETY: вызов из потока окна.
            unsafe {
                if private {
                    let environment: ICoreWebView2Environment10 = environment.cast()?;
                    let options = environment.CreateCoreWebView2ControllerOptions()?;
                    options.SetIsInPrivateModeEnabled(true)?;
                    environment.CreateCoreWebView2ControllerWithOptions(
                        window, &options, &handler,
                    )?;
                } else {
                    environment.CreateCoreWebView2Controller(window, &handler)?;
                }
            }
            Ok(())
        }),
        Box::new(move |result, controller| {
            result?;
            let _ = sender.send(controller);
            Ok(())
        }),
    )?;
    receiver
        .try_recv()
        .ok()
        .flatten()
        .ok_or_else(|| windows::core::Error::from(E_POINTER).into())
}

/// Тема и защита от слежки. Действуют на весь профиль этой страницы.
pub fn configure(view: &ICoreWebView2, theme: &str, tracking: &str) {
    let scheme = match theme {
        "light" => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT,
        "dark" => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
        _ => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_AUTO,
    };
    let level = match tracking {
        "off" => COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_NONE,
        "basic" => COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_BASIC,
        "strict" => COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_STRICT,
        _ => COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_BALANCED,
    };
    // SAFETY: вызов из потока окна.
    unsafe {
        let profile = view
            .cast::<ICoreWebView2_13>()
            .and_then(|view| view.Profile());
        let Ok(profile) = profile else { return };
        let _ = profile.SetPreferredColorScheme(scheme);
        if let Ok(profile) = profile.cast::<ICoreWebView2Profile3>() {
            let _ = profile.SetPreferredTrackingPreventionLevel(level);
        }
    }
}

/// Просит WebView2 держать меньше памяти (для скрытых страниц и свёрнутого окна).
pub fn set_low_memory(view: &ICoreWebView2, low: bool) {
    let level = if low {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
    } else {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
    };
    // SAFETY: вызов из потока окна.
    unsafe {
        if let Ok(view) = view.cast::<ICoreWebView2_19>() {
            let _ = view.SetMemoryUsageTargetLevel(level);
        }
    }
}

pub fn open_downloads(view: &ICoreWebView2) {
    // SAFETY: вызов из потока окна.
    unsafe {
        if let Ok(view) = view.cast::<ICoreWebView2_9>() {
            let _ = view.OpenDefaultDownloadDialog();
        }
    }
}

/// Номера процессов движка, чтобы посчитать их память.
pub fn engine_processes(environment: &ICoreWebView2Environment) -> Vec<u32> {
    // SAFETY: вызов из потока окна.
    unsafe {
        let list = environment
            .cast::<ICoreWebView2Environment8>()
            .and_then(|environment| environment.GetProcessInfos());
        let Ok(list) = list else { return Vec::new() };
        let mut count = 0;
        if list.Count(&mut count).is_err() {
            return Vec::new();
        }
        (0..count)
            .filter_map(|index| {
                let mut id = 0;
                list.GetValueAtIndex(index).ok()?.ProcessId(&mut id).ok()?;
                u32::try_from(id).ok()
            })
            .collect()
    }
}
