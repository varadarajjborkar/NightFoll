# Run once as administrator on the laptop. Allows the model-host ports only from the LAN subnet.
param([string]$Subnet = "192.168.0.0/24", [int[]]$Ports = @(8080, 8081))
$ErrorActionPreference = "Stop"
Get-NetFirewallRule -DisplayName "nightfoll-llama-*" -ErrorAction SilentlyContinue | Remove-NetFirewallRule
New-NetFirewallRule -DisplayName "nightfoll-llama-lan" -Direction Inbound -Action Allow -Protocol TCP `
  -LocalPort $Ports -RemoteAddress $Subnet -Profile Any | Out-Null
Get-NetFirewallRule -DisplayName "nightfoll-llama-*" | Get-NetFirewallAddressFilter | Format-Table -AutoSize
