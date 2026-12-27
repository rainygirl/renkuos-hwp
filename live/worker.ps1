param([Parameter(Mandatory=$true)][string]$Base)
# Run under Windows PowerShell in the signed-in desktop session.
$ErrorActionPreference='Stop'
$client=New-Object Net.WebClient
$client.Proxy=$null
$client.Encoding=[Text.Encoding]::UTF8
$work=Join-Path $env:TEMP ('RenkuLive-'+[guid]::NewGuid())
[void](New-Item -ItemType Directory $work)
$doc=$null
try {
    $doc=New-Object -ComObject HWPFrame.HwpObject
    $doc.XHwpWindows.Item(0).Visible=$true
    [void]$client.UploadString($Base+'version',[string]$doc.Version)
    $faces=@('한양견고딕','한양견명조','한양중고딕')
    while($true){
        $job=$client.DownloadString($Base+'next')
        if(!$job){continue}
        if($job -eq 'stop'){break}
        if($job -cnotmatch '^([a-f0-9]{16}) ([012]) ((?:[a-f0-9]{4}){1,128})$'){throw 'Invalid job'}
        $id=$Matches[1]
        $face=$faces[[int]$Matches[2]]
        $codes=$Matches[3]
        $text=''
        for($i=0;$i -lt $codes.Length;$i+=4){
            $n=[Convert]::ToInt32($codes.Substring($i,4),16)
            if($n -lt 44032 -or $n -gt 55203){throw 'Invalid code'}
            $text+=[char]$n
        }
        $pdf=Join-Path $work ($id+'.pdf')
        try {
            $shape=$doc.HParameterSet.HCharShape
            $doc.HAction.GetDefault('CharShape',$shape.HSet)
            $shape.FontTypeHangul=2
            $shape.FaceNameHangul=$face
            $shape.Height=1400
            if(!$doc.HAction.Execute('CharShape',$shape.HSet)){throw 'CharShape'}
            $insert=$doc.HParameterSet.HInsertText
            $doc.HAction.GetDefault('InsertText',$insert.HSet)
            $insert.Text=$text
            if(!$doc.HAction.Execute('InsertText',$insert.HSet)){throw 'InsertText'}
            if(!$doc.SaveAs($pdf,'PDF','')){throw 'PDF'}
            [void]$client.UploadData($Base+$id,[IO.File]::ReadAllBytes($pdf))
        } catch {
            Write-Warning $_.Exception.Message
            [void]$client.UploadString($Base+$id,'error')
        } finally {
            [void]$doc.Clear(1)
            if(Test-Path -LiteralPath $pdf){Remove-Item -LiteralPath $pdf}
        }
    }
} finally {
    if($doc){$doc.Quit()}
    $client.Dispose()
    if(!(Get-ChildItem -Force $work)){Remove-Item -LiteralPath $work}
}
