# Registers a Scheduled Task that starts the model host at logon of the current user (hidden, no elevation).
# Run once as the logged-in user (an SSH session as that user is enough).
param([ValidateSet("single", "dual")][string]$Config = "single")
$ErrorActionPreference = "Stop"
$arg = "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File C:\nightfoll\scripts\nf-serve.ps1 -Action start -Config $Config"
$action = New-ScheduledTaskAction -Execute "powershell.exe" -Argument $arg
$trigger = New-ScheduledTaskTrigger -AtLogOn -User "$env:USERDOMAIN\$env:USERNAME"
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable `
  -ExecutionTimeLimit ([TimeSpan]::Zero) -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1)
$principal = New-ScheduledTaskPrincipal -UserId "$env:USERDOMAIN\$env:USERNAME" -LogonType Interactive -RunLevel Limited
Register-ScheduledTask -TaskName "nightfoll-model-host" -Action $action -Trigger $trigger -Settings $settings -Principal $principal -Force | Out-Null
Get-ScheduledTask -TaskName "nightfoll-model-host" | Select-Object TaskName, State
