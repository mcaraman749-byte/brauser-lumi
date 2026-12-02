# Установка Lumi для текущего пользователя. Права администратора не нужны.
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$source = Join-Path $here 'Lumi.exe'
if (-not (Test-Path $source)) { throw 'Рядом с установщиком нет Lumi.exe.' }
if (Get-Process -Name 'Lumi' -ErrorAction SilentlyContinue) {
    throw 'Lumi сейчас запущен. Закройте его и запустите установку снова.'
}

$dest = Join-Path $env:LOCALAPPDATA 'Programs\Lumi'
$exe = Join-Path $dest 'Lumi.exe'
New-Item -ItemType Directory -Path $dest -Force | Out-Null
Copy-Item $source $exe -Force
Copy-Item (Join-Path $here 'uninstall.ps1') (Join-Path $dest 'uninstall.ps1') -Force

# Ярлыки в меню «Пуск» и на рабочем столе.
$shell = New-Object -ComObject WScript.Shell
foreach ($folder in @([Environment]::GetFolderPath('Programs'), [Environment]::GetFolderPath('Desktop'))) {
    $link = $shell.CreateShortcut((Join-Path $folder 'Lumi.lnk'))
    $link.TargetPath = $exe
    $link.WorkingDirectory = $dest
    $link.IconLocation = "$exe,0"
    $link.Description = 'Lumi'
    $link.Save()
}

# Lumi появляется в списке «Приложения по умолчанию» -> «Веб-браузер».
$command = "`"$exe`" `"%1`""
$classes = 'HKCU:\Software\Classes\LumiURL'
New-Item -Path "$classes\shell\open\command" -Value $command -Force | Out-Null
Set-ItemProperty -Path $classes -Name '(default)' -Value 'Lumi URL'
Set-ItemProperty -Path $classes -Name 'URL Protocol' -Value ''

$app = 'HKCU:\Software\Clients\StartMenuInternet\Lumi'
New-Item -Path $app -Value 'Lumi' -Force | Out-Null
New-Item -Path "$app\DefaultIcon" -Value "$exe,0" -Force | Out-Null
New-Item -Path "$app\shell\open\command" -Value "`"$exe`"" -Force | Out-Null
New-Item -Path "$app\Capabilities" -Force | Out-Null
Set-ItemProperty -Path "$app\Capabilities" -Name 'ApplicationName' -Value 'Lumi'
Set-ItemProperty -Path "$app\Capabilities" -Name 'ApplicationDescription' -Value 'Браузер Lumi'
Set-ItemProperty -Path "$app\Capabilities" -Name 'ApplicationIcon' -Value "$exe,0"
New-Item -Path "$app\Capabilities\URLAssociations" -Force | Out-Null
Set-ItemProperty -Path "$app\Capabilities\URLAssociations" -Name 'http' -Value 'LumiURL'
Set-ItemProperty -Path "$app\Capabilities\URLAssociations" -Name 'https' -Value 'LumiURL'
New-Item -Path 'HKCU:\Software\RegisteredApplications' -Force | Out-Null
Set-ItemProperty -Path 'HKCU:\Software\RegisteredApplications' -Name 'Lumi' -Value 'Software\Clients\StartMenuInternet\Lumi\Capabilities'

# Запись в «Приложения и возможности», чтобы Lumi можно было удалить.
$uninstall = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Lumi'
New-Item -Path $uninstall -Force | Out-Null
Set-ItemProperty -Path $uninstall -Name 'DisplayName' -Value 'Lumi'
Set-ItemProperty -Path $uninstall -Name 'DisplayIcon' -Value "$exe,0"
Set-ItemProperty -Path $uninstall -Name 'InstallLocation' -Value $dest
Set-ItemProperty -Path $uninstall -Name 'Publisher' -Value 'Lumi'
Set-ItemProperty -Path $uninstall -Name 'UninstallString' -Value "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$dest\uninstall.ps1`""
Set-ItemProperty -Path $uninstall -Name 'NoModify' -Value 1 -Type DWord
Set-ItemProperty -Path $uninstall -Name 'NoRepair' -Value 1 -Type DWord

Write-Host ''
Write-Host "Lumi установлен: $dest"
Write-Host 'Ярлыки добавлены в меню «Пуск» и на рабочий стол.'
Write-Host ''
$answer = Read-Host 'Открыть настройки, чтобы сделать Lumi браузером по умолчанию? (д/н)'
if ($answer -match '^(д|y)') { Start-Process 'ms-settings:defaultapps' }
