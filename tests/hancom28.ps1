# Run in Windows PowerShell with a licensed Hancom HWP desktop installation.
# Create a separate output and leave file-access prompts enabled.
$ErrorActionPreference = 'Stop'
$source = Join-Path $PSScriptRoot 'source28.hwpx'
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
    $styles = $header.SelectNodes("//*[local-name()='style' and starts-with(@engName,'RH28_')]")
    if ($styles.Count -ne 1) { throw 'The review style is missing or duplicated' }
    $style = $styles.Item(0)
    $propertyId = $style.GetAttribute('charPrIDRef')
    if (!$header.SelectSingleNode("//*[local-name()='charPr' and @id='$propertyId']")) {
        throw 'Review style has a missing character property reference'
    }
    if ($style.GetAttribute('engName') -notmatch '^RH28_[a-f0-9]{16}_[a-f0-9]{16}_[0-9]{14}$') {
        throw 'The review style identifier was changed'
    }
    Write-Output 'Review style and old character properties are present. Check reviewer decisions in RenkuHWP.'
} finally { $archive.Dispose() }
