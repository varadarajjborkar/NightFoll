$f = Join-Path ([Environment]::GetFolderPath('MyDocuments')) 'chain.txt'
if (-not (Test-Path $f)) { Write-Output "FAIL $f does not exist"; exit 1 }
$t = (Get-Content $f -Raw)
if ($t -match 'buy milk') { Write-Output "PASS chain.txt holds: $($t.Trim())"; exit 0 }
Write-Output "FAIL chain.txt holds: $t"; exit 1
