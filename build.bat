@echo off
chcp 65001 >nul
cd /d "%~dp0"
where cargo >nul 2>nul
if errorlevel 1 (
    echo Не найден Rust. Установите его с https://rustup.rs и запустите этот файл снова.
    pause
    exit /b 1
)
cargo build --release -p lumi
if errorlevel 1 (
    echo.
    echo Сборка не удалась. Скопируйте текст ошибки выше и пришлите его.
    echo Если там написано про link.exe или MSVC, не установлены средства сборки Visual Studio:
    echo запустите установщик Rust ещё раз и выберите пункт 1.
    pause
    exit /b 1
)
if exist dist rmdir /s /q dist
mkdir dist
copy /y target\release\lumi.exe dist\Lumi.exe >nul
copy /y installer\install.bat dist\ >nul
copy /y installer\install.ps1 dist\ >nul
copy /y installer\uninstall.ps1 dist\ >nul
echo.
echo Готово. Папка dist: Lumi.exe и установщик.
echo Установить Lumi сейчас (ярлыки, браузер по умолчанию)? Y - да, N - нет.
choice /c YN /n >nul
if errorlevel 2 goto done
call dist\install.bat
:done
pause
