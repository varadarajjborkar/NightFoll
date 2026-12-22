# Runs once inside the Windows guest at first logon, from the unattend disc (drive with nf-setup.ps1).
# Installs OpenSSH Server, the host key, and settings that keep a GUI session alive for headless runs.
$ErrorActionPreference = 'Continue'
New-Item -ItemType Directory -Force C:\nf | Out-Null
Start-Transcript -Path C:\nf\setup.log -Append | Out-Null
$disc = Split-Path -Parent $MyInvocation.MyCommand.Path
if (-not $disc) { $disc = (Get-PSDrive -PSProvider FileSystem | Where-Object { Test-Path (Join-Path $_.Root 'nf-setup.ps1') } | Select-Object -First 1).Root }
Write-Output "disc: $disc"

# No sleep, no screen off, no lock, no screen saver: the guest has no user to wake it.
powercfg /change standby-timeout-ac 0; powercfg /change monitor-timeout-ac 0; powercfg /change hibernate-timeout-ac 0
powercfg /hibernate off
New-ItemProperty -Path 'HKCU:\Control Panel\Desktop' -Name ScreenSaveActive -Value 0 -Force | Out-Null
New-Item -Path 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\Personalization' -Force | Out-Null
Set-ItemProperty 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\Personalization' NoLockScreen 1 -Type DWord
# No automatic reboot for updates while the session is logged on.
New-Item -Path 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU' -Force | Out-Null
Set-ItemProperty 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU' NoAutoRebootWithLoggedOnUsers 1 -Type DWord

# Edge in the test guest: no first-run page and no browser sign-in (the guest uses its local account only).
New-Item -Path 'HKLM:\SOFTWARE\Policies\Microsoft\Edge' -Force | Out-Null
Set-ItemProperty 'HKLM:\SOFTWARE\Policies\Microsoft\Edge' HideFirstRunExperience 1 -Type DWord
Set-ItemProperty 'HKLM:\SOFTWARE\Policies\Microsoft\Edge' BrowserSignin 0 -Type DWord

# OpenSSH server (Feature on Demand from Windows Update over the NAT).
$cap = Get-WindowsCapability -Online -Name 'OpenSSH.Server*' | Select-Object -First 1
Write-Output "openssh capability: $($cap.Name) $($cap.State)"
if ($cap.State -ne 'Installed') { Add-WindowsCapability -Online -Name $cap.Name | Out-String | Write-Output }
Set-Service -Name sshd -StartupType Automatic
Start-Service sshd
New-NetFirewallRule -Name nf-sshd -DisplayName 'NightFoll sshd' -Enabled True -Direction Inbound -Protocol TCP -Action Allow -LocalPort 22 -ErrorAction SilentlyContinue | Out-Null
New-ItemProperty -Path 'HKLM:\SOFTWARE\OpenSSH' -Name DefaultShell -Value 'C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe' -PropertyType String -Force | Out-Null

# Host key for administrators (the account is an administrator, so sshd reads this file).
$key = Join-Path $disc 'nf_key.pub'
if (Test-Path $key) {
  $ak = 'C:\ProgramData\ssh\administrators_authorized_keys'
  New-Item -ItemType Directory -Force C:\ProgramData\ssh | Out-Null
  Copy-Item $key $ak -Force
  icacls $ak /inheritance:r /grant 'SYSTEM:(F)' /grant 'BUILTIN\Administrators:(F)' | Out-Null
  Write-Output 'authorized key installed'
}
Get-Service sshd | Out-String | Write-Output
"setup done $(Get-Date -Format s)" | Out-File C:\nf\setup.done
Stop-Transcript | Out-Null
