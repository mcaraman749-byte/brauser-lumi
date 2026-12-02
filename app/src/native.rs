//! То, что берётся прямо у Windows: меню, сообщения, клавиши, память.

use std::ffi::c_void;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, POINT};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VIRTUAL_KEY};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, MessageBoxW, SetForegroundWindow,
    SetWindowPos, TrackPopupMenu, HWND_BOTTOM, MB_ICONWARNING, MB_OK, MF_SEPARATOR, MF_STRING,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, TPM_RETURNCMD, TPM_RIGHTBUTTON,
};

pub fn alert(text: &str) {
    // SAFETY: строки живут до конца вызова.
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), w!("Lumi"), MB_OK | MB_ICONWARNING);
    }
}

pub fn key_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: только читает состояние клавиши.
    unsafe { GetKeyState(i32::from(key.0)) < 0 }
}

/// Родное меню Windows у курсора. Пустая подпись — разделитель.
/// Возвращает номер выбранного пункта.
pub fn popup_menu(window: HWND, labels: &[&str]) -> Option<usize> {
    // SAFETY: меню создаётся, показывается и удаляется в потоке окна.
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for (index, label) in labels.iter().enumerate() {
            let _ = if label.is_empty() {
                AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null())
            } else {
                AppendMenuW(menu, MF_STRING, index + 1, &HSTRING::from(*label))
            };
        }
        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        let _ = SetForegroundWindow(window);
        let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON;
        let choice = TrackPopupMenu(menu, flags, point.x, point.y, None, window, None);
        let _ = DestroyMenu(menu);
        // 0 — меню закрыли без выбора.
        usize::try_from(choice.0).ok()?.checked_sub(1)
    }
}

// Эта функция есть в kernel32 всех версий Windows; отдельная библиотека не нужна.
#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetProcessWorkingSetSize(process: *mut c_void, minimum: usize, maximum: usize) -> i32;
}

/// Возвращает системе страницы памяти, которые процесс сейчас не использует.
/// Нужные страницы вернутся сами при первом обращении; данные не теряются.
pub fn trim_working_set(process_id: u32) {
    // SAFETY: дескриптор закрывается; значения -1/-1 означают «выгрузить всё лишнее».
    unsafe {
        let rights = PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION;
        let Ok(process) = OpenProcess(rights, false, process_id) else {
            return;
        };
        SetProcessWorkingSetSize(process.0, usize::MAX, usize::MAX);
        let _ = CloseHandle(process);
    }
}

/// Память процесса в байтах, близкая к столбцу «Память» в Диспетчере задач
/// (0, если узнать нельзя).
pub fn private_bytes(process_id: u32) -> u64 {
    // SAFETY: структура передаётся вместе со своим размером, дескриптор закрывается.
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id) else {
            return 0;
        };
        let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let pointer = (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>();
        let result = GetProcessMemoryInfo(process, pointer, size);
        let _ = CloseHandle(process);
        match result {
            // Рабочий набор включает общие библиотеки, «выделено» — ещё не
            // тронутую память. Настоящая личная память не больше обоих чисел.
            Ok(()) => counters.PrivateUsage.min(counters.WorkingSetSize) as u64,
            Err(_) => 0,
        }
    }
}

/// Опускает окно под соседние: интерфейс должен лежать под страницами.
pub fn send_to_back(window: HWND) {
    // SAFETY: меняет только порядок дочерних окон.
    unsafe {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        let _ = SetWindowPos(window, Some(HWND_BOTTOM), 0, 0, 0, 0, flags);
    }
}
