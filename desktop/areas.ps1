# Keep the Hancom character dialog open. Select its desired tab and
# select an area within 5 seconds of running this script.
param([Parameter(Mandatory=$true)][ValidateRange(0,3)][int]$Tab)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Write-Host "Focus the Hancom area list in the next five seconds."
Start-Sleep -Seconds 5
$el=[System.Windows.Automation.AutomationElement]::FocusedElement
$proc=Get-Process -Id $el.Current.ProcessId
if ($proc.MainModule.FileVersionInfo.FileMajorPart -ne 13) { throw 'Expected Hanword 2024 (13.x).' }
if ($proc.ProcessName -notmatch '^Hwp(64)?$') {
    throw 'Focus the area list in Hwp.exe.'
}
$walker=[System.Windows.Automation.TreeWalker]::ControlViewWalker
while ($el -and $el.Current.ControlType -ne [System.Windows.Automation.ControlType]::List) {
    $el=$walker.GetParent($el)
}
if (!$el) { throw 'List not available via UI Automation.' }
$items=$el.FindAll([System.Windows.Automation.TreeScope]::Children,[System.Windows.Automation.Condition]::TrueCondition)
$names=@($items | Where-Object { $_.Current.ControlType -eq [System.Windows.Automation.ControlType]::ListItem } | ForEach-Object { $_.Current.Name })
if ($names.Count -lt 2 -or ($names | Where-Object { !$_.Trim() -or $_ -match '[\t\r\n]' })) { throw 'List labels unavailable.' }
$path=Join-Path $PSScriptRoot 'areas.tsv'
$keep=@()
if (Test-Path $path) { $keep=@([IO.File]::ReadAllLines($path) | Where-Object { !$_.StartsWith("@$Tab`t") }) }
$rows=@($names | ForEach-Object { "@$Tab`t$_" })
[IO.File]::WriteAllLines($path,[string[]]($keep+$rows),[Text.UTF8Encoding]::new($false))
Write-Output $rows
