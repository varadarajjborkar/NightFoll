$v = (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize').AppsUseLightTheme
if ($v -eq 0) { Write-Output 'PASS apps use the dark theme'; exit 0 }
Write-Output "FAIL AppsUseLightTheme is $v"; exit 1
