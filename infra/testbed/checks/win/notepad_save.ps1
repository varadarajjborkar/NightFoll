$f = Join-Path ([Environment]::GetFolderPath('MyDocuments')) 'nf-test.txt'
if (-not (Test-Path $f)) { Write-Output "FAIL $f does not exist"; exit 1 }
$t = (Get-Content $f -Raw)
if ($t -notmatch 'saved by the test bed') { Write-Output "FAIL file text is: $t"; exit 1 }
if (Get-Process notepad -ErrorAction SilentlyContinue) { Write-Output 'FAIL Notepad is still open'; exit 1 }
Write-Output 'PASS nf-test.txt saved with the text and Notepad closed'
