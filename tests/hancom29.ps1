# Run in Windows PowerShell with a licensed Hancom HWP desktop installation.
# Create a separate output and leave file-access prompts enabled.
$ErrorActionPreference = 'Stop'
$source = Join-Path $PSScriptRoot 'source29.hwpx'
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
    if ($header.SelectSingleNode("//*[local-name()='style' and starts-with(@engName,'RH28_')]")) {
        throw 'Unexpected review style'
    }
    $meta = $package.SelectSingleNode("//*[@name='RenkuHWP.FormatHistory.v3']")
    $resource = $null
    if ($archive.GetEntry('META-INF/container.rdf')) {
        $rdf = Read-PackageXml 'META-INF/container.rdf'
        $resource = $rdf.SelectSingleNode("//*[local-name()='Description' and *[local-name()='type' and @*[local-name()='resource']='urn:renkuhwp:FormatHistory:v3']]/@*[local-name()='about']")
    }
    if (!$meta -and !$resource) { throw 'Hancom did not retain either v3 record' }
    if ($resource) {
        $blob = ($resource.Value -split ',',2)[1]
        if ($meta -and $meta.InnerText -ne $blob) { throw 'Conflicting metadata' }
    } else { $blob = $meta.InnerText }
    if ([Convert]::FromBase64String($blob).Length -eq 0) { throw 'Empty record' }
    Write-Output 'No review styles. A v3 record survived. Check both reviewer decisions in RenkuHWP.'
} finally { $archive.Dispose() }
