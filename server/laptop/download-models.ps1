# Downloads the model files listed in models.manifest.json into C:\nightfoll\models.
# The Hugging Face token is read from stdin (never from disk, never printed):
#   security find-generic-password -a "$USER" -s nightfoll-hf-token -w | ssh nightfoll-gpu "powershell -NoProfile -ExecutionPolicy Bypass -File C:\nightfoll\scripts\download-models.ps1"
param(
  [string]$Manifest = "C:\nightfoll\scripts\models.manifest.json",
  [string]$Dest = "C:\nightfoll\models",
  [double]$MaxTotalGB = 20
)
$ErrorActionPreference = "Stop"
$token = [Console]::In.ReadLine()
if (-not $token) { throw "No HF token on stdin" }
New-Item -ItemType Directory -Force $Dest | Out-Null
$m = Get-Content $Manifest -Raw | ConvertFrom-Json
$need = ($m.files | Measure-Object -Property size -Sum).Sum
$have = (Get-ChildItem $Dest -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
if (-not $have) { $have = 0 }
$free = (Get-PSDrive C).Free
if ($free -lt 1.5 * $need) { throw "Not enough free disk on C: ($([math]::Round($free/1GB,1)) GB free)" }
if (($have + $need) / 1GB -gt $MaxTotalGB) { throw "Models would exceed $MaxTotalGB GB" }
foreach ($f in $m.files) {
  $path = Join-Path $Dest $f.name
  if ((Test-Path $path) -and ((Get-Item $path).Length -eq $f.size)) { Write-Host "ok (size) $($f.name)"; continue }
  $url = "https://huggingface.co/$($f.repo)/resolve/main/$($f.remote)"
  Write-Host "downloading $($f.name)"
  # -C - resumes a partial file; the header is passed through a config on stdin so it never hits the command line
  $cfg = "header = `"Authorization: Bearer $token`""
  $resume = @()
  if ((Test-Path $path) -and ((Get-Item $path).Length -gt 0)) { $resume = @("-C", "-") }
  $cfg | curl.exe -L --fail -sS --retry 5 --retry-delay 3 @resume -K - -o $path $url
  if ($LASTEXITCODE -ne 0) { throw "download failed: $($f.name) ($LASTEXITCODE)" }
  if ((Get-Item $path).Length -ne $f.size) { throw "size mismatch: $($f.name)" }
}
foreach ($f in $m.files) {
  $path = Join-Path $Dest $f.name
  $h = (Get-FileHash $path -Algorithm SHA256).Hash.ToLower()
  if ($f.sha256 -and $h -ne $f.sha256) { throw "sha256 mismatch: $($f.name) $h" }
  Write-Host "verified $($f.name) $h"
}
