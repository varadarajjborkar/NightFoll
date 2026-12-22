$t = Get-Process msedge -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowTitle } | ForEach-Object { $_.MainWindowTitle }
if ($t -match 'Example Domain') { Write-Output "PASS Edge shows: $t"; exit 0 }
Write-Output "FAIL Edge titles: $t"; exit 1
