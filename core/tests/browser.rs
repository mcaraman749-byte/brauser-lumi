//! Проверки поведения браузера без Windows: что именно просят сделать оболочку.

use lumi_core::json::Json;
use lumi_core::tabs::Life;
use lumi_core::update::VERSION;
use lumi_core::{Browser, Clock, Effect, TabEvent, TabId, UpdateEvent, WindowAction};

fn at(seconds: u64) -> Clock {
    Clock {
        mono: seconds,
        unix: 1_700_000_000 + seconds,
    }
}

fn start() -> Browser {
    let mut b = Browser::from_files(None, None, None);
    // В сборке на GitHub репозиторий для обновлений задан заранее, и проверка
    // обновлений, идущая сама по себе, портила бы тесты о другом.
    b.settings.auto_update = false;
    b.start(None, None, at(0));
    b
}

fn send(b: &mut Browser, message: Json, clock: Clock) -> Vec<Effect> {
    b.ui_message(&message.to_string(), clock)
}

fn go(b: &mut Browser, input: &str, clock: Clock) -> Vec<Effect> {
    send(
        b,
        Json::obj([("type", "navigate".into()), ("input", input.into())]),
        clock,
    )
}

fn set(b: &mut Browser, key: &str, value: Json, clock: Clock) -> Vec<Effect> {
    send(
        b,
        Json::obj([
            ("type", "setSetting".into()),
            ("key", key.into()),
            ("value", value),
        ]),
        clock,
    )
}

/// Новая вкладка + переход. Возвращает номер вкладки.
fn web_tab(b: &mut Browser, site: &str, clock: Clock) -> TabId {
    if b.tabs().iter().any(|t| t.id == b.active_id() && t.is_web()) {
        b.command("newTab", clock);
    }
    go(b, site, clock);
    b.active_id()
}

fn life(b: &Browser, id: TabId) -> Life {
    b.tabs().iter().find(|t| t.id == id).unwrap().life
}

fn url(b: &Browser, id: TabId) -> String {
    b.tabs().iter().find(|t| t.id == id).unwrap().url.clone()
}

fn created(fx: &[Effect]) -> usize {
    fx.iter().filter(|e| matches!(e, Effect::Create { .. })).count()
}

#[test]
fn empty_tab_needs_no_webview() {
    let mut b = Browser::from_files(None, None, None);
    let fx = b.start(None, None, at(0));
    assert_eq!(created(&fx), 0);
    assert_eq!(b.tabs().len(), 1);
    assert_eq!(b.visible(), None);
}

#[test]
fn back_to_new_tab_frees_the_webview_and_forward_restores() {
    let mut b = start();
    let id = b.active_id();
    let fx = go(&mut b, "example.com", at(1));
    assert_eq!(
        fx,
        [
            Effect::Create {
                id,
                url: "https://example.com".into(),
                private: false
            },
            Effect::Show { id },
            Effect::FocusContent { id },
        ]
    );
    let fx = b.command("back", at(2));
    assert!(fx.contains(&Effect::Destroy { id }));
    assert_eq!(url(&b, id), "lumi://newtab");
    let fx = b.command("forward", at(3));
    assert_eq!(created(&fx), 1);
    assert_eq!(url(&b, id), "https://example.com");
}

#[test]
fn switching_hides_one_and_shows_another() {
    let mut b = start();
    let a = web_tab(&mut b, "a.com", at(0));
    let c = web_tab(&mut b, "c.com", at(1));
    let fx = send(
        &mut b,
        Json::obj([("type", "activate".into()), ("id", a.into())]),
        at(2),
    );
    assert_eq!(
        fx,
        [
            Effect::Hide {
                id: c,
                low_memory: true
            },
            Effect::Show { id: a },
            Effect::FocusContent { id: a },
        ]
    );
}

#[test]
fn minimum_mode_suspends_then_unloads() {
    let mut b = start();
    set(&mut b, "memoryMode", "minimum".into(), at(0));
    let a = web_tab(&mut b, "a.com", at(0));
    b.tab_event(a, TabEvent::Loading(false), at(1));
    web_tab(&mut b, "c.com", at(10));

    assert!(b.tick(at(20)).is_empty());
    assert_eq!(b.tick(at(41)), [Effect::Suspend { id: a }]);
    assert_eq!(life(&b, a), Life::Suspended);
    assert!(b.tick(at(42)).is_empty());
    assert_eq!(b.tick(at(611)), [Effect::Destroy { id: a }]);
    assert_eq!(life(&b, a), Life::Unloaded);

    // Возврат на выгруженную вкладку загружает её заново.
    let fx = send(
        &mut b,
        Json::obj([("type", "activate".into()), ("id", a.into())]),
        at(700),
    );
    assert_eq!(created(&fx), 1);
}

#[test]
fn failed_suspend_is_retried_later() {
    let mut b = start();
    set(&mut b, "memoryMode", "minimum".into(), at(0));
    let a = web_tab(&mut b, "a.com", at(0));
    b.tab_event(a, TabEvent::Loading(false), at(0));
    web_tab(&mut b, "c.com", at(0));
    b.tick(at(40));
    b.tab_event(a, TabEvent::SuspendFailed, at(40));
    assert_eq!(life(&b, a), Life::Live);
    assert!(b.tick(at(50)).is_empty());
    assert_eq!(b.tick(at(101)), [Effect::Suspend { id: a }]);
}

#[test]
fn music_pins_and_exceptions_are_protected() {
    let mut b = start();
    set(&mut b, "memoryMode", "minimum".into(), at(0));
    set(&mut b, "maxLoadedTabs", Json::Num(10.0), at(0));
    set(
        &mut b,
        "neverSleep",
        [Json::from("keep.com")].into_iter().collect(),
        at(0),
    );
    let music = web_tab(&mut b, "music.com", at(0));
    let pinned = web_tab(&mut b, "pinned.com", at(0));
    let kept = web_tab(&mut b, "www.keep.com", at(0));
    web_tab(&mut b, "front.com", at(0));
    b.tab_event(music, TabEvent::Audio(true), at(0));
    b.menu_action(pinned, "pin", at(0));

    b.tick(at(10_000));
    assert_eq!(life(&b, music), Life::Live);
    assert_eq!(life(&b, kept), Life::Live);
    assert_eq!(life(&b, pinned), Life::Suspended); // спит, но не выгружается
}

#[test]
fn limit_of_loaded_tabs() {
    let mut b = start();
    set(&mut b, "memoryMode", "minimum".into(), at(0));
    let ids: Vec<TabId> = (0..5)
        .map(|i| {
            let id = web_tab(&mut b, &format!("site{i}.com"), at(i));
            b.tab_event(id, TabEvent::Loading(false), at(i));
            id
        })
        .collect();
    b.tick(at(6));
    assert_eq!(life(&b, ids[0]), Life::Unloaded);
    assert_eq!(life(&b, ids[1]), Life::Unloaded);
    assert_eq!(b.tabs().iter().filter(|t| t.has_view()).count(), 3);
}

#[test]
fn maximum_mode_keeps_everything() {
    let mut b = start();
    set(&mut b, "memoryMode", "maximum".into(), at(0));
    for i in 0..20 {
        web_tab(&mut b, &format!("site{i}.com"), at(i));
    }
    assert!(b.tick(at(1_000_000)).is_empty());
}

#[test]
fn session_restores_lazily() {
    let mut b = start();
    let a = web_tab(&mut b, "a.com", at(0));
    web_tab(&mut b, "b.com", at(0));
    web_tab(&mut b, "c.com", at(0));
    b.tab_event(a, TabEvent::Title("Сайт A".into()), at(1));
    send(
        &mut b,
        Json::obj([("type", "activate".into()), ("id", a.into())]),
        at(2),
    );
    let saved = b.session_json();

    let mut again = Browser::from_files(None, None, None);
    let fx = again.start(Some(&saved), None, at(0));
    assert_eq!(created(&fx), 1);
    assert_eq!(again.tabs().len(), 3);
    let active = again.active_id();
    assert_eq!(url(&again, active), "https://a.com");
    assert_eq!(again.tabs()[0].title, "Сайт A");
}

#[test]
fn private_tabs_leave_no_trace() {
    let mut b = start();
    b.command("newPrivate", at(0));
    go(&mut b, "secret.com", at(0));
    let id = b.active_id();
    b.tab_event(id, TabEvent::Url("https://secret.com/page".into()), at(1));
    b.tab_event(id, TabEvent::Title("Секрет".into()), at(1));
    b.tab_event(
        id,
        TabEvent::Favicon("https://secret.com/favicon.ico".into()),
        at(1),
    );
    b.new_window(id, "https://secret.com/child", false, at(2));
    assert!(b.tabs().last().unwrap().private);
    assert!(b.tabs().iter().all(|t| t.favicon.is_empty()));
    b.command("closeTab", at(3));

    for (name, content) in b.shutdown() {
        assert!(!content.contains("secret"), "{name}: {content}");
    }
    assert!(!b.state_json().contains("\"canReopen\":true"));
}

#[test]
fn closing_tabs() {
    let mut b = start();
    let a = web_tab(&mut b, "a.com", at(0));
    let c = web_tab(&mut b, "c.com", at(0));
    let d = web_tab(&mut b, "d.com", at(0));
    send(
        &mut b,
        Json::obj([("type", "activate".into()), ("id", c.into())]),
        at(0),
    );
    b.command("closeTab", at(1));
    assert_eq!(b.active_id(), d, "активной становится соседняя справа");
    b.command("reopen", at(2));
    let reopened = b.active_id();
    assert_eq!(url(&b, reopened), "https://c.com");
    assert_eq!(b.tabs()[1].id, reopened, "на прежнее место");

    b.menu_action(a, "closeOthers", at(3));
    assert_eq!(b.tabs().len(), 1);
    let fx = b.command("closeTab", at(4));
    assert!(fx.contains(&Effect::Window(WindowAction::Close)));
}

#[test]
fn dragging_respects_pinned_zone() {
    let mut b = start();
    let a = web_tab(&mut b, "a.com", at(0));
    let c = web_tab(&mut b, "c.com", at(0));
    let d = web_tab(&mut b, "d.com", at(0));
    b.menu_action(d, "pin", at(0));
    let order = |b: &Browser| b.tabs().iter().map(|t| t.id).collect::<Vec<_>>();
    assert_eq!(order(&b), [d, a, c]);

    let drag = |b: &mut Browser, id: TabId, to: u32| {
        send(
            b,
            Json::obj([
                ("type", "move".into()),
                ("id", id.into()),
                ("index", to.into()),
            ]),
            at(1),
        );
    };
    drag(&mut b, c, 0);
    assert_eq!(order(&b), [d, c, a]);
    drag(&mut b, d, 2);
    assert_eq!(order(&b), [d, c, a]);
    drag(&mut b, c, 99);
    assert_eq!(order(&b), [d, a, c]);
}

#[test]
fn links_open_next_to_parent_and_cannot_reach_files() {
    let mut b = start();
    let a = web_tab(&mut b, "a.com", at(0));
    let z = web_tab(&mut b, "z.com", at(0));
    b.new_window(a, "https://one.com", true, at(1));
    b.new_window(a, "https://two.com", true, at(1));
    let urls: Vec<&str> = b.tabs().iter().map(|t| t.url.as_str()).collect();
    assert_eq!(
        urls,
        ["https://a.com", "https://one.com", "https://two.com", "https://z.com"]
    );
    assert_eq!(b.active_id(), z);
    assert!(b.new_window(a, "file:///C:/secret.txt", false, at(2)).is_empty());
    assert!(b.new_window(a, "lumi://settings", false, at(2)).is_empty());
}

#[test]
fn minimum_mode_loads_background_links_only_when_opened() {
    let mut b = start();
    set(&mut b, "memoryMode", "minimum".into(), at(0));
    let a = web_tab(&mut b, "a.com", at(0));
    assert_eq!(created(&b.new_window(a, "https://later.com", true, at(1))), 0);
    set(&mut b, "memoryMode", "balance".into(), at(2));
    assert_eq!(created(&b.new_window(a, "https://now.com", true, at(3))), 1);
}

#[test]
fn video_fullscreen_covers_the_window() {
    let mut b = start();
    let a = web_tab(&mut b, "a.com", at(0));
    assert_eq!(b.content_rect(1000, 800, 1.0), (4, 88, 992, 708));
    let fx = b.tab_event(a, TabEvent::Fullscreen(true), at(1));
    assert_eq!(fx, [Effect::Fullscreen(true), Effect::Layout]);
    assert_eq!(b.content_rect(1000, 800, 1.0), (0, 0, 1000, 800));
    b.tab_event(a, TabEvent::Fullscreen(false), at(2));
    assert_eq!(b.content_rect(1000, 800, 1.0), (4, 88, 992, 708));
}

#[test]
fn layout_follows_ui_and_scale() {
    let mut b = start();
    let fx = send(
        &mut b,
        Json::obj([
            ("type", "layout".into()),
            ("top", 100u32.into()),
            ("right", 320u32.into()),
        ]),
        at(0),
    );
    assert_eq!(fx, [Effect::Layout]);
    assert_eq!(b.content_rect(1500, 1000, 1.5), (6, 150, 1008, 844));
    b.window_changed(true, false, at(1));
    assert_eq!(b.content_rect(1500, 1000, 1.5), (0, 150, 1020, 850));
}

#[test]
fn minimized_window_hides_the_page() {
    let mut b = start();
    let a = web_tab(&mut b, "a.com", at(0));
    assert_eq!(
        b.window_changed(false, true, at(1)),
        [
            Effect::Hide {
                id: a,
                low_memory: true
            },
            Effect::TrimMemory
        ]
    );
    assert!(b.window_changed(false, false, at(2)).contains(&Effect::Show { id: a }));
}

#[test]
fn free_memory_button() {
    let mut b = start();
    let a = web_tab(&mut b, "a.com", at(0));
    let c = web_tab(&mut b, "c.com", at(0));
    let fx = b.command("freeMemory", at(1));
    assert_eq!(fx, [Effect::Destroy { id: a }, Effect::TrimMemory]);
    assert_eq!(life(&b, c), Life::Live);
}

#[test]
fn events_from_unloaded_tabs_are_ignored() {
    let mut b = start();
    let a = web_tab(&mut b, "a.com", at(0));
    web_tab(&mut b, "c.com", at(0));
    b.command("freeMemory", at(1));
    b.tab_event(a, TabEvent::Title("поздно".into()), at(2));
    assert_ne!(b.tabs()[0].title, "поздно");
}

#[test]
fn history_and_bookmarks_survive_restart() {
    let mut b = start();
    let a = web_tab(&mut b, "a.com", at(0));
    b.tab_event(a, TabEvent::Url("https://a.com/".into()), at(1));
    b.tab_event(a, TabEvent::Title("Главная".into()), at(1));
    b.command("bookmark", at(2));
    let files = b.take_unsaved();
    let file = |name: &str| {
        files
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, content)| content.as_str())
    };

    let mut again = Browser::from_files(None, file("bookmarks.json"), file("history.json"));
    again.start(None, None, at(0));
    let state = Json::parse(&again.state_json()).unwrap();
    assert_eq!(state.get("bookmarks").unwrap().items()[0].str("title"), "Главная");
    let fx = send(
        &mut again,
        Json::obj([("type", "getHistory".into()), ("query", "глав".into())]),
        at(1),
    );
    assert!(matches!(&fx[..], [Effect::CallUi { name: "history", json }] if json.contains("a.com")));
}

#[test]
fn wallpaper_upload_accepts_only_jpeg() {
    let mut b = start();
    let upload = |b: &mut Browser, data: &str| {
        send(
            b,
            Json::obj([("type", "uploadWallpaper".into()), ("data", data.into())]),
            at(0),
        )
    };
    let fx = upload(&mut b, "data:image/jpeg;base64,/9j/4AAQ");
    assert!(matches!(&fx[..], [Effect::SaveWallpaper(bytes)] if bytes.len() == 6));
    assert_eq!(b.settings.wallpaper, "custom");
    assert_eq!(b.settings.wallpaper_rev, 1);
    assert!(upload(&mut b, "data:image/jpeg;base64,THVtaQ==").is_empty());
    assert!(upload(&mut b, "data:text/html;base64,/9j/").is_empty());
}

#[test]
fn garbage_is_harmless() {
    let mut b = start();
    for raw in [
        "",
        "{",
        "[]",
        "null",
        r#"{"type":"close","id":999}"#,
        r#"{"type":"move","id":1,"index":-5}"#,
        r#"{"type":"layout","top":1e9,"right":-1}"#,
        r#"{"type":"open","url":"javascript:alert(1)"}"#,
        r#"{"type":"command","name":"tab0"}"#,
        r#"{"type":"command","name":"tab9999999999999999999999"}"#,
    ] {
        b.ui_message(raw, at(0));
    }
    assert_eq!(b.tabs().len(), 1);
    assert_eq!(url(&b, b.active_id()), "lumi://newtab");
    assert!(Json::parse(&b.state_json()).is_some());
}

#[test]
fn settings_page_is_a_single_tab() {
    let mut b = start();
    b.command("settings", at(0));
    assert_eq!(b.tabs().len(), 1, "пустая вкладка превращается в настройки");
    web_tab(&mut b, "a.com", at(1));
    b.command("newTab", at(2));
    b.command("settings", at(3));
    let settings = b.tabs().iter().filter(|t| t.url == "lumi://settings").count();
    assert_eq!(settings, 1);
}

#[test]
fn external_link_opens_a_new_tab_and_ignores_scripts() {
    let mut b = start();
    let before = b.tabs().len();
    let fx = b.open_external("https://example.com/a", at(1));
    assert_eq!(b.tabs().len(), before + 1);
    assert!(fx.iter().any(|e| matches!(e, Effect::Create { url, .. } if url == "https://example.com/a")));
    // Это поисковый запрос, а не выполнение кода.
    let fx = b.open_external("javascript:alert(1)", at(2));
    assert!(fx.iter().all(|e| !matches!(e, Effect::Create { url, .. } if url.starts_with("javascript:"))));
    assert!(b.open_external("   ", at(3)).is_empty());
}

#[test]
fn memory_is_trimmed_when_window_is_minimized_and_on_request() {
    let mut b = start();
    go(&mut b, "example.com", at(1));
    let fx = b.window_changed(false, true, at(2));
    assert!(fx.contains(&Effect::TrimMemory));
    let fx = b.window_changed(false, false, at(3));
    assert!(!fx.contains(&Effect::TrimMemory));
    let fx = b.command("freeMemory", at(4));
    assert!(fx.contains(&Effect::TrimMemory));
    // В режиме «Максимум» свёрнутое окно ничего не трогает.
    set(&mut b, "memoryMode", "maximum".into(), at(5));
    let fx = b.window_changed(false, true, at(6));
    assert!(!fx.contains(&Effect::TrimMemory));
}

// ───────────── обновление ─────────────

const SUM: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn release_reply(version: &str) -> String {
    format!(
        r#"{{"tag_name":"v{version}","draft":false,"prerelease":false,"body":"Быстрее","assets":[{{"name":"Lumi.exe","browser_download_url":"https://github.com/ivan/lumi/releases/download/v{version}/Lumi.exe","digest":"sha256:{SUM}"}}]}}"#
    )
}

fn update_state(b: &Browser) -> Json {
    Json::parse(&b.state_json()).unwrap().get("update").unwrap().clone()
}

fn update_phase(b: &Browser) -> String {
    update_state(b).str("state").to_string()
}

fn with_repo() -> Browser {
    let mut b = start();
    set(&mut b, "updateRepo", "https://github.com/ivan/lumi".into(), at(0));
    b
}

fn checks(fx: &[Effect]) -> usize {
    fx.iter().filter(|e| matches!(e, Effect::CheckUpdate { .. })).count()
}

#[test]
fn update_check_needs_a_repository() {
    let mut b = start();
    set(&mut b, "updateRepo", "".into(), at(0));
    assert_eq!(update_phase(&b), "idle");
    let fx = b.command("checkUpdate", at(1));
    assert_eq!(checks(&fx), 0);
    let state = update_state(&b);
    assert_eq!(state.str("state"), "failed");
    assert!(state.str("error").contains("репозиторий"));
    // Само по себе (без нажатия) молчит и не проверяет.
    let mut quiet = start();
    set(&mut quiet, "updateRepo", "".into(), at(0));
    assert_eq!(checks(&quiet.tick(at(10))), 0);
    assert_eq!(update_phase(&quiet), "idle");
}

#[test]
fn new_version_is_offered_then_installed() {
    let mut b = with_repo();
    let repo = Json::parse(&b.state_json()).unwrap().get("settings").unwrap().str("updateRepo").to_string();
    assert_eq!(repo, "ivan/lumi");

    let fx = b.command("checkUpdate", at(10));
    assert_eq!(fx, vec![Effect::CheckUpdate { repo: "ivan/lumi".into() }]);
    assert_eq!(update_phase(&b), "checking");
    // Пока идёт проверка, вторая не начинается.
    assert!(b.command("checkUpdate", at(11)).is_empty());
    assert!(b.command("installUpdate", at(11)).is_empty());

    b.update_event(UpdateEvent::Checked(release_reply("99.0.0")));
    let state = update_state(&b);
    assert_eq!(state.str("state"), "available");
    assert_eq!(state.str("latest"), "99.0.0");
    assert_eq!(state.str("current"), VERSION);
    assert_eq!(state.str("notes"), "Быстрее");

    let fx = b.command("installUpdate", at(12));
    assert_eq!(fx.len(), 1);
    match &fx[0] {
        Effect::InstallUpdate(release) => {
            assert_eq!(release.version, "99.0.0");
            assert_eq!(release.sha256.as_deref(), Some(SUM));
        }
        other => panic!("ждали InstallUpdate, получили {other:?}"),
    }
    assert_eq!(update_phase(&b), "installing");
    assert!(b.command("installUpdate", at(13)).is_empty(), "второй раз не ставим");
    assert!(b.command("checkUpdate", at(13)).is_empty(), "во время установки не проверяем");

    // Установка не удалась: предложение остаётся, причина видна.
    b.update_event(UpdateEvent::Failed("Нет места на диске.".into()));
    let state = update_state(&b);
    assert_eq!(state.str("state"), "available");
    assert_eq!(state.str("error"), "Нет места на диске.");
    // Запоздалая весть не в свою фазу ничего не меняет.
    b.update_event(UpdateEvent::Failed("лишнее".into()));
    assert_eq!(update_state(&b).str("error"), "Нет места на диске.");
    assert_eq!(b.command("installUpdate", at(14)).len(), 1);
}

#[test]
fn same_or_older_version_means_up_to_date() {
    for version in [VERSION, "0.0.1"] {
        let mut b = with_repo();
        b.command("checkUpdate", at(1));
        b.update_event(UpdateEvent::Checked(release_reply(version)));
        assert_eq!(update_phase(&b), "uptodate", "{version}");
        assert!(b.command("installUpdate", at(2)).is_empty());
    }
}

#[test]
fn bad_answers_become_readable_errors() {
    let mut b = with_repo();
    for event in [
        UpdateEvent::Checked("<html>502</html>".into()),
        UpdateEvent::Checked(release_reply("99.0.0").replace("ivan/lumi", "other/lumi")),
        UpdateEvent::NoReleases,
        UpdateEvent::Failed("Нет связи с GitHub.".into()),
    ] {
        b.command("checkUpdate", at(1));
        b.update_event(event.clone());
        let state = update_state(&b);
        assert_eq!(state.str("state"), "failed", "{event:?}");
        assert!(!state.str("error").is_empty(), "{event:?}");
        assert!(b.command("installUpdate", at(2)).is_empty());
    }
}

#[test]
fn auto_check_runs_every_six_hours_and_can_be_switched_off() {
    let mut b = with_repo();
    assert_eq!(checks(&b.tick(at(1))), 0, "в этих тестах проверка по умолчанию выключена");
    set(&mut b, "autoUpdate", Json::Bool(true), at(1));
    assert_eq!(checks(&b.tick(at(5))), 1);
    assert_eq!(checks(&b.tick(at(10))), 0, "проверка уже идёт");
    b.update_event(UpdateEvent::Checked(release_reply(VERSION)));
    assert_eq!(checks(&b.tick(at(100))), 0);
    assert_eq!(checks(&b.tick(at(5 + 6 * 3600 - 1))), 0);
    assert_eq!(checks(&b.tick(at(5 + 6 * 3600))), 1);
    // Сбой тоже считается попыткой: до следующих шести часов не долбим GitHub.
    b.update_event(UpdateEvent::Failed("Нет связи с GitHub.".into()));
    assert_eq!(checks(&b.tick(at(7 * 3600))), 0);

    set(&mut b, "autoUpdate", Json::Bool(false), at(7 * 3600));
    assert_eq!(checks(&b.tick(at(30 * 3600))), 0);
    // Вручную проверить можно всё равно.
    assert_eq!(checks(&b.command("checkUpdate", at(30 * 3600))), 1);
}

#[test]
fn changing_the_repository_forgets_old_findings() {
    let mut b = with_repo();
    b.command("checkUpdate", at(1));
    b.update_event(UpdateEvent::Checked(release_reply("99.0.0")));
    assert_eq!(update_phase(&b), "available");
    set(&mut b, "updateRepo", "someone/else".into(), at(2));
    let state = update_state(&b);
    assert_eq!(state.str("state"), "idle");
    assert_eq!(state.get("latest"), Some(&Json::Null));
    // Неверное значение не меняет ничего.
    set(&mut b, "updateRepo", "не репозиторий".into(), at(3));
    let settings = Json::parse(&b.state_json()).unwrap().get("settings").unwrap().clone();
    assert_eq!(settings.str("updateRepo"), "someone/else");
}

#[test]
fn restart_after_update_brings_tabs_back_even_if_restore_is_off() {
    let session = r#"{"active":1,"tabs":[{"url":"https://a.com/","title":"A"},{"url":"https://b.org/","title":"B"}]}"#;
    let off = Some(r#"{"restoreSession":false}"#);

    let mut plain = Browser::from_files(off, None, None);
    plain.start(Some(session), None, at(0));
    assert_eq!(plain.tabs().len(), 1, "обычный запуск при выключенном восстановлении");

    let mut after_update = Browser::from_files(off, None, None);
    after_update.restore_once();
    let fx = after_update.start(Some(session), None, at(0));
    assert_eq!(after_update.tabs().len(), 2);
    assert_eq!(created(&fx), 1, "грузится только активная");
    assert_eq!(url(&after_update, after_update.active_id()), "https://b.org/");
}

#[test]
fn saving_for_restart_does_not_wipe_history() {
    let mut b = Browser::from_files(Some(r#"{"clearHistoryOnExit":true}"#), None, None);
    b.start(None, None, at(0));
    let id = web_tab(&mut b, "https://a.com/", at(1));
    b.tab_event(id, TabEvent::Title("A".into()), at(2));
    b.tab_event(id, TabEvent::Loading(false), at(3));
    b.take_unsaved();

    let files = b.save_for_restart();
    assert!(files.iter().any(|f| f.0 == "session.json"));
    assert!(files.iter().all(|f| f.0 != "history.json"), "история не тронута");
    let files = b.shutdown();
    assert!(files.iter().any(|f| f.0 == "history.json"), "при настоящем выходе очищается");
}
