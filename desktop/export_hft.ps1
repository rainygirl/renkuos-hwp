# Run locally on Windows with Hanword 2022, Python 3 and PyMuPDF.
param([string]$OfficeRoot='C:\Program Files (x86)\Hnc\Office 2022')
$ErrorActionPreference='Stop'
& python -c 'import pymupdf'
if($LASTEXITCODE){throw 'Install PyMuPDF first'}
$dir=Join-Path ([Environment]::GetFolderPath('MyDocuments')) ('RenkuHWP-'+[guid]::NewGuid())
[void](New-Item -ItemType Directory -Path $dir)
foreach($id in @('HGGGT','HGGMJ','HGJGT')){
 $files=@(Get-ChildItem -LiteralPath $OfficeRoot -Filter "$id.HFT" -Recurse -File)
 if($files.Count -ne 1){throw "Expected one $id.HFT under $OfficeRoot"}
 Copy-Item -LiteralPath $files[0].FullName -Destination $dir
}
$owned=New-Object -ComObject HWPFrame.HwpObject
try {
 $owned.XHwpWindows.Item(0).Visible=$true
 if($owned.Version -notlike '12.*'){throw 'Hanword 2022 required'}
function insert41($face,$chars,$size) {
 $pr=$owned.HParameterSet.HCharShape
 $owned.HAction.GetDefault("CharShape",$pr.HSet)
 $pr.FaceNameHangul=$face
 $pr.FontTypeHangul=$owned.FontType("HFT")
 $pr.Height=$size
 [void]$owned.HAction.Execute("CharShape",$pr.HSet)
 $param=$owned.HParameterSet.HInsertText
 $owned.HAction.GetDefault("InsertText",$param.HSet)
 $param.Text=$chars
 [void]$owned.HAction.Execute("InsertText",$param.HSet)
}
$ks=[Text.Encoding]::GetEncoding(949)
$builder=New-Object Text.StringBuilder
for($r=176;$r -le 200;$r++){ for($j=161;$j -le 254;$j++){[void]$builder.Append($ks.GetString([byte[]]@($r,$j)))} }
for($j=12593;$j -le 12632;$j++){[void]$builder.Append([char]$j)}
$set41=$builder.ToString()
$faces=@('한양견고딕','한양견명조','한양중고딕')
for($j=0;$j -lt 3;$j++){
 [void]$owned.Run('FileNew')
 insert41 $faces[$j] $set41 1400
 $pr=$owned.HParameterSet.HCharShape
 $owned.HAction.GetDefault("CharShape",$pr.HSet)
 if($pr.FaceNameHangul -ne $faces[$j] -or $pr.FontTypeHangul -ne $owned.FontType("HFT")){throw "Font mismatch $j"}
 if(!$owned.SaveAs((Join-Path $dir "out$j.PDF"),"PDF","")){throw "PDF export failed $j"}
}
[void]$owned.Run('FileNew')
foreach($face in $faces) {
 insert41 $face '가나다 한글 시험' 3000
 [void]$owned.Run('BreakPara')
}
foreach($ext in @('PDF','HWPX')) {
 if(!$owned.SaveAs((Join-Path $dir "actual.$ext"),$ext,"")){throw "Sample export failed $ext"}
}
} finally { $owned.Quit() }
& python (Join-Path $PSScriptRoot 'hft_paths.py') $dir
if($LASTEXITCODE){throw 'Contour conversion failed'}
Write-Output $dir
