# NightFoll model host on the RTX 4060 laptop: starts, stops and reports llama-server instances.
#   nf-serve.ps1 -Action start -Config single   Holo-3.1-4B only, port 8081 (planner and grounder roles)
#   nf-serve.ps1 -Action start -Config dual      Qwen3.5-4B planner on 8080 + Holo-3.1-4B grounder on 8081
#   nf-serve.ps1 -Action stop | status
# Everything lives under C:\nightfoll (llama, models, logs, run). Settings can be overridden with a
# C:\nightfoll\serve.local.ps1 that sets variables such as $CtxHolo, $CtxQwen, $ImageMaxTokens.
param(
  [ValidateSet("start", "stop", "status")][string]$Action = "status",
  [ValidateSet("single", "dual")][string]$Config = "single"
)
$ErrorActionPreference = "Stop"
$Root = "C:\nightfoll"
$Llama = "$Root\llama\llama-server.exe"
$Models = "$Root\models"
$Logs = "$Root\logs"
$Run = "$Root\run"
New-Item -ItemType Directory -Force $Logs, $Run | Out-Null

# defaults, tuned in BENCHMARKS.md
$CtxHolo = 12288          # config single (Holo also plans: tool schema is 4.3k tokens)
$CtxQwen = 6144
if ($Config -eq "dual") { $CtxHolo = 8192 }  # headroom: both models resident
$ImageMaxTokens = 0        # 0 = model default (llama.cpp caps Holo at 2116)
$ImageMinTokens = 1024     # H Company advice; measured 24/24 vs 20/24 clicks on the ScreenSpot-v2 sample, see BENCHMARKS.md
$CacheRamMiB = 512         # host-RAM prompt cache cap per server (llama.cpp default is 8192, too much for 16 GB)
$MinFreeVramFrac = 0.15
$MinFreeRamGB = 1.8        # available RAM (includes reclaimable cache) required at start; steady working set is 1.3 to 1.8 GB, see BENCHMARKS.md
$RamWaitSec = 600          # at logon other jobs may hold RAM: wait this long for it before giving up
$Threads = 6               # CPU threads; the GPU does the work, keep cores free for other jobs
if (Test-Path "$Root\serve.local.ps1") { . "$Root\serve.local.ps1" }

function Get-Gpu {
  $o = & nvidia-smi --query-gpu=memory.used,memory.total --format=csv,noheader,nounits
  $p = $o.Trim() -split ",\s*"
  [pscustomobject]@{ UsedMiB = [int]$p[0]; TotalMiB = [int]$p[1] }
}

function Stop-Servers {
  foreach ($f in Get-ChildItem "$Run\*.pid" -ErrorAction SilentlyContinue) {
    $id = [int](Get-Content $f)
    $pr = Get-Process -Id $id -ErrorAction SilentlyContinue
    if ($pr -and $pr.ProcessName -like "llama-server*") { Stop-Process -Id $id -Force }
    Remove-Item $f -Force
  }
}

function Start-One($name, $port, $model, $mmproj, $ctx, $extraEnv) {
  $a = @("-m", "`"$Models\$model`"", "--host", "0.0.0.0", "--port", $port, "-ngl", "999",
    "-c", $ctx, "-np", "1", "-fa", "on", "-ctk", "q8_0", "-ctv", "q8_0", "--jinja",
    "--cache-reuse", "256", "--cache-ram", $CacheRamMiB, "--no-webui", "--metrics",
    "-t", $Threads, "--slot-save-path", "`"$Run\slots-$name`"", "--alias", $name)
  if ($mmproj) { $a += @("--mmproj", "`"$Models\$mmproj`"") }
  if ($mmproj -and $ImageMinTokens -gt 0) { $a += @("--image-min-tokens", $ImageMinTokens) }
  if ($mmproj -and $ImageMaxTokens -gt 0) { $a += @("--image-max-tokens", $ImageMaxTokens) }
  New-Item -ItemType Directory -Force "$Run\slots-$name" | Out-Null
  foreach ($k in $extraEnv.Keys) { Set-Item "env:$k" $extraEnv[$k] }
  $p = Start-Process -FilePath $Llama -ArgumentList $a -WindowStyle Hidden -PassThru `
    -RedirectStandardOutput "$Logs\$name.out.log" -RedirectStandardError "$Logs\$name.err.log"
  foreach ($k in $extraEnv.Keys) { Remove-Item "env:$k" }
  Set-Content "$Run\$name.pid" $p.Id
  Write-Host "started $name pid $($p.Id) port $port"
}

function Wait-Healthy($port, $timeoutSec = 180) {
  $t = [Diagnostics.Stopwatch]::StartNew()
  while ($t.Elapsed.TotalSeconds -lt $timeoutSec) {
    try {
      $r = Invoke-WebRequest -UseBasicParsing -TimeoutSec 3 "http://127.0.0.1:$port/health"
      if ($r.StatusCode -eq 200) { return $true }
    } catch { Start-Sleep -Milliseconds 700 }
  }
  return $false
}

switch ($Action) {
  "stop" { Stop-Servers; Write-Host "stopped" }
  "status" {
    foreach ($f in Get-ChildItem "$Run\*.pid" -ErrorAction SilentlyContinue) {
      $id = [int](Get-Content $f)
      $alive = [bool](Get-Process -Id $id -ErrorAction SilentlyContinue)
      Write-Host "$($f.BaseName) pid $id alive=$alive"
    }
    $g = Get-Gpu; Write-Host "gpu used $($g.UsedMiB) / $($g.TotalMiB) MiB"
  }
  "start" {
    Stop-Servers
    $deadline = (Get-Date).AddSeconds($RamWaitSec)
    do {
      $freeRam = (Get-Counter "\Memory\Available MBytes").CounterSamples[0].CookedValue / 1024
      if ($freeRam -ge $MinFreeRamGB) { break }
      Write-Host "waiting for RAM: $([math]::Round($freeRam,2)) GB available, need $MinFreeRamGB"
      Start-Sleep -Seconds 10
    } while ((Get-Date) -lt $deadline)
    if ($freeRam -lt $MinFreeRamGB) { throw "Only $([math]::Round($freeRam,2)) GB system RAM available (need $MinFreeRamGB)" }
    $g = Get-Gpu
    if ($g.UsedMiB -gt 2000) { throw "GPU already has $($g.UsedMiB) MiB in use by another process; refusing to load" }
    $noThink = @{ LLAMA_ARG_CHAT_TEMPLATE_KWARGS = '{"enable_thinking":false}' }
    if ($Config -eq "single") {
      Start-One "holo" 8081 "Holo-3.1-4B.Q4_K_M.gguf" "Holo-3.1-4B.mmproj-f16.gguf" $CtxHolo $noThink
      if (-not (Wait-Healthy 8081)) { throw "holo did not become healthy, see $Logs\holo.err.log" }
    } else {
      Start-One "qwen" 8080 "Qwen3.5-4B-Q4_K_M.gguf" $null $CtxQwen $noThink
      if (-not (Wait-Healthy 8080)) { throw "qwen did not become healthy, see $Logs\qwen.err.log" }
      Start-One "holo" 8081 "Holo-3.1-4B.Q4_K_M.gguf" "Holo-3.1-4B.mmproj-f16.gguf" $CtxHolo $noThink
      if (-not (Wait-Healthy 8081)) { throw "holo did not become healthy, see $Logs\holo.err.log" }
    }
    $g = Get-Gpu
    $limit = $g.TotalMiB * (1 - $MinFreeVramFrac)
    Write-Host "gpu used $($g.UsedMiB) / $($g.TotalMiB) MiB (limit $([int]$limit))"
    if ($g.UsedMiB -gt $limit) { Write-Warning "VRAM headroom below 15 percent" }
  }
}
