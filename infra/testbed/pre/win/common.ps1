# Known starting state for the Windows guest (runs in the interactive session): no leftover test windows,
# light theme, test files removed.
$ErrorActionPreference = 'SilentlyContinue'
Get-Process notepad, msedge, SystemSettings, ApplicationFrameHost, CalculatorApp | Stop-Process -Force
# Windows 11 Notepad restores its old tabs: drop them so a task starts from an empty window.
Remove-Item "$env:LOCALAPPDATA\Packages\Microsoft.WindowsNotepad_8wekyb3d8bbwe\LocalState\TabState\*" -Force
$d = [Environment]::GetFolderPath('MyDocuments')
Remove-Item "$d\nf-test.txt", "$d\chain.txt" -Force
Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize' AppsUseLightTheme 1 -Type DWord
Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize' SystemUsesLightTheme 1 -Type DWord
Start-Sleep 1
Write-Output 'pre: clean'
