# Laptop side: type a line into the guest console through the QEMU monitor (only for setup, before ssh works).
#   sendkeys.ps1 -Text 'powershell' ; sendkeys.ps1 -Keys 'meta_l-r,ret'
param([string]$Text = '', [string]$Keys = '')
$map = @{ ' ' = 'spc'; '.' = 'dot'; '-' = 'minus'; '/' = 'slash'; '\' = 'backslash'; ':' = 'shift-semicolon'; ';' = 'semicolon'; '=' = 'equal'; ',' = 'comma'; '_' = 'shift-minus' }
$list = @()
if ($Keys) { $list += $Keys -split ',' }
foreach ($ch in $Text.ToCharArray()) {
  $s = [string]$ch
  if ($map.ContainsKey($s)) { $list += $map[$s] } elseif ($s -cmatch '[A-Z]') { $list += "shift-$($s.ToLower())" } else { $list += $s }
}
$c = New-Object Net.Sockets.TcpClient('127.0.0.1', 4444); $st = $c.GetStream()
foreach ($k in $list) { $b = [Text.Encoding]::ASCII.GetBytes("sendkey $k`r`n"); $st.Write($b, 0, $b.Length); Start-Sleep -Milliseconds 250 }
Start-Sleep -Milliseconds 400; $c.Close()
