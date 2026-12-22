# Guest side, elevated: fallback when the OpenSSH capability from Windows Update stalls. Installs Microsoft's
# Win32-OpenSSH MSI from the disc (openssh.msi, nf_key.pub and this script) after checking its signature.
$ErrorActionPreference = 'Continue'
$disc = Split-Path -Parent $MyInvocation.MyCommand.Path
New-Item -ItemType Directory -Force C:\nf, C:\ProgramData\ssh | Out-Null
Start-Transcript -Path C:\nf\setup.log -Append | Out-Null
$sig = Get-AuthenticodeSignature "$disc\openssh.msi"
Write-Output "openssh.msi signature: $($sig.Status) $($sig.SignerCertificate.Subject)"
if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation') { Write-Output 'refusing the MSI'; Stop-Transcript; return }
Start-Process msiexec.exe -ArgumentList "/i `"$disc\openssh.msi`" /qn /norestart ADDLOCAL=Server" -Wait
Set-Service -Name sshd -StartupType Automatic
New-NetFirewallRule -Name nf-sshd -DisplayName 'NightFoll sshd' -Enabled True -Direction Inbound -Protocol TCP -Action Allow -LocalPort 22 -ErrorAction SilentlyContinue | Out-Null
New-Item -Path 'HKLM:\SOFTWARE\OpenSSH' -Force -ErrorAction SilentlyContinue | Out-Null
New-ItemProperty -Path 'HKLM:\SOFTWARE\OpenSSH' -Name DefaultShell -Value 'C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe' -PropertyType String -Force | Out-Null
$ak = 'C:\ProgramData\ssh\administrators_authorized_keys'
Copy-Item "$disc\nf_key.pub" $ak -Force
icacls $ak /inheritance:r /grant 'SYSTEM:(F)' /grant 'BUILTIN\Administrators:(F)' | Out-Null
# The MSI does not put its folder on PATH for the subsystem: scp and sftp close without the full path.
$cf = 'C:\ProgramData\ssh\sshd_config'
(Get-Content $cf) -replace '^Subsystem\s+sftp.*', "Subsystem`tsftp`tC:/PROGRA~1/OpenSSH/sftp-server.exe" | Set-Content $cf -Encoding ASCII
Restart-Service sshd
Get-Service sshd | Out-String | Write-Output
"setup done $(Get-Date -Format s)" | Out-File C:\nf\setup.done
Stop-Transcript | Out-Null
