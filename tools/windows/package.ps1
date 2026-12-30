# Run only on a disposable GitHub Windows runner, with no existing install.
param([Parameter(Mandatory)][string]$Name, [Parameter(Mandatory)][string]$Version)
$ErrorActionPreference = 'Stop'
$makensis = Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe'
if (!(Test-Path $makensis)) {
    choco install nsis -y --no-progress
    if ($LASTEXITCODE) { throw 'Cannot install NSIS' }
}
$source = (Resolve-Path "dist/$Name").Path
$cleanup = Join-Path $env:RUNNER_TEMP 'kernova-cleanup.nsh'
Get-ChildItem "$source/licenses" -Filter '*.txt' | ForEach-Object {
    'Delete "$INSTDIR\licenses\' + $_.Name + '"'
} | Set-Content $cleanup -Encoding utf8BOM
function Build-Setup($output, $label) {
    & $makensis /V2 /INPUTCHARSET UTF8 "/DSOURCE=$source" "/DOUTPUT=$output" "/DVERSION=$label" "/DCLEANUP=$cleanup" "$PSScriptRoot\setup.nsi"
    if ($LASTEXITCODE) { throw "NSIS failed for $label" }
}
function Run-Setup($path) {
    $process = Start-Process $path -ArgumentList '/S' -PassThru -Wait
    if ($process.ExitCode) { throw "Failure in $path" }
}
$final = Join-Path (Resolve-Path dist) "$Name-setup.exe"
Build-Setup $final $Version
if ($env:GITHUB_ACTIONS -ne 'true') { return }
$install = Join-Path $env:LOCALAPPDATA 'Programs\Kernova'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Kernova'
if ((Test-Path $key) -or (Test-Path $install)) { throw 'Expected a clean runner' }
$extensions = @(
    'knd','kns','knp','doc','docx','xlsx','pptx','md','markdown','txt','log','json','jsonc','jsonl','ndjson',
    'yaml','yml','toml','ini','env','editorconfig','properties','xml','html','svg','css','sql','sh','ps1',
    'rs','py','js','ts','csv','tsv'
)
$before = @{}
foreach ($ext in $extensions) {
    $before[$ext] = (Get-Item "HKCU:\Software\Classes\.$ext" -ErrorAction Ignore)?.GetValue('')
}
$old = Join-Path $env:RUNNER_TEMP 'kernova-previous.exe'
Build-Setup $old '0.0.0'
Run-Setup $old
if ((Get-ItemProperty $key).DisplayVersion -ne '0.0.0') { throw 'First install' }
Set-Content "$install\keep.txt" 'user data'
Run-Setup $final
if ((Get-ItemProperty $key).DisplayVersion -ne $Version) { throw 'Upgrade' }
if ((Get-FileHash "$install\Kernova.exe").Hash -ne (Get-FileHash "$source\Kernova.exe").Hash) { throw 'Payload' }
foreach ($ext in $extensions) {
    if ($before[$ext] -ne (Get-Item "HKCU:\Software\Classes\.$ext" -ErrorAction Ignore)?.GetValue('')) { throw "Changed default for $ext" }
    $command = (Get-Item "HKCU:\Software\Classes\Kernova.$ext\shell\open\command").GetValue('')
    if ($command -ne ('"' + $install + '\Kernova.exe" "%1"')) { throw "Unexpected command $command" }
    if ((Get-Item "HKCU:\Software\Classes\.$ext\OpenWithProgids").GetValueNames() -notcontains "Kernova.$ext") { throw "Missing $ext" }
}
Run-Setup "$install\Uninstall.exe"
if ((Test-Path $key) -or (Test-Path "$install\Kernova.exe") -or (Test-Path 'HKCU:\Software\Classes\Kernova.docx')) { throw 'Uninstall' }
if ((Get-Content "$install\keep.txt") -ne 'user data') { throw 'Lost file' }
foreach ($ext in $extensions) {
    if (Test-Path "HKCU:\Software\Classes\Kernova.$ext") { throw "Left association for $ext" }
    if ($before[$ext] -ne (Get-Item "HKCU:\Software\Classes\.$ext" -ErrorAction Ignore)?.GetValue('')) { throw "Changed default for $ext" }
}
