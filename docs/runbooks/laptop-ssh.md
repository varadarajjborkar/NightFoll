# Runbook: let the Mac reach the RTX 4060 laptop over SSH

Audience: whoever is at the Windows laptop (the user, or a Claude session running on it). Run every block in PowerShell opened with "Run as administrator". Nothing here exposes the laptop to the internet; it only accepts key-based SSH from the local network.

## 1. Report basic facts

```powershell
hostname
ipconfig | Select-String "IPv4"
nvidia-smi --query-gpu=name,memory.total,driver_version --format=csv,noheader
Get-PSDrive -PSProvider FileSystem | Select-Object Name,@{n="FreeGB";e={[math]::Round($_.Free/1GB,1)}}
wsl --status
whoami
```

## 2. Install and start OpenSSH Server

```powershell
Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0
Start-Service sshd
Set-Service -Name sshd -StartupType Automatic
if (-not (Get-NetFirewallRule -Name "OpenSSH-Server-In-TCP" -ErrorAction SilentlyContinue)) {
  New-NetFirewallRule -Name "OpenSSH-Server-In-TCP" -DisplayName "OpenSSH Server (sshd)" -Enabled True -Direction Inbound -Protocol TCP -Action Allow -LocalPort 22
}
Get-Service sshd
```

If the Wi-Fi network is marked "Public", Windows may still block inbound connections; set it to Private:

```powershell
Get-NetConnectionProfile | Set-NetConnectionProfile -NetworkCategory Private
```

## 3. Trust the Mac's key (key login only)

The Mac's public key:

```
ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEUcr6syskP99KMEWKulHCHzUqyuFGUtT2tcxiS7MMu/ nightfoll-mac-dev
```

Windows reads keys for administrator accounts from a special file, not from the user's home folder. This block writes both places so it works either way:

```powershell
$key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEUcr6syskP99KMEWKulHCHzUqyuFGUtT2tcxiS7MMu/ nightfoll-mac-dev"

# administrators (most personal laptops)
$admin = "C:\ProgramData\ssh\administrators_authorized_keys"
Add-Content -Path $admin -Value $key
icacls.exe $admin /inheritance:r /grant "Administrators:F" /grant "SYSTEM:F"

# standard users
$userDir = Join-Path $env:USERPROFILE ".ssh"
New-Item -ItemType Directory -Force -Path $userDir | Out-Null
Add-Content -Path (Join-Path $userDir "authorized_keys") -Value $key

Restart-Service sshd
```

## 4. Tell the Mac side

Send back: the IPv4 address, the `whoami` output, the `nvidia-smi` line, free disk per drive, and whether WSL2 is installed. The Mac will then connect with `ssh -i ~/.ssh/nightfoll_ed25519 <user>@<ip>`.

## Later: access from anywhere

If work continues after 2026-12-21, install Tailscale on both machines and connect over the tailnet address instead of opening any port on the router.
