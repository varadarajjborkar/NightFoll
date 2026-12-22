# Laptop side control of the NightFoll Windows test guest (QEMU with WHPX). Everything lives in C:\nightfoll-vm.
#   nfvm.ps1 start [-Install]   start the guest detached (with -Install the Windows ISO and unattend disc are attached)
#   nfvm.ps1 stop               ACPI power off, hard stop after 60 s
#   nfvm.ps1 kill               quit QEMU now
#   nfvm.ps1 mon '<cmd>'        one QEMU monitor command (sendkey ret, screendump ...)
#   nfvm.ps1 shot <name>        screendump of the guest console to C:\nightfoll-vm\shots\<name>.png
#   nfvm.ps1 status             running state and available host RAM
# A watchdog quits the guest when available host RAM stays under 0.5 GB (the laptop model servers come first).
param([Parameter(Position = 0)][string]$Action = 'status', [Parameter(Position = 1)][string]$Arg = '', [switch]$Install)
$ErrorActionPreference = 'Stop'
$root = 'C:\nightfoll-vm'
$qemu = "$root\qemu\qemu-system-x86_64.exe"
$disk = "$root\nfwin.qcow2"
$pidf = "$root\qemu.pid"
$monPort = 4444

function Get-AvailGB { [math]::Round((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1MB, 2) }
function Get-QemuProc { if (Test-Path $pidf) { Get-Process -Id ([int](Get-Content $pidf)) -ErrorAction SilentlyContinue | Where-Object { $_.ProcessName -like 'qemu-system*' } } }
function Send-Monitor([string]$cmd) {
  $c = New-Object Net.Sockets.TcpClient('127.0.0.1', $monPort)
  $s = $c.GetStream(); $b = [Text.Encoding]::ASCII.GetBytes("$cmd`r`n"); $s.Write($b, 0, $b.Length); Start-Sleep -Milliseconds 400; $c.Close()
}

switch ($Action) {
  'status' {
    $p = Get-QemuProc
    "guest: " + $(if ($p) { "running pid $($p.Id), working set $([int]($p.WorkingSet64/1MB)) MB" } else { 'stopped' })
    "available host RAM: $(Get-AvailGB) GB"
  }
  'start' {
    if (Get-QemuProc) { 'already running'; return }
    $a = Get-AvailGB
    if ($a -lt 3.8) { throw "available host RAM $a GB is under 3.8 GB: not starting a 3 GB guest" }
    if (-not (Test-Path $disk)) { & "$root\qemu\qemu-img.exe" create -f qcow2 $disk 64G | Out-Null }
    $qa = @(
      '-name', 'nfwin', '-machine', 'q35,accel=whpx,pflash0=fw', '-cpu', 'host', '-smp', '4', '-m', '3072',
      # Firmware code only, no writable variable flash: the Windows QEMU build ships no vars template and OVMF
      # hangs on a blank one. Boot variables live in RAM, so the disk boots through \EFI\Boot\bootx64.efi.
      '-blockdev', "driver=file,filename=$root\qemu\share\edk2-x86_64-code.fd,node-name=fw,read-only=on",
      '-drive', "if=none,id=hd,file=$disk,format=qcow2", '-device', 'nvme,drive=hd,serial=nfwin0,bootindex=2',
      '-device', 'ahci,id=ahci',
      '-netdev', 'user,id=n0,hostfwd=tcp:127.0.0.1:22222-:22', '-device', 'e1000e,netdev=n0',
      '-device', 'VGA', '-device', 'qemu-xhci', '-device', 'usb-kbd', '-device', 'usb-tablet',
      '-L', "$root\qemu\share", '-vnc', '127.0.0.1:1', '-display', 'none', '-rtc', 'base=localtime',
      '-monitor', "tcp:127.0.0.1:$monPort,server,nowait", '-pidfile', $pidf)
    if ($Install) {
      $qa += @('-drive', "if=none,id=cd0,media=cdrom,readonly=on,file=$root\iso\win11-ent-eval.iso", '-device', 'ide-cd,drive=cd0,bus=ahci.0,bootindex=1',
                 '-drive', "if=none,id=cd1,media=cdrom,readonly=on,file=$root\iso\unattend.iso", '-device', 'ide-cd,drive=cd1,bus=ahci.1')
    }
    Remove-Item $pidf -ErrorAction SilentlyContinue
    $line = "`"$qemu`" " + (($qa | ForEach-Object { if ($_ -match '\s') { "`"$_`"" } else { $_ } }) -join ' ') + " > $root\qemu.out 2>&1"
    Set-Content -Path "$root\launch.cmd" -Value "@echo off`r`n:: System32 has an en-US folder that QEMU would open as its keymap: run from our own folder.`r`ncd /d $root`r`n$line" -Encoding ASCII
    $r = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = "cmd.exe /c $root\launch.cmd" }
    Start-Sleep 3
    # Watchdog: quit the guest when available RAM stays under 0.5 GB for 3 reads in a row; ends with the guest.
    $wd = @'
$pidf = 'C:\nightfoll-vm\qemu.pid'; $low = 0
while ($true) {
  Start-Sleep 10
  if (-not (Test-Path $pidf)) { exit }
  $p = Get-Process -Id ([int](Get-Content $pidf)) -ErrorAction SilentlyContinue
  if (-not $p) { exit }
  $a = (Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1MB
  if ($a -lt 0.5) { $low++ } else { $low = 0 }
  if ($low -ge 3) { "$(Get-Date -Format s) available $a GB: quitting the guest" | Out-File -Append C:\nightfoll-vm\watchdog.log; Stop-Process -Id $p.Id -Force; exit }
}
'@
    Set-Content -Path "$root\watchdog.ps1" -Value $wd
    Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = "powershell.exe -NoProfile -WindowStyle Hidden -File $root\watchdog.ps1" } | Out-Null
    Start-Sleep 2
    $p = Get-QemuProc
    if ($p) { "started pid $($p.Id)" } else { "did not start: " + (Get-Content "$root\qemu.out" -Raw); exit 1 }
  }
  'stop' {
    if (-not (Get-QemuProc)) { 'stopped'; return }
    Send-Monitor 'system_powerdown'
    for ($i = 0; $i -lt 30 -and (Get-QemuProc); $i++) { Start-Sleep 2 }
    if (Get-QemuProc) { Send-Monitor 'quit'; Start-Sleep 2 }
    'stopped'
  }
  'mon' { Send-Monitor $Arg; 'sent' }
  'shot' { New-Item -ItemType Directory -Force "$root\shots" | Out-Null; Send-Monitor "screendump $root\shots\$Arg.png -f png"; Start-Sleep 1; "$root\shots\$Arg.png" }
  'kill' { if (Get-QemuProc) { Send-Monitor 'quit' }; 'stopped' }
  default { throw "unknown action $Action" }
}
