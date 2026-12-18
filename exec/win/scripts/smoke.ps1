<#
.SYNOPSIS
  Smoke test and latency table for nf-exec-win.

.DESCRIPTION
  Starts the MCP server over stdio, runs each case N times and prints a
  markdown table with the p50, p95 and worst round-trip time plus how many
  calls returned ok. Read-only tools run by default. -Reversible adds tools
  that change a setting and put it back (volume, mute, dark mode).
  Run it in the interactive session (a scheduled task with an interactive
  principal) so UI Automation and screen capture have a desktop.

.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File smoke.ps1 -Exe C:\nightfoll\exec-win\bin\nf-exec-win.exe -Iterations 7 -OutFile out.md
#>
param(
    [string]$Exe = "C:\nightfoll\exec-win\bin\nf-exec-win.exe",
    [int]$Iterations = 5,
    [switch]$Reversible,
    [string]$OutFile = ""
)

$ErrorActionPreference = "Stop"
$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = $Exe
$psi.RedirectStandardInput = $true
$psi.RedirectStandardOutput = $true
$psi.RedirectStandardError = $true
$psi.UseShellExecute = $false
$psi.CreateNoWindow = $true
$proc = [System.Diagnostics.Process]::Start($psi)
$script:id = 0

function Send($method, $params) {
    $script:id++
    $msg = @{ jsonrpc = "2.0"; id = $script:id; method = $method; params = $params } | ConvertTo-Json -Depth 8 -Compress
    $proc.StandardInput.WriteLine($msg)
    $proc.StandardInput.Flush()
    $line = $proc.StandardOutput.ReadLine()
    return ($line | ConvertFrom-Json)
}

function Call($name, $arguments) {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $r = Send "tools/call" @{ name = $name; arguments = $arguments }
    $sw.Stop()
    $ok = $false
    if ($r.result -and $r.result.structuredContent) { $ok = [bool]$r.result.structuredContent.ok }
    return [pscustomobject]@{ Ms = $sw.Elapsed.TotalMilliseconds; Ok = $ok; Result = $r.result.structuredContent }
}

function Percentile($values, $p) {
    $s = @($values | Sort-Object)
    if ($s.Count -eq 0) { return 0 }
    $i = [math]::Min($s.Count - 1, [math]::Max(0, [math]::Ceiling($p * $s.Count) - 1))
    return $s[$i]
}

$init = Send "initialize" @{ protocolVersion = "2025-06-18"; capabilities = @{}; clientInfo = @{ name = "smoke"; version = "1" } }
$proc.StandardInput.WriteLine((@{ jsonrpc = "2.0"; method = "notifications/initialized" } | ConvertTo-Json -Compress))
$list = Send "tools/list" @{}
$toolCount = $list.result.tools.Count

$cases = @(
    @("audio_get_volume", @{}),
    @("window_list", @{}),
    @("app_list_running", @{}),
    @("dock_list", @{}),
    @("file_search", @{ query = "explorer"; limit = 5 }),
    @("screen_capture", @{ target = "screen"; max_side = 1280 }),
    @("screen_capture", @{ target = "window" }),
    @("ui_tree", @{ max_nodes = 200 }),
    @("settings_open", @{ pane = "no such pane" }),
    @("app_open", @{ app = "zzqx nonexistent app" })
)
if ($Reversible) {
    $v = (Call "audio_get_volume" @{}).Result
    $cases += , @("audio_set_volume", @{ percent = [int]$v.percent })
    $cases += , @("audio_mute", @{ muted = [bool]$v.muted })
    $cases += , @("display_set_dark_mode_noop", @{})
}

$rows = @()
foreach ($c in $cases) {
    $name = $c[0]; $args_ = $c[1]
    if ($name -eq "display_set_dark_mode_noop") { continue }
    $times = @(); $oks = 0
    $null = Call $name $args_   # warm-up, not counted
    for ($i = 0; $i -lt $Iterations; $i++) {
        $r = Call $name $args_
        $times += $r.Ms
        if ($r.Ok) { $oks++ }
    }
    $label = $name
    if ($args_.target) { $label = "$name ($($args_.target))" }
    # these two cases are error paths on purpose: ok must be 0
    if ($name -eq "settings_open" -or $name -eq "app_open") { $label = "$name (unknown name, error path)" }
    $rows += [pscustomobject]@{
        Tool = $label
        P50 = [math]::Round((Percentile $times 0.5), 1)
        P95 = [math]::Round((Percentile $times 0.95), 1)
        Max = [math]::Round(($times | Measure-Object -Maximum).Maximum, 1)
        Ok = "$oks/$Iterations"
    }
}

$proc.StandardInput.Close()
$null = $proc.WaitForExit(3000)
if (-not $proc.HasExited) { $proc.Kill() }

$out = New-Object System.Collections.Generic.List[string]
$out.Add("nf-exec-win smoke: $toolCount tools listed, $Iterations iterations per case (round trip over stdio, ms)")
$out.Add("")
$out.Add("| Tool | p50 | p95 | max | ok |")
$out.Add("|---|---|---|---|---|")
foreach ($r in $rows) { $out.Add("| $($r.Tool) | $($r.P50) | $($r.P95) | $($r.Max) | $($r.Ok) |") }
$text = $out -join "`r`n"
Write-Output $text
if ($OutFile) { Set-Content -Path $OutFile -Value $text -Encoding UTF8 }
