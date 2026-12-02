//! Одна вкладка.

use crate::urls;

pub type TabId = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Life {
    /// WebView2 для вкладки не существует: памяти она не ест.
    Unloaded,
    Live,
    /// Заморожена движком: скрипты стоят, состояние сохранено.
    Suspended,
}

#[derive(Debug, Clone)]
pub struct Tab {
    pub id: TabId,
    pub url: String,
    pub title: String,
    pub favicon: String,
    pub pinned: bool,
    pub private: bool,
    pub loading: bool,
    pub can_back: bool,
    pub can_forward: bool,
    pub audible: bool,
    pub muted: bool,
    pub life: Life,
    /// Вкладка, из страницы которой открыли эту.
    pub opener: Option<TabId>,
    pub hidden_since: u64,
    pub suspend_retry_at: u64,
    /// Внутренняя страница, с которой открыли сайт: «Назад» вернёт на неё.
    pub back_page: Option<String>,
    /// Сайт, с которого вернулись на внутреннюю страницу (для «Вперёд»).
    pub forward_url: Option<String>,
}

impl Tab {
    pub fn new(id: TabId, url: &str) -> Self {
        let title = if urls::is_internal(url) {
            urls::page_title(url).to_string()
        } else {
            urls::host(url).unwrap_or_else(|| url.to_string())
        };
        Tab {
            id,
            url: url.to_string(),
            title,
            favicon: String::new(),
            pinned: false,
            private: false,
            loading: false,
            can_back: false,
            can_forward: false,
            audible: false,
            muted: false,
            life: Life::Unloaded,
            opener: None,
            hidden_since: 0,
            suspend_retry_at: 0,
            back_page: None,
            forward_url: None,
        }
    }

    /// Настоящий сайт (а не внутренняя страница Lumi).
    pub fn is_web(&self) -> bool {
        !urls::is_internal(&self.url)
    }

    /// Есть ли у вкладки свой WebView2.
    pub fn has_view(&self) -> bool {
        self.is_web() && self.life != Life::Unloaded
    }
}
