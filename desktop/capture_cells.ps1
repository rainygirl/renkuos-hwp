# Run once for each tab with the Hanword 2022 character dialog open.
# In the first five seconds, click the first symbol in the selected tab.
param([Parameter(Mandatory=$true)][ValidateRange(1,3)][int]$Tab,
      [switch]$Remaining,
      [string]$OutputFile = (Join-Path $PSScriptRoot "slots-$Tab.txt"))
$ErrorActionPreference = 'Stop'
if (Test-Path $OutputFile) { throw 'Choose a new output file.' }
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
if (-not ('CellRead' -as [type])) {
Add-Type -ReferencedAssemblies @('UIAutomationClient','UIAutomationTypes','WindowsBase') -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Windows.Automation;
using System.Text;
public static class CellRead{
 [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr h,int m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
 public static string Run(AutomationElement d,AutomationElement ed,int count,int seek){
  IntPtr h=(IntPtr)d.Current.NativeWindowHandle;
  int pid=d.Current.ProcessId;
  if(d.Current.ClassName!="DialogImpl"||d.Current.Name!="문자표")throw new Exception("not picker");
  var s=new StringBuilder();
  for(int i=0;i<count;i++){
   uint p;GetWindowThreadProcessId(h,out p);if(p!=pid)throw new Exception("closed");
   if(i==0 && seek>=0){
    if(seek%16!=0 || seek>65535)throw new ArgumentException("row boundary");
    SendMessage(h,256,(IntPtr)36,(IntPtr)1);
    for(int row=0;row<seek/16;row++){
     GetWindowThreadProcessId(h,out p);if(p!=pid)throw new Exception("closed");
     SendMessage(h,256,(IntPtr)40,(IntPtr)1);
    }
   }else SendMessage(h,256,(IntPtr)39,(IntPtr)1);
   string name=ed.Current.Name;
   int start=name.IndexOf(": ")+2;if(start==1)start=0;
   string val=name.Substring(start,name.IndexOf(" ",start)-start);
   Convert.ToInt32(val,16);
   if(i!=0)s.Append(' ');
   s.Append(val);
  }
  return s.ToString();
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

$areas = @(Get-ChildrenByClass 'ListBoxItem')
$ed = @(Get-ChildrenByClass 'EditImplBase')[0]
$panel = @(Get-ChildrenByClass 'SymbolPanelImpl')[0]
$rows = @(Get-Content -Encoding UTF8 (Join-Path $PSScriptRoot "areas2022/tab-$Tab.tsv"))
if ($areas.Count -ne $rows.Count) { throw 'Check selected tab.' }
$utf = New-Object Text.UTF8Encoding($false)
function report([string]$s) { [IO.File]::AppendAllText($OutputFile,$s+"`n",$utf) }
$t = $Tab
$pending = @()
if($Remaining){ $pending = @(Get-Content -Encoding UTF8 (Join-Path $PSScriptRoot "areas2022/pending.tsv")) }
foreach($row in $rows) {
 $r=$row.Split("`t")
 $i=[int]$r[1]
 $begin=0
 if($Remaining) {
  $entry = @($pending | Where-Object { $_.StartsWith("$t`t$i`t") })
  if(!$entry.Count){continue}
  $begin=[int]($entry[0].Split("`t")[2])
 }
 if($areas[$i].Current.Name -ne $r[2]) {throw "Area mismatch at $i"}
 $first=[Convert]::ToInt32($r[3],16)
 $last=[Convert]::ToInt32($r[4],16)
 $n=$last-$first+1
 if($t -eq 3) {
  $n=0
  for($v=$first;$v -le $last;$v++){ if(($v%256) -ge 161 -and ($v%256) -le 254){$n++} }
 }
 $areas[$i].GetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern).Select()
 $panel.SetFocus()
 Start-Sleep -Milliseconds 150
 $label=$areas[$i].Current.Name
 report ("AREA "+$t+" "+$i+" "+$n+" "+$label)
 for($offset=$begin;$offset -lt $n;$offset+=256){
  $seek=-1
  if($offset -eq $begin){$seek=$offset}
  for($attempt=0;$attempt -lt 3;$attempt++){
   $block=[CellRead]::Run($dlg,$ed,[Math]::Min(256,$n-$offset),$seek)
   $tokens=$block.Split(' ')
   $ok=$true
   for($x=0;$x -lt $tokens.Count;$x++){
    $idx=$offset+$x
    $want=$first+$idx
    if($t -eq 3){
     $column=($first%256)-161+$idx
     $want=$first-($first%256)+256*[Math]::Floor($column/94)+161+($column%94)
    }
    if([Convert]::ToInt32($tokens[$x],16) -ne $want){$ok=$false;break}
   }
   report ("DATA "+$t+" "+$i+" "+$offset+" "+$block)
   if($ok){break}
   $panel.SetFocus()
   Start-Sleep -Milliseconds 300
   $seek=$offset
  }
  if(!$ok){throw "Read mismatch at tab $t region $i offset $offset"}
 }
 $back=[CellRead]::Run($dlg,$ed,1,-1)
 report ("WRAP "+$t+" "+$i+" "+$back)
}
