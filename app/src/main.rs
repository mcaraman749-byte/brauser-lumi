//! Lumi: окно Windows вокруг ядра `lumi-core` и страниц WebView2.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod assets;
#[cfg(windows)]
mod native;
#[cfg(windows)]
mod page;
#[cfg(windows)]
mod shell;
#[cfg(windows)]
mod storage;
#[cfg(windows)]
mod update;

#[cfg(windows)]
fn main() {
    if let Err(error) = shell::run() {
        native::alert(&format!("Lumi не смог запуститься.\n\n{error}"));
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Lumi работает только в Windows 10 и 11 (нужен WebView2).");
}
