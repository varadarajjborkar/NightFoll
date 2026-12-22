# Helpers for the check scripts: read text from a top-level window through UI Automation.
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
function Get-WindowText([string]$titleLike) {
  $root = [System.Windows.Automation.AutomationElement]::RootElement
  $wins = $root.FindAll([System.Windows.Automation.TreeScope]::Children, [System.Windows.Automation.Condition]::TrueCondition)
  foreach ($w in $wins) {
    if ($w.Current.Name -like $titleLike) {
      # UI Automation can fail for a moment on a freshly changed window (E_UNEXPECTED): try a few times.
      $all = $null
      for ($i = 0; $i -lt 5 -and $null -eq $all; $i++) {
        try { $all = $w.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) }
        catch { Start-Sleep -Seconds 1 }
      }
      $txt = ''
      foreach ($e in $all) {
        $ct = $e.Current.ControlType.ProgrammaticName
        if ($ct -eq 'ControlType.Document' -or $ct -eq 'ControlType.Edit') {
          $vp = $null
          if ($e.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$vp)) { $txt += $vp.Current.Value }
          else { $tp = $null; if ($e.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]$tp)) { $txt += $tp.DocumentRange.GetText(-1) } }
        }
      }
      return @{ title = $w.Current.Name; text = $txt }
    }
  }
  return $null
}
function Get-WindowTitles { Get-Process | Where-Object { $_.MainWindowTitle } | ForEach-Object { "$($_.ProcessName): $($_.MainWindowTitle)" } }
