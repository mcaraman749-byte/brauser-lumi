# Удаление Lumi. Закладки и история остаются, если не попросить их удалить.
$ErrorActionPreference = 'Continue'
if (Get-Process -Name 'Lumi' -ErrorAction SilentlyContinue) {
    Write-Host 'Lumi сейчас запущен. Закройте его и запустите удаление снова.'
    Read-Host 'Нажмите Enter'
    exit 1
}
$dest = Join-Path $env:LOCALAPPDATA 'Programs\Lumi'
foreach ($folder in @([Environment]::GetFolderPath('Programs'), [Environment]::GetFolderPath('Desktop'))) {
    Remove-Item (Join-Path $folder 'Lumi.lnk') -Force -ErrorAction SilentlyContinue
}
Remove-Item 'HKCU:\Software\Classes\LumiURL' -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item 'HKCU:\Software\Clients\StartMenuInternet\Lumi' -Recurse -Force -ErrorAction SilentlyContinue
Remove-ItemProperty -Path 'HKCU:\Software\RegisteredApplications' -Name 'Lumi' -ErrorAction SilentlyContinue
Remove-Item 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Lumi' -Recurse -Force -ErrorAction SilentlyContinue

$data = Join-Path $env:LOCALAPPDATA 'Lumi'
if (Test-Path $data) {
    $answer = Read-Host 'Удалить ещё и данные (закладки, история, настройки, вход на сайты)? (д/н)'
    if ($answer -match '^(д|y)') { Remove-Item $data -Recurse -Force -ErrorAction SilentlyContinue }
}
Set-Location $env:TEMP
Remove-Item $dest -Recurse -Force -ErrorAction SilentlyContinue
Write-Host 'Lumi удалён.'
Start-Sleep -Seconds 2
