//! Файлы интерфейса вшиты в exe и отдаются по адресу http://lumi.localhost/.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use wry::http::Response;

type Body = Cow<'static, [u8]>;

/// Адрес принадлежит интерфейсу браузера, а не сайту.
pub fn is_ui(url: &str) -> bool {
    url.starts_with("http://lumi.localhost/") || url.starts_with("lumi://localhost/")
}

fn embedded(text: &'static str) -> Option<Body> {
    Some(Cow::Borrowed(text.as_bytes()))
}

fn read(path: &Path) -> Option<Body> {
    std::fs::read(path).ok().map(Cow::Owned)
}

/// Картинка, которая сейчас стоит на рабочем столе.
fn windows_wallpaper() -> Option<PathBuf> {
    let roaming = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(roaming).join("Microsoft/Windows/Themes/TranscodedWallpaper"))
}

pub fn respond(path: &str, wallpaper: &Path) -> Response<Body> {
    let (kind, body) = match path {
        "/" | "/index.html" => (
            "text/html; charset=utf-8",
            embedded(include_str!("../../ui/index.html")),
        ),
        "/style.css" => (
            "text/css; charset=utf-8",
            embedded(include_str!("../../ui/style.css")),
        ),
        "/app.js" => (
            "text/javascript; charset=utf-8",
            embedded(include_str!("../../ui/app.js")),
        ),
        "/wallpaper" => ("image/jpeg", read(wallpaper)),
        "/windows-wallpaper" => ("image/jpeg", windows_wallpaper().and_then(|p| read(&p))),
        _ => ("text/plain", None),
    };
    let status: u16 = if body.is_some() { 200 } else { 404 };
    Response::builder()
        .status(status)
        .header("Content-Type", kind)
        .body(body.unwrap_or_default())
        .unwrap_or_default()
}
