//! Обновление Lumi через выпуски (Releases) на GitHub: сравнение версий и
//! разбор ответа. Сама загрузка и замена файла делаются в оболочке.

use crate::json::Json;

/// Версия этой сборки.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Репозиторий по умолчанию. Сборка на GitHub Actions подставляет свой
/// (переменная `LUMI_REPO`), поэтому такому Lumi ничего вводить не нужно.
pub const DEFAULT_REPO: &str = match option_env!("LUMI_REPO") {
    Some(repo) => repo,
    None => "",
};

/// Имя файла в выпуске, который заменяет запущенный Lumi.
pub const ASSET: &str = "Lumi.exe";

/// Файл с контрольной суммой рядом с выпуском.
pub const CHECKSUM_ASSET: &str = "Lumi.exe.sha256";

const NOTES_LIMIT: usize = 700;

/// Новая версия, найденная на GitHub.
#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    /// Без буквы v: "0.2.1".
    pub version: String,
    pub url: String,
    /// Контрольная сумма из самого ответа GitHub (поле digest).
    pub sha256: Option<String>,
    /// Если в ответе суммы нет, она лежит в отдельном файле.
    pub sha256_url: Option<String>,
    pub notes: String,
}

/// "владелец/имя". Владелец: буквы, цифры, дефис. Имя: ещё подчёркивание и точка.
pub fn valid_repo(text: &str) -> bool {
    let part_ok = |part: &str, extra: &[u8]| {
        !part.is_empty()
            && part.len() <= 100
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || extra.contains(&b))
    };
    text.split_once('/')
        .is_some_and(|(owner, name)| part_ok(owner, b"") && part_ok(name, b"_."))
}

/// Из вставленной ссылки делает "владелец/имя".
/// "https://github.com/owner/name/releases" -> "owner/name".
/// Ссылки на другие сайты не принимаются.
pub fn clean_repo(text: &str) -> Option<String> {
    let text = text.trim();
    let text = match text.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http") => {
            let rest = rest.strip_prefix("www.").unwrap_or(rest);
            rest.strip_prefix("github.com/")?
        }
        Some(_) => return None,
        None => {
            let text = text.strip_prefix("www.").unwrap_or(text);
            text.strip_prefix("github.com/").unwrap_or(text)
        }
    };
    let mut parts = text.split(['/', '?', '#']);
    let owner = parts.next()?;
    let name = parts.next()?;
    let name = name.strip_suffix(".git").unwrap_or(name);
    let repo = format!("{owner}/{name}");
    valid_repo(&repo).then_some(repo)
}

/// Адрес, по которому GitHub отдаёт последний выпуск.
pub fn api_url(repo: &str) -> String {
    format!("https://api.github.com/repos/{repo}/releases/latest")
}

/// "v0.2.1" -> [0, 2, 1]. Версии с суффиксом (0.3.0-beta) не поддерживаются.
fn parse_version(text: &str) -> Option<[u32; 3]> {
    let text = text.trim().trim_start_matches(['v', 'V']);
    let mut numbers = [0u32; 3];
    for (index, part) in text.split('.').enumerate() {
        if index == 3 || part.is_empty() || part.len() > 9 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        numbers[index] = part.parse().ok()?;
    }
    Some(numbers)
}

/// Новее ли `latest`, чем `current`. Непонятная версия новее не считается.
pub fn is_newer(current: &str, latest: &str) -> bool {
    match (parse_version(current), parse_version(latest)) {
        (Some(current), Some(latest)) => latest > current,
        _ => false,
    }
}

/// Файл можно брать только из выпусков этого же репозитория.
fn trusted_download(repo: &str, url: &str) -> bool {
    let prefix = format!("https://github.com/{repo}/releases/download/");
    url.len() > prefix.len()
        && url.is_char_boundary(prefix.len())
        && url[..prefix.len()].eq_ignore_ascii_case(&prefix)
        && !url.contains(['\\', ' ', '"', '\n', '\r'])
        && !url.contains("..")
}

/// Контрольная сумма: 64 шестнадцатеричные цифры, строчными.
fn clean_checksum(text: &str) -> Option<String> {
    let text = text.trim();
    (text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())).then(|| text.to_lowercase())
}

/// Берёт сумму из файла вида "<сумма>  Lumi.exe" (как пишет sha256sum).
pub fn parse_checksum(text: &str) -> Option<String> {
    clean_checksum(text.split_whitespace().next()?)
}

fn shorten(text: &str) -> String {
    let text = text.replace('\r', "");
    let text = text.trim();
    if text.chars().count() <= NOTES_LIMIT {
        return text.to_string();
    }
    let cut: String = text.chars().take(NOTES_LIMIT).collect();
    format!("{}…", cut.trim_end())
}

/// Разбирает ответ GitHub `releases/latest`. Ошибка — готовая фраза для интерфейса.
pub fn parse_release(repo: &str, body: &str) -> Result<Release, String> {
    let json = Json::parse(body).ok_or("GitHub прислал непонятный ответ.")?;
    if json.flag("draft") || json.flag("prerelease") {
        return Err("Последний выпуск ещё не готов.".to_string());
    }
    let version = json.str("tag_name").trim().trim_start_matches(['v', 'V']);
    if parse_version(version).is_none() {
        return Err("У последнего выпуска непонятный номер версии.".to_string());
    }

    let find = |name: &str| json.get("assets").map(Json::items).unwrap_or(&[]).iter().find(|a| a.str("name") == name);
    let exe = find(ASSET).ok_or("В последнем выпуске нет файла Lumi.exe.")?;
    let url = exe.str("browser_download_url");
    if !trusted_download(repo, url) {
        return Err("Адрес загрузки не из этого репозитория.".to_string());
    }

    let sha256 = exe
        .str("digest")
        .strip_prefix("sha256:")
        .and_then(clean_checksum);
    let sha256_url = find(CHECKSUM_ASSET)
        .map(|a| a.str("browser_download_url"))
        .filter(|u| trusted_download(repo, u))
        .map(str::to_string);
    if sha256.is_none() && sha256_url.is_none() {
        return Err("В выпуске нет контрольной суммы, без неё Lumi не ставит обновления.".to_string());
    }

    Ok(Release {
        version: version.to_string(),
        url: url.to_string(),
        sha256,
        sha256_url,
        notes: shorten(json.str("body")),
    })
}

/// Что сообщает оболочка о проверке или установке.
#[derive(Debug, Clone, PartialEq)]
pub enum UpdateEvent {
    /// Тело ответа GitHub на запрос последнего выпуска.
    Checked(String),
    /// GitHub ответил, что выпусков нет.
    NoReleases,
    /// Проверка или установка не удалась; текст понятен человеку.
    Failed(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUM: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn reply(tag: &str, assets: &str) -> String {
        format!(r#"{{"tag_name":"{tag}","draft":false,"prerelease":false,"body":"Что нового\r\n- быстрее","assets":[{assets}]}}"#)
    }

    fn exe(url: &str, digest: &str) -> String {
        format!(r#"{{"name":"Lumi.exe","browser_download_url":"{url}","digest":{digest}}}"#)
    }

    #[test]
    fn versions_compare_by_number_not_by_text() {
        assert!(is_newer("0.2.0", "0.10.0"));
        assert!(is_newer("0.2.0", "v0.2.1"));
        assert!(is_newer("1.9.9", "2"));
        assert!(!is_newer("0.2.0", "0.2.0"));
        assert!(!is_newer("0.2.1", "0.2.0"));
        assert!(!is_newer("0.2.0", "0.3.0-beta"));
        assert!(!is_newer("0.2.0", "новая"));
        assert!(!is_newer("0.2.0", "1.2.3.4"));
        assert!(!is_newer("0.2.0", ""));
    }

    #[test]
    fn repo_names_are_checked_and_cleaned() {
        assert!(valid_repo("ivan/lumi-browser"));
        assert!(!valid_repo("lumi"));
        assert!(!valid_repo("a/b/c"));
        assert!(!valid_repo("../x"));
        assert!(!valid_repo("a/b c"));
        assert!(!valid_repo("a/b?x=1"));
        assert_eq!(clean_repo("https://github.com/ivan/lumi/releases").as_deref(), Some("ivan/lumi"));
        assert_eq!(clean_repo("github.com/ivan/lumi.git").as_deref(), Some("ivan/lumi"));
        assert_eq!(clean_repo(" ivan/lumi ").as_deref(), Some("ivan/lumi"));
        assert_eq!(clean_repo("https://example.com/ivan"), None);
        assert_eq!(clean_repo("https://example.com/ivan/lumi"), None);
        assert_eq!(clean_repo("ftp://github.com/ivan/lumi"), None);
        assert_eq!(clean_repo("example.com/ivan"), None);
        assert_eq!(clean_repo("https://www.github.com/ivan/lumi").as_deref(), Some("ivan/lumi"));
        assert_eq!(clean_repo(""), None);
    }

    #[test]
    fn release_is_read_with_digest_from_github() {
        let url = "https://github.com/ivan/lumi/releases/download/v0.2.1/Lumi.exe";
        let body = reply("v0.2.1", &exe(url, &format!("\"sha256:{}\"", SUM.to_uppercase())));
        let release = parse_release("ivan/lumi", &body).unwrap();
        assert_eq!(release.version, "0.2.1");
        assert_eq!(release.url, url);
        assert_eq!(release.sha256.as_deref(), Some(SUM));
        assert_eq!(release.notes, "Что нового\n- быстрее");
        // Имя репозитория в GitHub не зависит от регистра.
        assert!(parse_release("Ivan/Lumi", &body).is_ok());
    }

    #[test]
    fn checksum_can_come_from_a_separate_file() {
        let url = "https://github.com/ivan/lumi/releases/download/v1.0.0/Lumi.exe";
        let sum_url = "https://github.com/ivan/lumi/releases/download/v1.0.0/Lumi.exe.sha256";
        let assets = format!(
            "{},{{\"name\":\"Lumi.exe.sha256\",\"browser_download_url\":\"{sum_url}\"}}",
            exe(url, "null")
        );
        let release = parse_release("ivan/lumi", &reply("1.0.0", &assets)).unwrap();
        assert_eq!(release.sha256, None);
        assert_eq!(release.sha256_url.as_deref(), Some(sum_url));
        assert_eq!(parse_checksum(&format!("{SUM}  Lumi.exe\n")).as_deref(), Some(SUM));
        assert_eq!(parse_checksum("не сумма"), None);
        assert_eq!(parse_checksum(""), None);
    }

    #[test]
    fn unsafe_or_incomplete_releases_are_refused() {
        let good = "https://github.com/ivan/lumi/releases/download/v0.2.1/Lumi.exe";
        let digest = format!("\"sha256:{SUM}\"");
        let refused = |body: String| parse_release("ivan/lumi", &body).is_err();

        // Файл не из этого репозитория или по другому адресу.
        for bad in [
            "https://evil.example/Lumi.exe",
            "https://github.com/other/lumi/releases/download/v1/Lumi.exe",
            "http://github.com/ivan/lumi/releases/download/v1/Lumi.exe",
            "https://github.com.evil.example/ivan/lumi/releases/download/v1/Lumi.exe",
            "https://github.com/ivan/lumi/releases/download/../../x/Lumi.exe",
            "",
        ] {
            assert!(refused(reply("v0.2.1", &exe(bad, &digest))), "{bad}");
        }
        // Нет суммы, нет файла, нет версии, чужой тип выпуска, не JSON.
        assert!(refused(reply("v0.2.1", &exe(good, "null"))));
        assert!(refused(reply("v0.2.1", "")));
        assert!(refused(reply("beta", &exe(good, &digest))));
        assert!(refused(reply("v0.2.1", &exe(good, "\"sha256:abc\""))));
        assert!(refused(reply("v0.2.1", &exe(good, "\"md5:00\""))));
        assert!(refused(reply("v0.2.1", &exe(good, &digest)).replace("\"prerelease\":false", "\"prerelease\":true")));
        assert!(refused(reply("v0.2.1", &exe(good, &digest)).replace("\"draft\":false", "\"draft\":true")));
        assert!(refused("<html>".to_string()));
        assert!(refused("{}".to_string()));
    }

    #[test]
    fn long_notes_are_cut_on_a_letter_boundary() {
        let url = "https://github.com/ivan/lumi/releases/download/v0.2.1/Lumi.exe";
        let notes = "я".repeat(2000);
        let body = reply("v0.2.1", &exe(url, &format!("\"sha256:{SUM}\""))).replace("Что нового\\r\\n- быстрее", &notes);
        let release = parse_release("ivan/lumi", &body).unwrap();
        assert_eq!(release.notes.chars().count(), NOTES_LIMIT + 1);
        assert!(release.notes.ends_with('…'));
    }
}
