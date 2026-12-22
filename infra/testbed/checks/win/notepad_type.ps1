. "$PSScriptRoot\_uia.ps1"
$w = Get-WindowText '*Notepad*'
if (-not $w) { Write-Output 'FAIL no Notepad window'; Get-WindowTitles; exit 1 }
if ($w.text -match 'hello from the test bed') { Write-Output "PASS Notepad shows: $($w.text)"; exit 0 }
Write-Output "FAIL Notepad text is: $($w.text)"; exit 1
