param(
    [string]$Executable = (Join-Path $PSScriptRoot '../target/release/musbry.exe'),
    [string]$Artifacts = (Join-Path $env:LOCALAPPDATA ('MUSBRY/qa/branding-' + [Guid]::NewGuid()))
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'studio-ui.ps1')
$exe = (Resolve-Path -LiteralPath $Executable).Path
$dir = (New-Item -ItemType Directory -Path $Artifacts).FullName
$local = (New-Item -ItemType Directory -Path (Join-Path $dir 'LocalAppData')).FullName
$env:LOCALAPPDATA = $local
$env:MUSBRY_PREFERENCES_DIR = $null
$env:OPENLAB_PREFERENCES_DIR = $null
$root = Join-Path $dir 'Brand Test.musbry'
$manifest = Join-Path $root 'Project.musbry'

$metadata = [Diagnostics.FileVersionInfo]::GetVersionInfo($exe)
if ($metadata.ProductName -ne 'MUSBRY' -or $metadata.OriginalFilename -ne 'musbry.exe') {
    throw 'The Windows executable is missing the MUSBRY identity'
}

$script:app = Start-Process -FilePath $exe -PassThru
try {
    Press 'New project'
    Choose-File 'Create a MUSBRY project' $root
    $null = Wait-Node -Window MUSBRY -Name 'Project created'
    if (!(Test-Path -LiteralPath $manifest)) { throw 'MUSBRY did not create a .musbry manifest' }
} finally {
    Stop-App
}

$legacyRoot = Join-Path $dir 'Legacy Session.openlab'
$legacy = Join-Path $legacyRoot 'Project.openlab'
# A fresh profile lets the next launch exercise the legacy read path.
$env:LOCALAPPDATA = (New-Item -ItemType Directory -Path (Join-Path $dir 'LegacyLocalAppData')).FullName
$legacySettings = Join-Path $env:LOCALAPPDATA 'OpenLab'
$settings = Join-Path $env:LOCALAPPDATA 'MUSBRY'
$null = New-Item -ItemType Directory -Path (Join-Path $legacyRoot 'Media'), (Join-Path $legacyRoot 'Recovery'), $legacySettings
Copy-Item -LiteralPath $manifest -Destination $legacy
Set-Content -LiteralPath (Join-Path $legacySettings 'recent-projects.json') -Value (ConvertTo-Json -InputObject @($legacy)) -Encoding ASCII
Set-Content -LiteralPath (Join-Path $legacySettings 'studio-theme.txt') -Value 'Logistical' -Encoding ASCII -NoNewline
$script:app = Start-Process -FilePath $exe -PassThru
try {
    Press 'Legacy Session'
    $null = Wait-Node -Window MUSBRY -Name 'Project opened'
    Press 'Add track'
    Press 'Audio track'
    $null = Wait-Node -Window MUSBRY -Name 'Track added'
    Press 'Save'
    $null = Wait-Node -Window MUSBRY -Name 'Project saved'
    $oldDoc = Get-Content -LiteralPath $legacy -Raw | ConvertFrom-Json
    if ($oldDoc.tracks.Count -ne 1 -or
        !(Test-Path -LiteralPath (Join-Path $legacyRoot 'Recovery/Autosave.openlab')) -or
        (Test-Path -LiteralPath (Join-Path $legacyRoot 'Project.musbry'))) {
        throw 'MUSBRY did not save and back up the existing legacy project in place'
    }
    $recent = Get-Content -LiteralPath (Join-Path $settings 'recent-projects.json') -Raw | ConvertFrom-Json
    if (!($recent -like '*Legacy Session.openlab*Project.openlab')) {
        throw 'The MUSBRY recent list lost the legacy project'
    }
    Press 'Theme'
    Press 'ProLab'
    $null = Wait-Node -Window MUSBRY -Name 'ProLab theme applied'
    if ((Get-Content -LiteralPath (Join-Path $settings 'studio-theme.txt') -Raw) -ne 'ProLab' -or
        (Get-Content -LiteralPath (Join-Path $env:LOCALAPPDATA 'OpenLab/studio-theme.txt') -Raw) -ne 'Logistical') {
        throw 'MUSBRY did not isolate its preference writes from OpenLab'
    }
} finally {
    Stop-App
}

"MUSBRY branding and project compatibility passed. Artifacts are in $dir"
