# Run once for each tab with the Hanword 2022 character dialog open.
# In the first five seconds, click the first symbol in the selected tab.
param([Parameter(Mandatory=$true)][ValidateRange(0,3)][int]$Tab,
      [string]$OutputFile = (Join-Path $PSScriptRoot "tab-$Tab.tsv"))
$ErrorActionPreference = 'Stop'
if (Test-Path $OutputFile) { throw 'Choose a new output file.' }
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
if (-not ('RenkuPickerKey' -as [type])) {
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class RenkuPickerKey {
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr h, int msg, IntPtr k, IntPtr param);
    public static void Press(int window, int key) {
        IntPtr h = (IntPtr)window;
        if (GetForegroundWindow() != h) throw new Exception("Character dialog lost focus");
        SendMessage(h, 256, (IntPtr)key, (IntPtr)1);
        SendMessage(h, 257, (IntPtr)key, (IntPtr)1);
    }
}
'@
}
Start-Sleep 5
$a = [Windows.Automation.AutomationElement]
$dlg = $a::FocusedElement
$walker = [Windows.Automation.TreeWalker]::RawViewWalker
while ($dlg -and $dlg.Current.ClassName -ne 'DialogImpl') {
    $dlg = $walker.GetParent($dlg)
}
if (!$dlg -or $dlg.Current.Name -ne ([string][char]0xbb38+[char]0xc790+[char]0xd45c)) {
    throw 'Focus the Hanword character dialog.'
}
$process = Get-Process -Id $dlg.Current.ProcessId
if ($process.Name -ne 'Hwp' -or $process.MainModule.FileVersionInfo.FileMajorPart -ne 12) {
    throw 'Expected Hanword 2022.'
}
$hw = $dlg.Current.NativeWindowHandle
function Get-ChildrenByClass([string]$name) {
    $condition = New-Object Windows.Automation.PropertyCondition($a::ClassNameProperty,$name)
    $dlg.FindAll([Windows.Automation.TreeScope]::Descendants,$condition)
}
function Read-Code {
    $s = $field.Current.Name
    if ($s -match '(?:^|: *)([0-9A-Fa-f]{2,6}) ') { return $matches[1] }
    throw "Unexpected field $s"
}
$areas = @(Get-ChildrenByClass 'ListBoxItem')
$field = @(Get-ChildrenByClass 'EditImplBase')[0]
$panel = @(Get-ChildrenByClass 'SymbolPanelImpl')[0]
if ($areas.Count -ne @(30,151,29,13)[$Tab]) { throw 'Unexpected tab or customized categories.' }
$utf8 = New-Object Text.UTF8Encoding($false)
for ($i=0; $i -lt $areas.Count; $i++) {
    $areas[$i].GetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern).Select()
    $panel.SetFocus()
    [RenkuPickerKey]::Press($hw,36)
    $first = Read-Code
    [RenkuPickerKey]::Press($hw,39)
    $second = Read-Code
    [RenkuPickerKey]::Press($hw,40)
    $next = Read-Code
    [RenkuPickerKey]::Press($hw,35)
    $last = Read-Code
    $count = $panel.Current.BoundingRectangle.Height
    $values = "$second $next"
    if ($Tab -eq 0) {
        [RenkuPickerKey]::Press($hw,36)
        $slots = New-Object System.Collections.Generic.List[string]
        while ($slots.Count -lt 4096) {
            $v = Read-Code
            if ($slots.Count -and $v -eq $first -and $slots[$slots.Count-1] -eq $last) {break}
            $slots.Add($v)
            [RenkuPickerKey]::Press($hw,39)
        }
        if ($slots.Count -eq 4096) {throw 'Could not confirm wraparound.'}
        $count = $slots.Count
        $values = $slots -join ' '
    }
    $line = @("TAB$Tab",$i,$areas[$i].Current.Name,$first,$last,$count,$values) -join "`t"
    [IO.File]::AppendAllText($OutputFile,$line+"`n",$utf8)
}
