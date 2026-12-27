# Run in Windows PowerShell with Hanword 2022. The source PDFs are never overwritten.
param([Parameter(Mandatory=$true)][string]$Corpus)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath $Corpus).Path
$ids = @('21664','21940','21941','21942','21943','21944','21959','22100')
foreach ($id in $ids) {
    if (!(Test-Path -LiteralPath (Join-Path $root "$id.hwpx") -PathType Leaf)) {
        throw "Missing $id.hwpx"
    }
}
$dest = Join-Path $root ("Hanword2022-{0}" -f [guid]::NewGuid())
[void](New-Item -ItemType Directory -Path $dest)
$editor = New-Object -ComObject HWPFrame.HwpObject
try {
    $editor.XHwpWindows.Item(0).Visible = $true
    $version = [string]$editor.Version
    if ($version -notmatch '^12[.,]') { throw "Expected Hanword 2022, got $version" }
    Set-Content -LiteralPath (Join-Path $dest 'version.txt') -Encoding ascii -Value $version
    foreach ($id in $ids) {
        $source = Join-Path $dest "$id.hwpx"
        Copy-Item -LiteralPath (Join-Path $root "$id.hwpx") -Destination $source
        if (!$editor.Open($source, 'HWPX', '')) { throw "Open failed for $id" }
        if (!$editor.SaveAs((Join-Path $dest "$id.pdf"), 'PDF', '')) {
            throw "PDF export failed for $id"
        }
        $editor.Clear(1)
    }
} finally {
    $editor.Quit()
    [void][System.Runtime.InteropServices.Marshal]::ReleaseComObject($editor)
}
Write-Output $dest
