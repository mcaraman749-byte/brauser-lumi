//! Режимы памяти: когда усыплять и выгружать фоновые вкладки.

use crate::tabs::TabId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryMode {
    /// Минимум памяти.
    Minimum,
    /// Баланс (по умолчанию).
    Balance,
    /// Максимум памяти ради скорости.
    Maximum,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    /// Через сколько секунд в фоне усыпить вкладку (состояние сохраняется).
    pub suspend_after: Option<u64>,
    /// Через сколько секунд в фоне выгрузить вкладку совсем.
    pub discard_after: Option<u64>,
    /// Сколько вкладок одновременно держать загруженными (вместе с активной).
    pub max_loaded: Option<usize>,
    /// Просить WebView2 экономить память у скрытых вкладок.
    pub low_memory_hidden: bool,
    /// Не загружать вкладку, открытую в фоне, пока на неё не переключатся.
    pub lazy_background: bool,
}

impl MemoryMode {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "minimum" => Some(Self::Minimum),
            "balance" => Some(Self::Balance),
            "maximum" => Some(Self::Maximum),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Minimum => "minimum",
            Self::Balance => "balance",
            Self::Maximum => "maximum",
        }
    }

    pub fn policy(self) -> Policy {
        match self {
            Self::Minimum => Policy {
                suspend_after: Some(30),
                discard_after: Some(10 * 60),
                max_loaded: Some(3),
                low_memory_hidden: true,
                lazy_background: true,
            },
            Self::Balance => Policy {
                suspend_after: Some(5 * 60),
                discard_after: Some(60 * 60),
                max_loaded: Some(10),
                low_memory_hidden: true,
                lazy_background: false,
            },
            Self::Maximum => Policy {
                suspend_after: None,
                discard_after: None,
                max_loaded: None,
                low_memory_hidden: false,
                lazy_background: false,
            },
        }
    }

    /// Флаги движка. Применяются при запуске браузера.
    ///
    /// SmartScreen и изоляция сайтов остаются включёнными во всех режимах.
    /// wry по умолчанию отключает SmartScreen, поэтому строку задаём сами.
    ///
    /// Что убирается ради памяти:
    /// - запасной процесс страницы, который движок держит про запас (около 40 МБ);
    /// - кэш страниц для кнопки «Назад» (BackForwardCache): быстрый возврат
    ///   назад стоит памяти каждой уже закрытой странице;
    /// - подсказки по оптимизации загрузки, переводчик, поиск устройств для трансляции;
    /// - в режиме «Минимум» ещё и облегчённый режим движка.
    pub fn browser_args(self) -> &'static str {
        match self {
            Self::Minimum => concat!(
                "--disable-features=msWebOOUI,msPdfOOUI,SpareRendererForSitePerProcess,",
                "BackForwardCache,OptimizationHints,Translate,MediaRouter ",
                "--enable-features=RemoveRedirectionBitmap ",
                "--process-per-site --renderer-process-limit=4 ",
                "--enable-low-end-device-mode ",
                "--js-flags=--optimize-for-size"
            ),
            Self::Balance => concat!(
                "--disable-features=msWebOOUI,msPdfOOUI,SpareRendererForSitePerProcess,",
                "OptimizationHints,Translate,MediaRouter ",
                "--enable-features=RemoveRedirectionBitmap ",
                "--process-per-site --renderer-process-limit=8"
            ),
            Self::Maximum => concat!(
                "--disable-features=msWebOOUI,msPdfOOUI ",
                "--enable-features=RemoveRedirectionBitmap"
            ),
        }
    }
}

/// Что планировщику нужно знать о загруженной фоновой вкладке.
#[derive(Debug, Clone, Copy)]
pub struct Candidate {
    pub id: TabId,
    /// Сколько секунд вкладка не на экране.
    pub idle: u64,
    pub suspended: bool,
    pub can_suspend: bool,
    pub can_discard: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Suspend(TabId),
    Discard(TabId),
}

/// `loaded` — все загруженные вкладки, включая активную.
/// Первыми под нож идут те, что дольше всех не открывались.
pub fn plan(policy: &Policy, candidates: &[Candidate], mut loaded: usize) -> Vec<Action> {
    let mut order: Vec<&Candidate> = candidates.iter().collect();
    order.sort_by_key(|c| std::cmp::Reverse(c.idle));

    let mut actions = Vec::new();
    for c in order {
        let over_limit = policy.max_loaded.is_some_and(|max| loaded > max);
        let expired = policy.discard_after.is_some_and(|limit| c.idle >= limit);
        if c.can_discard && (over_limit || expired) {
            actions.push(Action::Discard(c.id));
            loaded = loaded.saturating_sub(1);
        } else if c.can_suspend
            && !c.suspended
            && policy.suspend_after.is_some_and(|limit| c.idle >= limit)
        {
            actions.push(Action::Suspend(c.id));
        }
    }
    actions
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(id: TabId, idle: u64) -> Candidate {
        Candidate {
            id,
            idle,
            suspended: false,
            can_suspend: true,
            can_discard: true,
        }
    }

    #[test]
    fn minimum_suspends_then_discards() {
        let p = MemoryMode::Minimum.policy();
        assert!(plan(&p, &[candidate(1, 10)], 2).is_empty());
        assert_eq!(plan(&p, &[candidate(1, 31)], 2), [Action::Suspend(1)]);
        assert_eq!(plan(&p, &[candidate(1, 601)], 2), [Action::Discard(1)]);
    }

    #[test]
    fn limit_drops_oldest_first() {
        let p = MemoryMode::Minimum.policy();
        let list = [candidate(1, 5), candidate(2, 20), candidate(3, 10), candidate(4, 1)];
        assert_eq!(plan(&p, &list, 5), [Action::Discard(2), Action::Discard(3)]);
    }

    #[test]
    fn maximum_never_touches() {
        let p = MemoryMode::Maximum.policy();
        assert!(plan(&p, &[candidate(1, 1_000_000)], 100).is_empty());
    }

    #[test]
    fn smartscreen_stays_on() {
        for mode in [MemoryMode::Minimum, MemoryMode::Balance, MemoryMode::Maximum] {
            let args = mode.browser_args();
            assert!(!args.contains("SmartScreen") && !args.contains("site-isolation"));
            assert_eq!(args.matches("--disable-features").count(), 1);
        }
    }
}
