//! Тысячи случайных действий. После каждого проверяется, что ядро и оболочка
//! одинаково понимают, какие страницы существуют и какая из них на экране.

use std::collections::HashSet;

use lumi_core::json::Json;
use lumi_core::{Browser, Clock, Effect, TabEvent, TabId, UpdateEvent, WindowAction};

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    fn pick<'a>(&mut self, list: &[&'a str]) -> &'a str {
        list[self.below(list.len() as u64) as usize]
    }

    fn flag(&mut self) -> bool {
        self.below(2) == 0
    }
}

/// То, что делала бы настоящая оболочка.
#[derive(Default)]
struct Shell {
    pages: HashSet<TabId>,
    visible: HashSet<TabId>,
    closed: bool,
}

impl Shell {
    fn apply(&mut self, core: &Browser, effects: &[Effect], log: &str) {
        for effect in effects {
            let exists = |id: &TabId| {
                assert!(self.pages.contains(id), "{log}: нет страницы для {effect:?}");
            };
            match effect {
                Effect::Create { id, url, .. } => {
                    assert!(!url.starts_with("lumi:"), "{log}: страница для {url}");
                    assert!(self.pages.insert(*id), "{log}: повторное создание {id}");
                }
                Effect::Destroy { id } => {
                    assert!(self.pages.remove(id), "{log}: удаление несуществующей {id}");
                    self.visible.remove(id);
                }
                Effect::Show { id } => {
                    exists(id);
                    self.visible.insert(*id);
                }
                Effect::Hide { id, .. } => {
                    exists(id);
                    self.visible.remove(id);
                }
                Effect::Suspend { id } => {
                    exists(id);
                    assert!(!self.visible.contains(id), "{log}: усыпляется видимая {id}");
                }
                Effect::FocusContent { id } => {
                    exists(id);
                    assert!(self.visible.contains(id), "{log}: фокус на скрытую {id}");
                }
                Effect::Navigate { id, .. }
                | Effect::GoBack { id }
                | Effect::GoForward { id }
                | Effect::Reload { id }
                | Effect::Stop { id }
                | Effect::SetMuted { id, .. }
                | Effect::Print { id }
                | Effect::DevTools { id } => exists(id),
                Effect::TabMenu { id, .. } => {
                    assert!(core.tabs().iter().any(|t| t.id == *id), "{log}: меню без вкладки");
                }
                Effect::Window(WindowAction::Close) => self.closed = true,
                Effect::CallUi { json, .. } => assert!(Json::parse(json).is_some(), "{log}: {json}"),
                _ => {}
            }
        }
    }

    fn check(&self, core: &Browser, minimized: bool, log: &str) {
        if self.closed {
            return;
        }
        let tabs = core.tabs();
        let active = tabs.iter().find(|t| t.id == core.active_id());
        assert!(active.is_some(), "{log}: нет активной вкладки");
        let with_view: HashSet<TabId> = tabs.iter().filter(|t| t.has_view()).map(|t| t.id).collect();
        assert_eq!(with_view, self.pages, "{log}: списки страниц разошлись");
        let shown: HashSet<TabId> = core.visible().into_iter().collect();
        assert_eq!(shown, self.visible, "{log}: на экране не та страница");
        if let Some(id) = core.visible() {
            assert!(id == core.active_id() && !minimized, "{log}: видна не активная");
        }
        if let Some(tab) = active.filter(|t| t.has_view() && !minimized) {
            assert_eq!(core.visible(), Some(tab.id), "{log}: активная страница не показана");
        }
        let first_plain = tabs.iter().position(|t| !t.pinned).unwrap_or(tabs.len());
        assert!(tabs[first_plain..].iter().all(|t| !t.pinned), "{log}: закреплённые вперемешку");
        let ids: HashSet<TabId> = tabs.iter().map(|t| t.id).collect();
        assert_eq!(ids.len(), tabs.len(), "{log}: одинаковые номера вкладок");
        assert!(Json::parse(&core.state_json()).is_some(), "{log}: состояние не JSON");
        assert!(Json::parse(&core.session_json()).is_some(), "{log}: сессия не JSON");
    }
}

const URLS: &[&str] = &[
    "https://a.com/", "https://b.org/x?q=1", "youtube.com", "поиск слов", "lumi://settings",
    "lumi://newtab", "lumi://history", "about:blank", "javascript:alert(1)", "file:///c:/x",
    "view-source:https://a.com/", "   ", "http://[::1", "a b\"c\\d\u{2028}",
];
const COMMANDS: &[&str] = &[
    "newTab", "newPrivate", "closeTab", "reopen", "nextTab", "prevTab", "tab1", "tab3", "tab9",
    "lastTab", "focusAddress", "bookmark", "bookmarksBar", "settings", "history", "bookmarks",
    "about", "back", "forward", "reload", "stop", "print", "devtools", "downloads",
    "freeMemory", "fullscreen", "checkUpdate", "installUpdate", "nonsense",
];
const ACTIONS: &[&str] = &[
    "reload", "duplicate", "pin", "mute", "sleep", "close", "closeOthers", "closeRight", "reopen", "",
];

fn run(seed: u64) {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut core = Browser::from_files(None, None, None);
    let mut shell = Shell::default();
    let mut clock = Clock { mono: 0, unix: 1_790_000_000 };
    let mut minimized = false;
    let effects = core.start(None, None, clock);
    shell.apply(&core, &effects, "start");
    shell.check(&core, minimized, "start");

    for step in 0..250 {
        let known: Vec<TabId> = core.tabs().iter().map(|t| t.id).collect();
        let id = if known.is_empty() || rng.below(10) == 0 {
            rng.below(60) as TabId
        } else {
            known[rng.below(known.len() as u64) as usize]
        };
        let message = |pairs: Vec<(&str, Json)>| {
            let mut text = String::from("{");
            for (i, (key, value)) in pairs.iter().enumerate() {
                if i > 0 {
                    text.push(',');
                }
                text.push_str(&format!("\"{key}\":{value}"));
            }
            text.push('}');
            text
        };
        let kind = rng.below(15);
        let what;
        let effects = match kind {
            0 | 1 => {
                what = format!("command {}", rng.pick(COMMANDS));
                core.command(what.trim_start_matches("command "), clock)
            }
            2 => {
                let action = rng.pick(ACTIONS);
                what = format!("menu {id} {action}");
                core.menu_action(id, action, clock)
            }
            3 => {
                let t = rng.pick(&["activate", "close", "mute", "tabMenu", "move"]);
                what = message(vec![("type", t.into()), ("id", id.into()), ("index", rng.below(12).into())]);
                core.ui_message(&what, clock)
            }
            4 => {
                if rng.flag() {
                    let input = rng.pick(URLS);
                    what = format!("external {input}");
                    core.open_external(input, clock)
                } else {
                    what = message(vec![("type", "navigate".into()), ("input", rng.pick(URLS).into())]);
                    core.ui_message(&what, clock)
                }
            }
            5 => {
                what = message(vec![
                    ("type", "open".into()),
                    ("url", rng.pick(URLS).into()),
                    ("newTab", rng.flag().into()),
                    ("background", rng.flag().into()),
                ]);
                core.ui_message(&what, clock)
            }
            6 => {
                let url = rng.pick(URLS);
                let background = rng.flag();
                what = format!("new_window {id} {url} {background}");
                core.new_window(id, url, background, clock)
            }
            7..=9 => {
                let event = match rng.below(10) {
                    0 => TabEvent::Title(rng.pick(&["", "Название", "about:blank"]).into()),
                    1 => TabEvent::Url(rng.pick(URLS).into()),
                    2 => TabEvent::Loading(rng.flag()),
                    3 => TabEvent::History { back: rng.flag(), forward: rng.flag() },
                    4 => TabEvent::Favicon("https://a.com/f.ico".into()),
                    5 => TabEvent::Audio(rng.flag()),
                    6 => TabEvent::Fullscreen(rng.flag()),
                    7 => TabEvent::SuspendFailed,
                    8 => TabEvent::CreateFailed,
                    _ => TabEvent::Url("https://c.net/page".into()),
                };
                what = format!("event {id} {event:?}");
                // Настоящая оболочка при неудаче страницу не хранит.
                if event == TabEvent::CreateFailed {
                    if !shell.pages.remove(&id) {
                        continue;
                    }
                    shell.visible.remove(&id);
                }
                core.tab_event(id, event, clock)
            }
            10 => {
                minimized = rng.below(3) == 0;
                what = format!("window minimized={minimized}");
                core.window_changed(rng.flag(), minimized, clock)
            }
            11 => {
                clock.mono += rng.below(900);
                clock.unix += 60;
                what = "tick".into();
                core.tick(clock)
            }
            12 => {
                let mode = rng.pick(&["minimum", "balance", "maximum"]);
                what = message(vec![("type", "setSetting".into()), ("key", "memoryMode".into()), ("value", mode.into())]);
                core.ui_message(&what, clock)
            }
            13 => {
                // Обновление: источник, ответы GitHub и сбои, в любом порядке.
                let reply = r#"{"tag_name":"v99.0.0","assets":[{"name":"Lumi.exe","browser_download_url":"https://github.com/ivan/lumi/releases/download/v99.0.0/Lumi.exe","digest":"sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}]}"#;
                match rng.below(6) {
                    0 => {
                        let repo = rng.pick(&["ivan/lumi", "", "x y", "https://github.com/ivan/lumi"]);
                        what = message(vec![("type", "setSetting".into()), ("key", "updateRepo".into()), ("value", repo.into())]);
                        core.ui_message(&what, clock)
                    }
                    1 => {
                        what = "update Checked".into();
                        core.update_event(UpdateEvent::Checked(reply.into()));
                        Vec::new()
                    }
                    2 => {
                        what = "update Checked garbage".into();
                        core.update_event(UpdateEvent::Checked(rng.pick(&["", "{", "[]", "{\"tag_name\":1}"]).into()));
                        Vec::new()
                    }
                    3 => {
                        what = "update NoReleases".into();
                        core.update_event(UpdateEvent::NoReleases);
                        Vec::new()
                    }
                    4 => {
                        what = "update Failed".into();
                        core.update_event(UpdateEvent::Failed("сбой".into()));
                        Vec::new()
                    }
                    _ => {
                        what = "update restart-save".into();
                        let _ = core.save_for_restart();
                        Vec::new()
                    }
                }
            }
            _ => {
                let t = rng.pick(&["ready", "getHistory", "clearData", "removeBookmark"]);
                what = message(vec![("type", t.into()), ("history", rng.flag().into())]);
                core.ui_message(&what, clock)
            }
        };
        let log = format!("seed {seed}, шаг {step}, {what}");
        shell.apply(&core, &effects, &log);
        shell.check(&core, minimized, &log);

        // Окно закрылось: сохраняем и запускаем заново.
        if shell.closed {
            let files = core.shutdown();
            let read = |name: &str| files.iter().find(|f| f.0 == name).map(|f| f.1.as_str());
            let mut next = Browser::from_files(read("settings.json"), read("bookmarks.json"), read("history.json"));
            shell = Shell::default();
            minimized = false;
            let effects = next.start(read("session.json"), None, clock);
            shell.apply(&next, &effects, &log);
            shell.check(&next, minimized, &log);
            core = next;
        }
    }
}

#[test]
fn random_actions_keep_core_and_shell_in_step() {
    for seed in 1..=1500 {
        run(seed);
    }
}

#[test]
fn random_bytes_do_not_crash_parsers() {
    let mut rng = Rng(7);
    let alphabet: Vec<char> = "{}[]\":,\\ /.?#@%&=+-_abcxyz0123456789тест\u{0}\u{1F600}:.//httpwfile "
        .chars()
        .collect();
    let mut core = Browser::from_files(None, None, None);
    for _ in 0..40_000 {
        let text: String = (0..rng.below(40))
            .map(|_| alphabet[rng.below(alphabet.len() as u64) as usize])
            .collect();
        let _ = Json::parse(&text);
        let _ = lumi_core::urls::resolve(&text, "google");
        let _ = lumi_core::urls::host(&text);
        let _ = core.ui_message(&text, Clock::default());
        let _ = lumi_core::update::parse_release("ivan/lumi", &text);
        let _ = lumi_core::update::clean_repo(&text);
        let _ = lumi_core::update::parse_checksum(&text);
        let _ = Browser::from_files(Some(&text), Some(&text), Some(&text));
        let _ = Browser::from_files(None, None, None).start(Some(&text), Some(&text), Clock::default());
    }
}
