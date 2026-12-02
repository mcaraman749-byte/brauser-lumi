//! Обновление Lumi: проверка выпуска на GitHub, скачивание, проверка
//! контрольной суммы и замена Lumi.exe. Всё это выполняется в отдельных
//! потоках, окно в это время не зависает.
//!
//! Скачивает системная программа curl.exe (она есть в Windows 10 версии 1803
//! и новее, а также в Windows 11): TLS и проверка сертификатов остаются на
//! стороне Windows, и отдельная сетевая библиотека в Lumi не нужна.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use lumi_core::sha256::{self, Sha256};
use lumi_core::update::{self, Release, UpdateEvent};

/// Меньше этого настоящий Lumi.exe быть не может: так отсеиваются страницы
/// с ошибкой, подсунутые вместо файла.
const MIN_SIZE: u64 = 300 * 1024;
const MAX_SIZE: u64 = 400 * 1024 * 1024;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Без этого при каждом запуске curl на мгновение мигало бы чёрное окно.
fn quiet(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn curl_path() -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join("System32").join("curl.exe")
}

/// Запускает curl. Тело ответа идёт в файл (`target`) или, если файла нет,
/// в вывод. Возвращает код ответа HTTP и вывод.
fn curl(url: &str, target: Option<&Path>, api: bool, seconds: u32) -> Result<(u32, Vec<u8>), String> {
    let mut command = Command::new(curl_path());
    quiet(&mut command)
        .args(["--silent", "--show-error", "--location"])
        .args(["--proto", "=https", "--proto-redir", "=https"])
        .args(["--connect-timeout", "15", "--max-time"])
        .arg(seconds.to_string())
        .args(["--user-agent", &format!("Lumi/{}", update::VERSION)]);
    if api {
        command.args(["--header", "Accept: application/vnd.github+json"]);
    }
    match target {
        Some(path) => command.arg("--output").arg(path).args(["--write-out", "%{http_code}"]),
        None => command.args(["--write-out", "\n%{http_code}"]),
    };
    command.arg(url);

    let output = command.output().map_err(|error| {
        format!(
            "Не удалось запустить curl.exe ({error}). Он есть в Windows 10 версии 1803 и новее и в Windows 11."
        )
    })?;
    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stderr);
        let reason = reason.lines().next().unwrap_or("").trim();
        return Err(format!("Не удалось связаться с GitHub. Проверьте интернет. ({reason})"));
    }
    split_status(&output.stdout).ok_or_else(|| "Не удалось разобрать ответ curl.".to_string())
}

/// "тело\n200" -> (200, "тело"); "200" -> (200, пусто).
fn split_status(output: &[u8]) -> Option<(u32, Vec<u8>)> {
    let cut = output.iter().rposition(|&b| b == b'\n').map_or(0, |at| at + 1);
    let code = std::str::from_utf8(&output[cut..]).ok()?.trim().parse().ok()?;
    Some((code, output[..cut.saturating_sub(1)].to_vec()))
}

fn get_text(url: &str, api: bool, seconds: u32) -> Result<(u32, String), String> {
    let (code, body) = curl(url, None, api, seconds)?;
    Ok((code, String::from_utf8_lossy(&body).into_owned()))
}

/// Спрашивает у GitHub последний выпуск.
pub fn check(repo: &str) -> UpdateEvent {
    match get_text(&update::api_url(repo), true, 20) {
        Ok((200, body)) => UpdateEvent::Checked(body),
        Ok((404, _)) => UpdateEvent::NoReleases,
        Ok((403 | 429, _)) => UpdateEvent::Failed(
            "GitHub временно ограничил число запросов. Попробуйте через час.".to_string(),
        ),
        Ok((code, _)) => UpdateEvent::Failed(format!("GitHub ответил кодом {code}.")),
        Err(message) => UpdateEvent::Failed(message),
    }
}

/// Ставит выпуск на место запущенного Lumi.exe. Новый файл начинает
/// работать после перезапуска ([`restart`]).
pub fn install(release: &Release) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|error| format!("Не нашёл Lumi.exe: {error}"))?;
    let dir = exe.parent().ok_or("Не нашёл папку Lumi.")?;
    let fresh = dir.join("Lumi.new");
    let result = download_and_swap(release, &exe, &fresh, &dir.join("Lumi.old"));
    if result.is_err() {
        let _ = fs::remove_file(&fresh);
    }
    result
}

fn download_and_swap(release: &Release, exe: &Path, fresh: &Path, old: &Path) -> Result<(), String> {
    let expected = match (&release.sha256, &release.sha256_url) {
        (Some(sum), _) => sum.clone(),
        (None, Some(url)) => {
            let (code, text) = get_text(url, false, 30)?;
            if code != 200 {
                return Err(format!("GitHub ответил кодом {code} при загрузке контрольной суммы."));
            }
            update::parse_checksum(&text).ok_or("Файл контрольной суммы повреждён.")?
        }
        (None, None) => return Err("В выпуске нет контрольной суммы.".to_string()),
    };

    // Если в папку Lumi писать нельзя, лучше узнать об этом до скачивания.
    File::create(fresh).map_err(|error| {
        format!("Нет прав записи в папку с Lumi ({error}). Поставьте Lumi через install.bat: он ставит в папку пользователя.")
    })?;
    let (code, _) = curl(&release.url, Some(fresh), false, 900)?;
    if code != 200 {
        return Err(format!("GitHub ответил кодом {code} при скачивании."));
    }

    let (actual, size, is_program) = hash_file(fresh)?;
    if !(MIN_SIZE..=MAX_SIZE).contains(&size) || !is_program {
        return Err("Скачан не тот файл. Обновление отменено.".to_string());
    }
    if actual != expected {
        return Err("Контрольная сумма не совпала: файл повредился. Обновление отменено.".to_string());
    }

    // Работающий exe нельзя перезаписать, но можно переименовать.
    let _ = fs::remove_file(old);
    fs::rename(exe, old).map_err(|error| format!("Не удалось заменить Lumi.exe: {error}"))?;
    if let Err(error) = fs::rename(fresh, exe) {
        let _ = fs::rename(old, exe);
        return Err(format!("Не удалось поставить новый Lumi.exe: {error}"));
    }
    Ok(())
}

/// Хеш файла, его размер и признак программы Windows (начинается с "MZ").
fn hash_file(path: &Path) -> Result<(String, u64, bool), String> {
    let read_error = |error: std::io::Error| format!("Не удалось прочитать скачанный файл: {error}");
    let mut file = File::open(path).map_err(read_error)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    let mut is_program = false;
    loop {
        let count = file.read(&mut buffer).map_err(read_error)?;
        if count == 0 {
            break;
        }
        if size == 0 {
            is_program = buffer[..count].starts_with(b"MZ");
        }
        hasher.update(&buffer[..count]);
        size += count as u64;
    }
    Ok((sha256::hex(&hasher.finish()), size, is_program))
}

/// Запускает только что поставленный Lumi. Он дождётся, пока этот закроется.
pub fn restart() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let mut command = Command::new(exe);
    quiet(&mut command)
        .arg("--restart")
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// Прошлое обновление оставляет рядом старый файл. Вызывать, когда тот Lumi
/// уже закрыт (то есть после захвата блокировки).
pub fn clean_up() {
    if let Some(dir) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
        let _ = fs::remove_file(dir.join("Lumi.old"));
        let _ = fs::remove_file(dir.join("Lumi.new"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_is_split_off_the_end() {
        assert_eq!(split_status(b"{\"a\":1}\n200"), Some((200, b"{\"a\":1}".to_vec())));
        assert_eq!(split_status(b"a\nb\n404"), Some((404, b"a\nb".to_vec())));
        assert_eq!(split_status(b"200"), Some((200, Vec::new())));
        assert_eq!(split_status(b"\n"), None);
        assert_eq!(split_status("тело без кода".as_bytes()), None);
        assert_eq!(split_status(b""), None);
    }
}
