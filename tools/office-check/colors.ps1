<#
Has the real PowerPoint, Excel and Word open the files of

    cargo run -p kernova-format --example theme_colors FOLDER

and writes what colours they show, next to what Kernova makes of the same
theme colours, to FOLDER\office-colors.json:

    powershell -ExecutionPolicy Bypass -File colors.ps1 FOLDER

Every program runs hidden, in an instance of its own that is closed at the
end. PowerPoint has only one instance for all windows, so it must not be
running.
#>
param([Parameter(Mandatory = $true)][string]$Folder)

$ErrorActionPreference = 'Stop'
$Folder = (Resolve-Path $Folder).Path
$kernova = Get-Content (Join-Path $Folder 'colors.json') -Raw -Encoding UTF8 | ConvertFrom-Json

# Office gives colours as numbers with red in the lowest byte.
function ToHex([int]$color) {
    '{0:X2}{1:X2}{2:X2}' -f ($color -band 255), (($color -shr 8) -band 255), (($color -shr 16) -band 255)
}

function Channels([string]$hex) {
    0, 2, 4 | ForEach-Object { [Convert]::ToInt32($hex.Substring($_, 2), 16) }
}

# How far apart the furthest of red, green and blue are.
function Distance([string]$one, [string]$two) {
    $a = Channels $one
    $b = Channels $two
    (0..2 | ForEach-Object { [Math]::Abs($a[$_] - $b[$_]) } | Measure-Object -Maximum).Maximum
}

function Compare-Colors($expected, $said) {
    if ($expected.Count -ne $said.Count) {
        throw "$($expected.Count) colours were written, $($said.Count) read"
    }
    for ($i = 0; $i -lt $expected.Count; $i++) {
        [pscustomobject]@{
            file     = $expected[$i].file
            kernova  = $expected[$i].kernova
            office   = $said[$i]
            distance = Distance $expected[$i].kernova $said[$i]
        }
    }
}

# A colour that is wrong on purpose has to be found, or nothing below counts.
$wrong = @([pscustomobject]@{ file = 'control'; kernova = '4472C4' })
if ((Compare-Colors $wrong @('4472EC')).distance -ne 40) {
    throw 'the comparison does not find a wrong colour'
}

$result = [ordered]@{}

function Add-Result([string]$name, $expected, $said) {
    $rows = @(Compare-Colors $expected $said)
    $result[$name] = $rows
    $worst = $rows | Sort-Object distance -Descending | Select-Object -First 1
    $far = @($rows | Where-Object { $_.distance -gt 3 }).Count
    "{0}: {1} colours, {2} further off than 3, the worst by {3}: {4} is {5}, Kernova has {6}" -f `
        $name, $rows.Count, $far, $worst.distance, $worst.file, $worst.office, $worst.kernova
}

if (Get-Process POWERPNT -ErrorAction SilentlyContinue) {
    throw 'PowerPoint is running. Save your work, close it and start this again.'
}
$powerPoint = New-Object -ComObject PowerPoint.Application
try {
    # Read only, with its name, without a window.
    $deck = $powerPoint.Presentations.Open((Join-Path $Folder 'colors.pptx'), -1, 0, 0)
    $slide = $deck.Slides.Item(1)
    $said = @(foreach ($shape in $slide.Shapes) { ToHex $shape.Fill.ForeColor.RGB })
    Add-Result 'PowerPoint' $kernova.pptx $said

    # What it draws, which is what counts if the two differ.
    $picture = Join-Path $Folder 'office-colors.png'
    $slide.Export($picture, 'PNG', 1280, 720)
    $deck.Close()
    Add-Type -AssemblyName System.Drawing
    $bitmap = New-Object System.Drawing.Bitmap $picture
    try {
        $said = @(for ($i = 0; $i -lt $kernova.pptx.Count; $i++) {
            $x = [int](38.4 * (($i % 20) + 1.5))
            $y = [int](38.4 * ([Math]::Floor($i / 20) + 1.5))
            $pixel = $bitmap.GetPixel($x, $y)
            '{0:X2}{1:X2}{2:X2}' -f $pixel.R, $pixel.G, $pixel.B
        })
    }
    finally { $bitmap.Dispose() }
    Add-Result 'PowerPoint draws' $kernova.pptx $said
}
finally { $powerPoint.Quit() }

$excel = New-Object -ComObject Excel.Application
try {
    $excel.DisplayAlerts = $false
    # Without following links, read only.
    $book = $excel.Workbooks.Open((Join-Path $Folder 'colors.xlsx'), 0, $true)
    $sheet = $book.Worksheets.Item(1)
    $said = @(for ($i = 1; $i -le $kernova.xlsx.Count; $i++) {
        ToHex ([int]$sheet.Cells.Item($i, 1).Interior.Color)
    })
    $book.Close($false)
    Add-Result 'Excel' $kernova.xlsx $said
}
finally { $excel.Quit() }

$word = New-Object -ComObject Word.Application
try {
    $word.DisplayAlerts = 0
    # Without asking about its format, read only.
    $document = $word.Documents.Open((Join-Path $Folder 'colors.docx'), $false, $true)
    $said = @(for ($i = 1; $i -le $kernova.docx.Count; $i++) {
        ToHex $document.Paragraphs.Item($i).Range.Font.TextColor.RGB
    })
    # As a web page, which has the colours as Word shows them.
    $web = Join-Path $Folder 'office-colors.htm'
    $document.SaveAs2([ref][string]$web, [ref]10)
    $document.Close(0)
    Add-Result 'Word' $kernova.docx $said
}
finally { $word.Quit(0) }

$result | ConvertTo-Json -Depth 4 | Set-Content (Join-Path $Folder 'office-colors.json') -Encoding UTF8
