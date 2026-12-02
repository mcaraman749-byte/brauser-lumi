//! Разбор того, что человек набрал в адресной строке.

pub const NEW_TAB: &str = "lumi://newtab";

/// Внутренние страницы Lumi. Они рисуются интерфейсом и не создают WebView2,
/// поэтому пустая вкладка почти не занимает памяти.
pub const PAGES: [(&str, &str); 5] = [
    ("newtab", "Новая вкладка"),
    ("settings", "Настройки"),
    ("history", "История"),
    ("bookmarks", "Закладки"),
    ("about", "О Lumi"),
];

pub fn is_internal(url: &str) -> bool {
    url.starts_with("lumi://")
}

pub fn page_url(page: &str) -> Option<String> {
    PAGES
        .iter()
        .any(|(name, _)| *name == page)
        .then(|| format!("lumi://{page}"))
}

pub fn page_title(url: &str) -> &'static str {
    let name = url.trim_start_matches("lumi://").trim_end_matches('/');
    PAGES
        .iter()
        .find(|(page, _)| *page == name)
        .map_or("Lumi", |(_, title)| title)
}

pub fn is_http(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

fn search_template(engine: &str) -> &'static str {
    match engine {
        "yandex" => "https://yandex.ru/search/?text=",
        "duckduckgo" => "https://duckduckgo.com/?q=",
        "bing" => "https://www.bing.com/search?q=",
        _ => "https://www.google.com/search?q=",
    }
}

pub fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Имя сайта без порта и логина, в нижнем регистре.
pub fn host(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    let host = if let Some(ipv6) = authority.strip_prefix('[') {
        ipv6.split(']').next()?
    } else {
        authority.split(':').next()?
    };
    (!host.is_empty()).then(|| host.to_lowercase())
}

/// `rule` = "youtube.com" подходит и для "www.youtube.com".
pub fn domain_matches(host: &str, rule: &str) -> bool {
    host == rule
        || host
            .strip_suffix(rule)
            .is_some_and(|prefix| prefix.ends_with('.'))
}

fn is_local(host: &str) -> bool {
    if host == "localhost" || host == "::1" {
        return true;
    }
    host.parse::<std::net::Ipv4Addr>()
        .is_ok_and(|ip| ip.is_loopback() || ip.is_private())
}

fn looks_like_address(input: &str) -> bool {
    if input.chars().any(char::is_whitespace) {
        return false;
    }
    let authority = input.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return false;
    }
    if authority.starts_with('[') {
        return authority.contains(']');
    }
    let (name, port) = match authority.split_once(':') {
        Some((name, port)) => (name, Some(port)),
        None => (authority, None),
    };
    if port.is_some_and(|p| p.parse::<u16>().is_err()) {
        return false;
    }
    if name.eq_ignore_ascii_case("localhost") || name.parse::<std::net::Ipv4Addr>().is_ok() {
        return true;
    }
    let labels: Vec<&str> = name.trim_end_matches('.').split('.').collect();
    let valid = |label: &&str| {
        !label.is_empty() && label.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    };
    let tld = labels.last().copied().unwrap_or("");
    labels.len() >= 2
        && labels.iter().all(valid)
        && tld.chars().count() >= 2
        && (tld.starts_with("xn--") || tld.chars().all(char::is_alphabetic))
}

/// Превращает ввод в адрес: либо это сайт, либо поисковый запрос.
pub fn resolve(input: &str, engine: &str) -> Option<String> {
    let input = input.trim();
    if input.is_empty() {
        return None;
    }
    let lower = input.to_ascii_lowercase();
    if let Some(page) = lower.strip_prefix("lumi://") {
        return Some(page_url(page.trim_end_matches('/')).unwrap_or_else(|| NEW_TAB.to_string()));
    }
    let direct = ["http://", "https://", "file://", "view-source:", "about:"];
    if direct.iter().any(|prefix| lower.starts_with(prefix)) {
        return Some(input.to_string());
    }
    // javascript: и data: из адресной строки не выполняются: частая уловка мошенников.
    let blocked = ["javascript:", "data:", "vbscript:"];
    if !blocked.iter().any(|p| lower.starts_with(p)) && looks_like_address(input) {
        let with_scheme = format!("https://{input}");
        let local = host(&with_scheme).is_some_and(|h| is_local(&h));
        return Some(if local {
            format!("http://{input}")
        } else {
            with_scheme
        });
    }
    Some(format!("{}{}", search_template(engine), percent_encode(input)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(input: &str) -> String {
        resolve(input, "google").unwrap()
    }

    #[test]
    fn addresses() {
        assert_eq!(go("youtube.com"), "https://youtube.com");
        assert_eq!(go("  example.org/a  "), "https://example.org/a");
        assert_eq!(go("localhost:3000/x"), "http://localhost:3000/x");
        assert_eq!(go("192.168.0.1"), "http://192.168.0.1");
        assert_eq!(go("сайт.рф"), "https://сайт.рф");
        assert_eq!(go("http://a.b"), "http://a.b");
        assert_eq!(go("lumi://settings"), "lumi://settings");
        assert_eq!(go("lumi://nope"), NEW_TAB);
    }

    #[test]
    fn searches() {
        for query in ["rust", "3.14", "что такое rust", "me@mail.com", "a.b c"] {
            assert!(go(query).starts_with("https://www.google.com/search?q="), "{query}");
        }
        assert!(go("javascript:alert(1)").starts_with("https://www.google.com/"));
        assert!(resolve("   ", "google").is_none());
        assert_eq!(resolve("a b", "yandex").unwrap(), "https://yandex.ru/search/?text=a%20b");
    }

    #[test]
    fn hosts() {
        assert_eq!(host("https://u:p@WWW.Example.com:8080/x").unwrap(), "www.example.com");
        assert!(domain_matches("www.youtube.com", "youtube.com"));
        assert!(!domain_matches("notyoutube.com", "youtube.com"));
    }
}
