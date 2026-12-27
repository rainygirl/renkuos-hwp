# Run in Windows PowerShell with a licensed Hancom HWP desktop installation.
# Create a separate output and leave file-access prompts enabled.
$ErrorActionPreference = 'Stop'
$source = Join-Path $PSScriptRoot 'source27.hwpx'
$destination = Join-Path $PSScriptRoot ("hancom-{0}.hwpx" -f [guid]::NewGuid())
$editor = New-Object -ComObject HWPFrame.HwpObject
try {
    if (!$editor.Open($source, 'HWPX', '')) { throw 'Hancom Open failed' }
    if (!$editor.SaveAs($destination, 'HWPX', '')) { throw 'Hancom SaveAs failed' }
} finally {
    $editor.Quit()
    [void][System.Runtime.InteropServices.Marshal]::ReleaseComObject($editor)
}
Write-Output $destination
Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [System.IO.Compression.ZipFile]::OpenRead($destination)
function Read-PackageXml([string]$name) {
    $stream = $archive.GetEntry($name).Open()
    try {
        $xml = New-Object System.Xml.XmlDocument
        $xml.XmlResolver = $null
        $xml.Load($stream)
        return $xml
    } finally { $stream.Dispose() }
}
try {
    $header = Read-PackageXml 'Contents/header.xml'
    $section = Read-PackageXml 'Contents/section0.xml'
    $package = Read-PackageXml 'Contents/content.hpf'
    $authors = @{}
    foreach ($author in $header.SelectNodes("//*[local-name()='trackChangeAuthor']")) {
        $authors[$author.GetAttribute('id')] = $author.GetAttribute('name')
    }
    $changes = @{}
    foreach ($record in $header.SelectNodes("//*[local-name()='trackChange' and @type='CharShape']")) {
        $changes[$record.GetAttribute('id')] = $authors[$record.GetAttribute('authorID')]
    }
    if ($changes.Count -ne 3) { throw 'Expected three format revisions' }
    $runs = $section.SelectNodes("//*[local-name()='run' and @charTcId]")
    $writers = foreach ($run in $runs) {
        $name = $changes[$run.GetAttribute('charTcId')]
        if (!$name) { throw 'Missing author or change reference' }
        $name
    }
    if (($writers | Sort-Object -Unique | Measure-Object).Count -ne 2) { throw 'Expected two reviewers' }
    Write-Output 'Native references resolve to two reviewers.'
    if (!$archive.GetEntry('META-INF/renku-format-history.json') -and
        !$package.SelectSingleNode("//*[@name='RenkuHWP.FormatHistory.v2']")) {
        Write-Warning 'No portable v2 links. Check local recovery in RenkuHWP.'
    }
} finally { $archive.Dispose() }
