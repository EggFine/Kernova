# PowerShell 7.4+, with .NET 8 versions of the three SDK assemblies in a
# trusted local directory. Only reads the files. Use desktop Word as well
# for checks that depend on pagination, fonts and other rendering details.
param(
    [Parameter(Mandatory)][string]$AssemblyPath,
    [Parameter(Mandatory)][string[]]$Files
)
$ErrorActionPreference = 'Stop'
foreach ($dll in 'System.IO.Packaging', 'DocumentFormat.OpenXml.Framework', 'DocumentFormat.OpenXml') {
    [void][Reflection.Assembly]::LoadFrom((Resolve-Path -LiteralPath (Join-Path $AssemblyPath "$dll.dll")).Path)
}
$validator = [DocumentFormat.OpenXml.Validation.OpenXmlValidator]::new([DocumentFormat.OpenXml.FileFormatVersions]::Office2019)
$bad = 0
foreach ($file in $Files) {
    $path = (Resolve-Path -LiteralPath $file).Path
    $package = switch ([IO.Path]::GetExtension($path)) {
        '.docx' { [DocumentFormat.OpenXml.Packaging.WordprocessingDocument]::Open($path, $false) }
        '.xlsx' { [DocumentFormat.OpenXml.Packaging.SpreadsheetDocument]::Open($path, $false) }
        '.pptx' { [DocumentFormat.OpenXml.Packaging.PresentationDocument]::Open($path, $false) }
        default { throw "Expected DOCX, XLSX or PPTX, got $path" }
    }
    try {
        $errors = @($validator.Validate($package))
        Write-Host "$([IO.Path]::GetFileName($path))  $($errors.Count) issue(s)"
        foreach ($item in $errors | Select-Object -First 20) {
            Write-Host "  $($item.Part.Uri)  $($item.Path.XPath)  $($item.Description)"
        }
        $bad += $errors.Count
    } finally { $package.Dispose() }
}
if ($bad) { throw "Open XML validation produced $bad issue(s)" }
