param(
    [string]$ReleaseDirectory = (Join-Path $PSScriptRoot '../target/release'),
    [string]$Destination = (Join-Path $PSScriptRoot '../target/MUSBRY-Windows-x64-preview.zip'),
    [ValidatePattern('^[0-9a-f]{40}$')]
    [string]$SourceCommit
)
$ErrorActionPreference = 'Stop'
$zip = [IO.Path]::GetFullPath($Destination)
if (Test-Path -LiteralPath $zip) { throw "Choose a new archive name. Already exists: $zip" }
$stage = Join-Path ([IO.Path]::GetTempPath()) ('musbry-preview-' + [Guid]::NewGuid())
$stage = (New-Item -ItemType Directory -Path $stage).FullName
try {
    foreach ($name in @('musbry.exe','musbry-audio-check.exe','musbry-plugin-probe.exe')) {
        Copy-Item -LiteralPath (Join-Path $ReleaseDirectory $name) -Destination $stage
    }
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../README.md') -Destination $stage
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../LICENSE') -Destination $stage
    if ($SourceCommit) {
        @(
            'MUSBRY corresponding source'
            "https://github.com/zerfystudios/MUSBRY/tree/$SourceCommit"
            "https://github.com/zerfystudios/MUSBRY/archive/$SourceCommit.zip"
        ) | Set-Content -LiteralPath (Join-Path $stage 'SOURCE.txt') -Encoding ASCII
    }
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../docs/preview-notes.txt') -Destination $stage
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../docs') -Destination $stage -Recurse
    $brand = New-Item -ItemType Directory -Path (Join-Path $stage 'assets/brand') -Force
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../assets/brand/musbry-256.png') -Destination $brand.FullName
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../Cargo.lock') -Destination $stage
    Push-Location (Join-Path $PSScriptRoot '..')
    try {
        $graph = cargo metadata --offline --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
        if ($LASTEXITCODE -ne 0) { throw 'Could not resolve locked dependency graph' }
    } finally { Pop-Location }
    $licenses = New-Item -ItemType Directory -Path (Join-Path $stage 'third-party')
    $index = foreach ($pkg in $graph.packages | Where-Object { $_.source -or $_.name -eq 'cpal' } | Sort-Object name,version) {
        $key = "$($pkg.name)-$($pkg.version)"
        $files = @(Get-ChildItem -LiteralPath (Split-Path -Parent $pkg.manifest_path) -File | Where-Object { $_.Name -match '^(LICEN[SC]E|COPYING|NOTICE)([.-]|$)' })
        if ($files.Count) {
            $dest = New-Item -ItemType Directory -Path (Join-Path $licenses.FullName $key)
            foreach ($file in $files) { Copy-Item -LiteralPath $file.FullName -Destination $dest.FullName }
        }
        [PSCustomObject]@{name=$pkg.name;version=$pkg.version;license=$pkg.license;repository=$pkg.repository;notice_files=@($files.Name | Where-Object {$_})}
    }
    $index | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $licenses.FullName 'inventory.json') -Encoding UTF8
    $checks = Get-ChildItem -LiteralPath $stage -File -Filter '*.exe' | Sort-Object Name | ForEach-Object {
        "$((Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash)  $($_.Name)"
    }
    $checks | Set-Content -LiteralPath (Join-Path $stage 'SHA256SUMS.txt') -Encoding Ascii
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::CreateFromDirectory($stage,$zip)
    Get-FileHash -LiteralPath $zip -Algorithm SHA256
} finally {
    $resolved = [IO.Path]::GetFullPath($stage)
    if ((Split-Path $resolved -Parent) -eq ([IO.Path]::GetTempPath()).TrimEnd('\') -and (Split-Path $resolved -Leaf) -match '^musbry-preview-[0-9a-f-]{36}$') {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
