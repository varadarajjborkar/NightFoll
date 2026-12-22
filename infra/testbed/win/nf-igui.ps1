# Guest side: run a PowerShell script in the interactive desktop session of the auto-logon user (ssh runs in
# session 0 with no desktop, so UI Automation and SendInput only work through a scheduled task with an
# Interactive principal). Output of the script goes to -Out; this prints it and exits with the script's code.
#   nf-igui.ps1 -Script C:\nf\runs\x\job.ps1 -Out C:\nf\runs\x\job.out [-ScriptArgs '<args>'] [-TimeoutSec 240]
param([Parameter(Mandatory)][string]$Script, [Parameter(Mandatory)][string]$Out, [string]$ScriptArgs = '', [int]$TimeoutSec = 240)
$ErrorActionPreference = 'Stop'
$name = 'nf-igui'
$user = "$env:COMPUTERNAME\$env:USERNAME"
Remove-Item $Out -ErrorAction SilentlyContinue
$cmd = "/v:on /c powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$Script`" $ScriptArgs > `"$Out`" 2>&1 & echo !errorlevel! > `"$Out.rc`""
Remove-Item "$Out.rc" -ErrorAction SilentlyContinue
# No console window: it would sit in the foreground and take the keystrokes meant for the app under test.
$act = New-ScheduledTaskAction -Execute 'conhost.exe' -Argument "--headless cmd.exe $cmd"
$pr = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Highest
$set = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit (New-TimeSpan -Seconds ($TimeoutSec + 30))
Register-ScheduledTask -TaskName $name -Action $act -Principal $pr -Settings $set -Force | Out-Null
Start-ScheduledTask -TaskName $name
# Done means the exit code file exists. The task state alone is not enough: right after Start-ScheduledTask it
# can still read Ready, which would report an empty run as a success.
$t0 = Get-Date
while ((Get-Date) -lt $t0.AddSeconds($TimeoutSec) -and -not (Test-Path "$Out.rc")) { Start-Sleep -Milliseconds 700 }
$timedOut = -not (Test-Path "$Out.rc")
if ($timedOut) { Stop-ScheduledTask -TaskName $name }
Start-Sleep -Milliseconds 500
Unregister-ScheduledTask -TaskName $name -Confirm:$false
if (Test-Path $Out) { Get-Content $Out -Raw }
if ($timedOut) { Write-Output "nf-igui: timed out after $TimeoutSec s"; exit 124 }
exit [int](Get-Content "$Out.rc" -Raw).Trim()
