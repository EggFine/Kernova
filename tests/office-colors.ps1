# Test the report, including the sampled slide pixels, on a Windows runner
# without Office. The theme_colors example supplies fresh files in a temp dir.
param([Parameter(Mandatory)][string]$Folder)
$ErrorActionPreference = 'Stop'
$cases = Get-Content "$Folder/colors.json" -Raw -Encoding UTF8 | ConvertFrom-Json
Add-Type -AssemblyName System.Drawing

function Office-Rgb($hex) {
    [Convert]::ToInt32($hex.Substring(4, 2) + $hex.Substring(2, 2) + $hex.Substring(0, 2), 16)
}

function Collection($items) {
    $list = [pscustomobject]@{ Items = $items }
    $list | Add-Member ScriptMethod Item { param($index) $this.Items[$index - 1] }
    $list
}

# Shadow COM activation only in this test and its child script. Real bitmap
# construction still goes through PowerShell.
function New-Object {
    param([Parameter(Position=0)]$TypeName, [Parameter(Position=1)]$ArgumentList, [string]$ComObject)
    if (!$ComObject) {
        return Microsoft.PowerShell.Utility\New-Object -TypeName $TypeName -ArgumentList $ArgumentList
    }
    $app = [pscustomobject]@{ DisplayAlerts = $true }
    $app | Add-Member ScriptMethod Quit {}
    $file = [pscustomobject]@{}
    $file | Add-Member ScriptMethod Close {}
    $files = [pscustomobject]@{ File = $file }
    $files | Add-Member ScriptMethod Open {
        param($path)
        if (!(Test-Path -LiteralPath $path)) { throw "Missing example: $path" }
        $this.File
    }
    switch ($ComObject) {
        'PowerPoint.Application' {
            $shapes = foreach ($color in $cases.pptx) {
                [pscustomobject]@{ Fill = @{ ForeColor = @{ RGB = Office-Rgb $color.kernova } } }
            }
            $slide = [pscustomobject]@{ Shapes = $shapes; Colors = $cases.pptx }
            $slide | Add-Member ScriptMethod Export {
                param($path, $format, $width, $height)
                $image = [System.Drawing.Bitmap]::new($width, $height)
                try {
                    for ($i = 0; $i -lt $this.Colors.Count; $i++) {
                        # Centres of 0.4-inch squares at 96 dpi, with a one-cell inset.
                        $x = [int](38.4 * (($i % 20) + 1.5))
                        $y = [int](38.4 * ([Math]::Floor($i / 20) + 1.5))
                        $image.SetPixel($x, $y, [System.Drawing.ColorTranslator]::FromHtml('#' + $this.Colors[$i].kernova))
                    }
                    $image.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
                }
                finally { $image.Dispose() }
            }
            $file | Add-Member NoteProperty Slides (Collection @($slide))
            $app | Add-Member NoteProperty Presentations $files
        }
        'Excel.Application' {
            $cells = foreach ($color in $cases.xlsx) {
                [pscustomobject]@{ Interior = @{ Color = [double](Office-Rgb $color.kernova) } }
            }
            # Introduce exactly one mismatch, regardless of the palette.
            $cells[5].Interior.Color = [double]([int]$cells[5].Interior.Color -bxor 255)
            $sheet = [pscustomobject]@{ Cells = Collection $cells }
            $file | Add-Member NoteProperty Worksheets (Collection @($sheet))
            $app | Add-Member NoteProperty Workbooks $files
        }
        'Word.Application' {
            $words = foreach ($color in $cases.docx) {
                [pscustomobject]@{ Range = @{ Font = @{ TextColor = @{ RGB = Office-Rgb $color.kernova } } } }
            }
            $file | Add-Member NoteProperty Paragraphs (Collection $words)
            $file | Add-Member ScriptMethod SaveAs2 {}
            $app | Add-Member NoteProperty Documents $files
        }
        default { throw "Unexpected Office application: $ComObject" }
    }
    $app
}

& "$PSScriptRoot/../tools/office-check/colors.ps1" $Folder
$report = Get-Content "$Folder/office-colors.json" -Raw -Encoding UTF8 | ConvertFrom-Json
$expected = @{ PowerPoint = 'pptx'; 'PowerPoint draws' = 'pptx'; Excel = 'xlsx'; Word = 'docx' }
foreach ($key in $expected.Keys) {
    $rows = $report.$key
    $type = $expected[$key]
    if (!$rows.Count -or $rows.Count -ne $cases.$type.Count) { throw "Incomplete $key report" }
    for ($i = 0; $i -lt $rows.Count; $i++) {
        $changed = $key -eq 'Excel' -and $i -eq 5
        if (($rows[$i].distance -gt 0) -ne $changed) { throw "Unexpected $key result at $i" }
    }
}
