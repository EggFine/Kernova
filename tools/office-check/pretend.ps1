# Runs colors.ps1 with an Office that says what Kernova says, but for one
# colour in each program.
param([string]$Folder)
$ErrorActionPreference = 'Stop'
$errors = $null
[void][System.Management.Automation.Language.Parser]::ParseFile("$PSScriptRoot\colors.ps1", [ref]$null, [ref]$errors)
if ($errors) { $errors; exit 1 }
$Global:said = Get-Content "$Folder\colors.json" -Raw | ConvertFrom-Json
function Global:Number($hex) { [Convert]::ToInt32($hex.Substring(4, 2) + $hex.Substring(2, 2) + $hex.Substring(0, 2), 16) }
function Global:Item($list) { $o = [pscustomobject]@{ List = $list }; $o | Add-Member ScriptMethod Item { param($i, $j) $this.List[$i - 1] } -PassThru }
function Global:New-Object {
    param([string]$ComObject, [Parameter(Position = 0)][string]$TypeName, [Parameter(Position = 1)]$Of)
    if ($TypeName) { return Microsoft.PowerShell.Utility\New-Object $TypeName $Of }
    $app = [pscustomobject]@{ DisplayAlerts = $true; Presentations = $null; Workbooks = $null; Documents = $null }
    $app | Add-Member ScriptMethod Quit { Write-Host "quit" }
    $open = [pscustomobject]@{}
    if ($ComObject -like 'PowerPoint*') {
        $shapes = foreach ($c in $Global:said.pptx) { [pscustomobject]@{ Fill = @{ ForeColor = @{ RGB = Number $c.kernova } } } }
        $slide = [pscustomobject]@{ Shapes = $shapes }
        $slide | Add-Member ScriptMethod Export { param($path, $kind, $w, $h)
            Add-Type -AssemblyName System.Drawing
            $b = [System.Drawing.Bitmap]::new($w, $h); $g = [System.Drawing.Graphics]::FromImage($b)
            for ($i = 0; $i -lt $Global:said.pptx.Count; $i++) {
                $brush = [System.Drawing.SolidBrush]::new([System.Drawing.ColorTranslator]::FromHtml('#' + $Global:said.pptx[$i].kernova))
                $g.FillRectangle($brush, [single](38.4 * ($i % 20 + 1)), [single](38.4 * ([Math]::Floor($i / 20) + 1)), [single]38.4, [single]38.4) }
            $g.Dispose(); $b.Save($path); $b.Dispose() }
        $deck = [pscustomobject]@{ Slides = Item @($slide) }
        $deck | Add-Member ScriptMethod Close { }
        $Global:deck = $deck
        $open | Add-Member ScriptMethod Open { param($path, $a, $b, $c) $Global:deck }
        $app.Presentations = $open
    } elseif ($ComObject -like 'Excel*') {
        $cells = foreach ($c in $Global:said.xlsx) { [pscustomobject]@{ Interior = @{ Color = [double](Number $c.kernova) } } }
        $cells[5].Interior.Color = [double]0
        $Global:book = [pscustomobject]@{ Worksheets = Item @([pscustomobject]@{ Cells = Item $cells }) }
        $Global:book | Add-Member ScriptMethod Close { param($save) }
        $open | Add-Member ScriptMethod Open { param($path, $a, $b) $Global:book }
        $app.Workbooks = $open
    } else {
        $words = foreach ($c in $Global:said.docx) { [pscustomobject]@{ Range = @{ Font = @{ TextColor = @{ RGB = Number $c.kernova } } } } }
        $Global:doc = [pscustomobject]@{ Paragraphs = Item $words }
        $Global:doc | Add-Member ScriptMethod Close { param($save) }
        $Global:doc | Add-Member ScriptMethod SaveAs2 { param($path, $kind) Write-Host "saved $($path.Value) as $($kind.Value)" }
        $open | Add-Member ScriptMethod Open { param($path, $a, $b) $Global:doc }
        $app.Documents = $open
    }
    $app
}
& "$PSScriptRoot\colors.ps1" $Folder
$written = Get-Content "$Folder\office-colors.json" -Raw | ConvertFrom-Json
"$($written.PowerPoint.Count) $($written.'PowerPoint draws'.Count) $($written.Excel.Count) $($written.Word.Count)"
$written.Excel[5]
