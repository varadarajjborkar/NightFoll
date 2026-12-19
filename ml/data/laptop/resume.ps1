# Logon task: hold a WSL session open (keeps the systemd user manager alive) and restart fetch units.
$r = Get-Process wsl -ErrorAction SilentlyContinue
Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{CommandLine='wsl.exe -d Ubuntu -e sleep infinity'} | Out-Null
Start-Sleep 15
wsl.exe -d Ubuntu -e bash /home/varadaraj/nf/resume.sh
