//! Файлы Lumi в %LOCALAPPDATA%\Lumi.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::PathBuf;

#[derive(Clone)]
pub struct Storage {
    dir: PathBuf,
}

impl Storage {
    pub fn open() -> io::Result<Self> {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = base.join("Lumi");
        fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }

    /// Папка профиля WebView2: куки, кэш, данные сайтов.
    pub fn profile(&self) -> PathBuf {
        self.dir.join("profile")
    }

    pub fn wallpaper(&self) -> PathBuf {
        self.dir.join("wallpaper.jpg")
    }

    pub fn read(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.dir.join(name)).ok()
    }

    /// Сначала во временный файл, потом переименование: сбой не испортит прежний.
    pub fn write(&self, name: &str, data: &[u8]) -> io::Result<()> {
        let target = self.dir.join(name);
        let temporary = target.with_extension("tmp");
        fs::write(&temporary, data)?;
        fs::rename(&temporary, &target)
    }

    /// Второй запуск (ярлык, ссылка из другой программы) передаёт просьбу
    /// уже работающему Lumi через файл: пустой текст — просто показать окно.
    pub fn request_open(&self, text: &str) {
        let _ = self.write("open.txt", text.as_bytes());
    }

    /// Забирает просьбу, если она есть.
    pub fn take_open_request(&self) -> Option<String> {
        let path = self.dir.join("open.txt");
        let text = fs::read_to_string(&path).ok()?;
        fs::remove_file(&path).ok()?;
        Some(text)
    }

    /// Второй запущенный Lumi перезаписал бы историю первого, поэтому он
    /// получает None. Блокировка держится, пока жив возвращённый файл.
    pub fn lock(&self) -> Option<File> {
        let file = File::create(self.dir.join("lock")).ok()?;
        match file.try_lock() {
            Err(TryLockError::WouldBlock) => None,
            _ => Some(file),
        }
    }
}
