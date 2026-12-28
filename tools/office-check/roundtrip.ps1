# Run locally in Windows PowerShell 7 with desktop Word installed.
# Example: ./roundtrip.ps1 ./Kernova.exe ./sample.doc -Cycles 5
param(
    [Parameter(Mandatory)][string]$Kernova,
    [Parameter(Mandatory)][string]$Report,
    [ValidateRange(1, 20)][int]$Cycles = 3
)
$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath $Kernova).Path
$original = (Resolve-Path -LiteralPath $Report).Path
if ([IO.Path]::GetExtension($original) -notin '.doc','.docx') { throw 'Supply a Word file' }
$work = New-Item -ItemType Directory (Join-Path $env:TEMP ("Kernova-" + [guid]::NewGuid()))
Write-Host "Comparison PDFs and metrics remain in $work"
function Convert-Report($from, $to, $mode = 'convert') {
    $proc = Start-Process $exe -ArgumentList ('{0} "{1}" "{2}"' -f $mode,$from,$to) -Wait -PassThru
    if ($proc.ExitCode -or !(Test-Path -LiteralPath $to)) { throw "Conversion failed for $to" }
}
function Measure-Report($path, $label) {
    Convert-Report $path "$work\$label-kernova.pdf" 'export-pdf'
    $doc = $word.Documents.Open($path, $false, $true, $false)
    try {
        $doc.Repaginate()
        $doc.ExportAsFixedFormat("$work\$label-word.pdf", 17)
        [pscustomobject]@{
            Pass = $label
            Pages = $doc.ComputeStatistics(2)
            Characters = $doc.ComputeStatistics(3)
            Sections = $doc.Sections.Count
            Columns = $doc.Sections.Item(1).PageSetup.TextColumns.Count
            Tables = $doc.Tables.Count
            Pictures = $doc.InlineShapes.Count + $doc.Shapes.Count
            Width = $doc.Sections.Item(1).PageSetup.PageWidth
            Height = $doc.Sections.Item(1).PageSetup.PageHeight
        }
    } finally { $doc.Close(0) }
}
$word = New-Object -ComObject Word.Application
try {
    $word.Visible = $false
    $word.DisplayAlerts = 0
    $word.AutomationSecurity = 3
    $previousLinks = $word.Options.UpdateLinksAtOpen
    $word.Options.UpdateLinksAtOpen = $false
    $baseline = Measure-Report $original 'original'
    $metrics = @($baseline)
    foreach ($extension in 'docx','doc') {
        $path = $original
        for ($i = 1; $i -le $Cycles; ++$i) {
            $name = "$extension-$i"
            Convert-Report $path "$work\$name.knd"
            $path = "$work\$name.$extension"
            Convert-Report "$work\$name.knd" $path
            $metrics += Measure-Report $path $name
        }
    }
    $metrics | Export-Csv "$work\metrics.csv" -NoTypeInformation
    $metrics | Format-Table
    $diff = $metrics | Where-Object {
        $_.Pages -ne $baseline.Pages -or $_.Columns -ne $baseline.Columns -or
        $_.Pictures -ne $baseline.Pictures -or $_.Tables -ne $baseline.Tables -or
        $_.Sections -ne $baseline.Sections -or $_.Characters -ne $baseline.Characters -or
        [Math]::Abs($_.Width - $baseline.Width) -gt 0.1 -or
        [Math]::Abs($_.Height - $baseline.Height) -gt 0.1
    }
    if ($diff) { throw 'Word layout metrics changed. Compare the PDFs.' }
} finally {
    try {
        if ($null -ne $previousLinks) { $word.Options.UpdateLinksAtOpen = $previousLinks }
    } finally {
        $word.Quit(0)
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($word)
    }
}
