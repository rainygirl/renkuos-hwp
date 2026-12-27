# Windows PowerShell 5.1, Hanword 2022. Only open the supplied test files
# and save to a new result directory. Keep Hanword's file prompts enabled.
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$dir=Join-Path $env:TEMP ('RenkuHWP-font-test-'+[guid]::NewGuid())
[void](New-Item -ItemType Directory -Path $dir)
function Read-Part($zip,$name) {
    $reader=New-Object IO.StreamReader($zip.GetEntry($name).Open(),[Text.Encoding]::UTF8)
    try { return $reader.ReadToEnd() } finally { $reader.Dispose() }
}
$h=New-Object -ComObject HWPFrame.HwpObject
try {
    if ([string]$h.Version -notmatch '^12[,.]') { throw 'Hanword 2022 required' }
    $h.XHwpWindows.Item(0).Visible=$true
    $source=Join-Path $PSScriptRoot 'outline38.hwpx'
    $sample=Join-Path $PSScriptRoot 'compose39.hwpx'
    $faces=@('한양견고딕','한양견명조','한양중고딕 Italic')
    for($i=0;$i -lt 4;$i++){
        $base=Join-Path $dir "case-$i"
        if ($i -lt 3) {
            Copy-Item $source "$base.hwpx"
            $zip=[IO.Compression.ZipFile]::Open("$base.hwpx",[IO.Compression.ZipArchiveMode]::Update)
            try {
                $part='Contents/header.xml'
                $xml=Read-Part $zip $part
                if (!$xml.Contains('face="한양견고딕" type="HFT"')) {throw 'HFT fixture mismatch'}
                $xml=$xml.Replace('face="한양견고딕"',('face="'+$faces[$i]+'"'))
                $zip.GetEntry($part).Delete()
                $dest=$zip.CreateEntry($part).Open()
                try {
                    $bytes=[Text.Encoding]::UTF8.GetBytes($xml)
                    $dest.Write($bytes,0,$bytes.Length)
                } finally { $dest.Dispose() }
            } finally { $zip.Dispose() }
        } else { Copy-Item $sample "$base.hwpx" }
        if (!$h.Open("$base.hwpx",'HWPX','')) {throw "Open failed for case $i"}
        if (!$h.SaveAs("$base.pdf",'PDF','')) {throw "PDF export failed for case $i"}
        if (!$h.SaveAs("$base-resaved.hwpx",'HWPX','')) {throw "Resave failed for case $i"}
        $zip=[IO.Compression.ZipFile]::OpenRead("$base-resaved.hwpx")
        try {
            if ($i -lt 3) {
                $header=Read-Part $zip 'Contents/header.xml'
                $present=$header.Contains(('face="'+$faces[$i]+'"'))
                Write-Output ("case {0} family retained {1} (verify PDF separately)" -f $i,$present)
            } else {
                $xml=Read-Part $zip 'Contents/section0.xml'
                if (!$xml.Contains(':dutmal ') -or !$xml.Contains(':compose ')) {throw 'Missing native control'}
                Write-Output 'Ruby and overlap retained'
            }
        } finally { $zip.Dispose() }
    }
} finally {
    $h.Quit()
    [void][Runtime.InteropServices.Marshal]::ReleaseComObject($h)
    Write-Output $dir
}
