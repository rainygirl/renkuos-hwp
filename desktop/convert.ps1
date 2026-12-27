# Windows PowerShell, licensed Hancom desktop and Python 3.
# Use a new directory for every run. Respect Hancom's access prompts.
$ErrorActionPreference = 'Stop'
$output = Join-Path $PSScriptRoot ('capture-' + [guid]::NewGuid())
New-Item -ItemType Directory -Path $output | Out-Null
$hwp = New-Object -ComObject HWPFrame.HwpObject
try {
    $version = [string]$hwp.Version
    if ($version -notmatch '^13[.,]') { throw "Expected Hanword 2024 (13.x), got $version" }
    [IO.File]::WriteAllText((Join-Path $output 'version.txt'),$version)
    $files = @(Get-ChildItem (Join-Path $PSScriptRoot 'probes') -Filter '*.hwp')
    if ($files.Count -ne 17) { throw 'Expected seventeen Hangul 97 documents.' }
    foreach ($inputFile in $files) {
        $save = Join-Path $output ($inputFile.BaseName + '.hwpx')
        if (!$hwp.Open($inputFile.FullName, '', '')) { throw "Open failed $inputFile" }
        if (!$hwp.SaveAs($save, 'HWPX', '')) { throw "Save failed $inputFile" }
        Write-Output $save
    }
} finally {
    $hwp.Quit()
    [void][System.Runtime.InteropServices.Marshal]::ReleaseComObject($hwp)
}
$order = Join-Path $PSScriptRoot 'areas.tsv'
if (Test-Path $order) { Copy-Item $order $output }
$dest = Join-Path $output 'Hanword2024.rhc'
python (Join-Path $PSScriptRoot 'hnc.py') $output $dest
if ($LASTEXITCODE) { throw 'No usable profile generated.' }
