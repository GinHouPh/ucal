Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$root = [System.Windows.Automation.AutomationElement]::RootElement
$cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, 15512)
$win = $root.FindFirst([System.Windows.Automation.TreeScope]::Children, $cond)
if (-not $win) { Write-Output 'WINDOW NOT FOUND'; exit 1 }
Write-Output ("window: '" + $win.Current.Name + "'")
$all = $win.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
Write-Output ("elements: " + $all.Count)
$names = @{}
foreach ($e in $all) {
    $n = $e.Current.Name
    $t = $e.Current.ControlType.ProgrammaticName
    if ($n) { $key = "$t|$n"; $names[$key] = [int]$names[$key] + 1 }
}
Write-Output ("named elements: " + $names.Count)
$names.GetEnumerator() | Sort-Object Value -Descending | Select-Object -First 45 | ForEach-Object { Write-Output ($_.Value.ToString() + "x " + $_.Key) }
