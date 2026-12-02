//! Логика браузера Lumi без зависимости от Windows и WebView2.
//!
//! Оболочка (крейт `lumi`) передаёт сюда события, а получает список действий
//! [`Effect`]: создать WebView2, усыпить, выгрузить и так далее.

pub mod base64;
pub mod browser;
pub mod json;
pub mod keys;
pub mod memory;
pub mod settings;
pub mod sha256;
pub mod store;
pub mod tabs;
pub mod update;
pub mod urls;

pub use browser::{Browser, Clock, Effect, MenuItem, TabEvent, WindowAction};
pub use tabs::TabId;
pub use update::{Release, UpdateEvent};
