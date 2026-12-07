param(
    [string]$Executable = (Join-Path $PSScriptRoot '../target/release/openlab.exe'),
    [string]$Artifacts = (Join-Path $env:LOCALAPPDATA ('OpenLab/qa/drums-' + [Guid]::NewGuid())),
    [switch]$Screenshot
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'studio-ui.ps1')
$exe = (Resolve-Path -LiteralPath $Executable).Path
$dir = (New-Item -ItemType Directory -Path $Artifacts).FullName
$env:OPENLAB_PREFERENCES_DIR = Join-Path $dir 'Preferences'
$project = Join-Path $dir 'Beat.openlab'
$manifest = Join-Path $project 'Project.openlab'
$kick = Join-Path $dir 'Custom Kick.wav'
$clack = Join-Path $dir 'Added Clack.wav'
$export = Join-Path $dir 'Beat.wav'

function Write-Drum([string]$Path, [bool]$Kick) {
    $rate = 44100
    $frames = 4410
    $writer = [IO.BinaryWriter]::new([IO.File]::Open($Path,[IO.FileMode]::CreateNew))
    try {
        $bytes = $frames * 4
        $writer.Write([Text.Encoding]::ASCII.GetBytes('RIFF')); $writer.Write([int](36 + $bytes))
        $writer.Write([Text.Encoding]::ASCII.GetBytes('WAVEfmt ')); $writer.Write([int]16)
        $writer.Write([int16]1); $writer.Write([int16]2); $writer.Write($rate)
        $writer.Write([int]($rate * 4)); $writer.Write([int16]4); $writer.Write([int16]16)
        $writer.Write([Text.Encoding]::ASCII.GetBytes('data')); $writer.Write([int]$bytes)
        for ($i = 0; $i -lt $frames; $i++) {
            if ($Kick) {
                $level = if ($i -lt $frames / 2) { -13000 } else { 13000 }
                $writer.Write([int16]$level); $writer.Write([int16]0)
            } else {
                $writer.Write([int16]0); $writer.Write([int16]8000)
            }
        }
    } finally { $writer.Dispose() }
}

function Activate([string]$Name) {
    $node = Wait-Node -Window OpenLab -Name $Name
    $pattern = $null
    if ($node.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
        $pattern.Invoke()
    } else {
        $node.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
    }
}

if ($Screenshot) {
    Add-Type -AssemblyName System.Drawing
    Add-Type @'
using System;
using System.Runtime.InteropServices;
public class OpenLabDrumPreview {
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr wnd, IntPtr dc, uint flags);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr wnd, out Rect rect);
    public struct Rect { public int left, top, right, bottom; }
}
'@
}

function Save-DrumPreview {
    if (!$Screenshot) { return }
    Start-Sleep -Milliseconds 300
    $script:app.Refresh()
    $hwnd = $script:app.MainWindowHandle
    $r = New-Object OpenLabDrumPreview+Rect
    if (!([OpenLabDrumPreview]::GetClientRect($hwnd,[ref]$r))) { throw 'Missing window' }
    $bitmap = [Drawing.Bitmap]::new($r.right, $r.bottom)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    $dc = $graphics.GetHdc()
    try { if (!([OpenLabDrumPreview]::PrintWindow($hwnd,$dc,3))) { throw 'Could not capture the drum rack' } }
    finally { $graphics.ReleaseHdc($dc); $graphics.Dispose() }
    try { $bitmap.Save((Join-Path $dir 'drum-sampler.png'),[Drawing.Imaging.ImageFormat]::Png) }
    finally { $bitmap.Dispose() }
}

Write-Drum $kick $true
Write-Drum $clack $false
$script:app = Start-Process -FilePath $exe -PassThru
try {
    Press 'New project'
    Choose-File 'Create an OpenLab project' $project
    $null = Wait-Node -Window OpenLab -Name 'Project created'
    Press 'Add track'
    Press 'Drum track'
    Press 'Kick step 1'
    Activate 'Kick'
    $null = Wait-Node -Window OpenLab -Name 'Preview sound'
    Press 'Replace WAV'
    Choose-File 'Load drum WAV' $kick
    $null = Wait-Node -Window OpenLab -Name 'Drum sample loaded'
    Activate 'Reverse'
    Press 'Close sampler'
    $null = Wait-Node -Window OpenLab -Name 'Custom Kick step 1'

    Press 'Add WAV channel'
    Choose-File 'Load drum WAV' $clack
    $null = Wait-Node -Window OpenLab -Name 'Drum sample loaded'
    Press 'Preview sound'
    Press 'Close sampler'
    Press 'Added Clack step 5'
    Press 'Added Clack step 5'
    Press 'Added Clack step 5'
    Press 'Add stock sound'
    Press 'Open hat'
    $null = Wait-Node -Window OpenLab -Name 'Preview sound'
    Save-DrumPreview
    Press 'Close sampler'

    Press 'Save'
    $null = Wait-Node -Window OpenLab -Name 'Project saved'
    $song = Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
    $track = $song.tracks[0]
    if ($track.drum_channels.Count -ne 6 -or $track.notes.Count -ne 2 -or
        $track.drum_channels[0].source.kind -ne 'sample' -or !$track.drum_channels[0].reverse -or
        $track.drum_channels[4].source.kind -ne 'sample' -or $track.drum_channels[5].name -ne 'Open hat') {
        throw 'The saved kit is missing its custom channels, effects or steps'
    }
    Press 'Export WAV'
    Choose-File 'Export stereo WAV' $export
    $null = Wait-Node -Window OpenLab -Name 'WAV exported' -Prefix
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($export))
    try {
        $reader.BaseStream.Position = 12
        do {
            $id = [Text.Encoding]::ASCII.GetString($reader.ReadBytes(4))
            $size = $reader.ReadUInt32()
            if ($id -ne 'data') { $reader.BaseStream.Position += $size + ($size % 2) }
        } while ($id -ne 'data' -and $reader.BaseStream.Position -lt $reader.BaseStream.Length)
        if ($id -ne 'data') { throw 'Missing exported WAV data' }
        $start = $reader.BaseStream.Position
        $reader.BaseStream.Position = $start + 8 * [int]($song.sample_rate / 40)
        $a = $reader.ReadSingle()
        $aRight = $reader.ReadSingle()
        $reader.BaseStream.Position = $start + 8 * [int]($track.notes[1].start + $song.sample_rate / 40)
        $bLeft = $reader.ReadSingle()
        $b = $reader.ReadSingle()
        if ($a -lt 0.25 -or [Math]::Abs($aRight) -gt 0.001 -or $b -lt 0.15 -or [Math]::Abs($bLeft) -gt 0.001) {
            throw "Both custom drum sounds must be audible with their stereo placement and reversal. Measured $a, $aRight, $bLeft, $b"
        }
    } finally { $reader.Dispose() }
} catch { Write-Host $_.ScriptStackTrace; throw } finally { Stop-App }
"Drum rack smoke passed. Artifacts are in $dir"
