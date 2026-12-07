param(
    [string]$Executable = (Join-Path $PSScriptRoot '../target/release/openlab.exe'),
    [string]$Artifacts = (Join-Path $env:LOCALAPPDATA ('OpenLab/qa/fx-' + [Guid]::NewGuid())),
    [string]$ImportPreset,
    [switch]$Screenshot,
    [ValidateSet('Laroi Preset', 'midwxst')]
    [string]$PresetName = 'Laroi Preset'
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'studio-ui.ps1')
$exe = (Resolve-Path -LiteralPath $Executable).Path
$dir = (New-Item -ItemType Directory -Path $Artifacts).FullName
$env:OPENLAB_PREFERENCES_DIR = Join-Path $dir 'Preferences'
$project = Join-Path $dir 'Vocal Rack.openlab'
$manifest = Join-Path $project 'Project.openlab'
$source = Join-Path $dir 'Vocal fixture.wav'
if ($ImportPreset) { $ImportPreset = (Resolve-Path -LiteralPath $ImportPreset).Path }
function Assert-VocalRack {
    $track = (Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json).tracks[0]
    $expected = 'knee_comp,gate,de_esser,tone_eq,filter_delay,graphic_eq,room'
    if ($track.rack_name -cne $PresetName -or ($track.inserts.settings.kind -join ',') -ne $expected -or ($track.inserts.enabled -contains $false)) {
        throw 'Unexpected rack name, processor order, or bypass state'
    }
    $gate = $track.inserts[1].settings
    if ($gate.threshold -ne -30.2 -or $gate.attack_ms -ne 5 -or $gate.release_ms -ne 200) {
        throw 'Unexpected Noise Gate settings'
    }
    $deEsser = $track.inserts[2].settings
    if ($deEsser.threshold -ne -20.4 -or $deEsser.hz -ne 13982) {
        throw 'Unexpected De-Esser settings'
    }
    $room = $track.inserts[-1].settings
    $mix = if ($PresetName -eq 'midwxst') { 0.31 } else { 0.12 }
    $size = if ($PresetName -eq 'midwxst') { 0.21 } else { 0.12 }
    if ($room.mix -ne $mix -or $room.size -ne $size -or $room.tone -ne 0.10) {
        throw 'Unexpected Room Reverb settings'
    }
}
if ($Screenshot) {
    Add-Type -AssemblyName System.Drawing
    Add-Type @'
using System;
using System.Runtime.InteropServices;
public class OpenLabRackPreview {
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hwnd, out Rect r);
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr hwnd,int x,int y,int width,int height,bool repaint);
    public struct Rect {public int left,top,right,bottom;}
}
'@
}
function Save-RackPreview {
    if (!$Screenshot) { return }
    $script:app.Refresh()
    $handle = $script:app.MainWindowHandle
    $bounds = [Windows.Forms.Screen]::FromHandle($handle).WorkingArea
    $width = [Math]::Min(1820,$bounds.Width)
    $height = [Math]::Min(850,$bounds.Height)
    $null = [OpenLabRackPreview]::MoveWindow($handle,$bounds.X,$bounds.Y,$width,$height,$true)
    Start-Sleep -Milliseconds 350
    $r = New-Object OpenLabRackPreview+Rect
    if (!([OpenLabRackPreview]::GetClientRect($handle,[ref]$r))) { throw 'Missing client area' }
    $bitmap = New-Object Drawing.Bitmap($r.right,$r.bottom)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    $dc = $graphics.GetHdc()
    try { if (!([OpenLabRackPreview]::PrintWindow($handle,$dc,3))) { throw 'Could not capture rack' } }
    finally { $graphics.ReleaseHdc($dc); $graphics.Dispose() }
    $preview = if ($PresetName -eq 'midwxst') { 'midwxst-rack.png' } else { 'laroi-rack.png' }
    try { $bitmap.Save((Join-Path $dir $preview),[Drawing.Imaging.ImageFormat]::Png) }
    finally { $bitmap.Dispose() }
}
$script:app = Start-Process -FilePath $exe -PassThru
try {
    Press 'New project'
    Choose-File 'Create an OpenLab project' $project
    $null = Wait-Node -Window OpenLab -Name 'Project created'
    $rate = [int](Get-Content $manifest -Raw | ConvertFrom-Json).sample_rate
    $writer = [IO.BinaryWriter]::new([IO.File]::Open($source,[IO.FileMode]::CreateNew))
    try {
        $samples = 2*$rate
        $writer.Write([Text.Encoding]::ASCII.GetBytes('RIFF'));$writer.Write([int](36+2*$samples))
        $writer.Write([Text.Encoding]::ASCII.GetBytes('WAVEfmt '));$writer.Write([int]16)
        $writer.Write([int16]1);$writer.Write([int16]1);$writer.Write($rate);$writer.Write([int](2*$rate));$writer.Write([int16]2);$writer.Write([int16]16)
        $writer.Write([Text.Encoding]::ASCII.GetBytes('data'));$writer.Write([int](2*$samples))
        for ($i=0;$i -lt $samples;$i++) {
            $t=$i/$rate
            $signal=if ($t -lt 1.2) { 17000*[Math]::Sin(2*[Math]::PI*220*$t) + 6000*[Math]::Sin(2*[Math]::PI*3980*$t) } else { 0 }
            $writer.Write([int16]$signal)
        }
    } finally { $writer.Dispose() }
    Press 'Import WAV'
    Choose-File 'Import WAV' $source
    $null = Wait-Node -Window OpenLab -Name 'WAV imported' -Prefix
    Press 'Export WAV'
    $dry=Join-Path $dir 'Dry.wav'
    Choose-File 'Export stereo WAV' $dry
    $null = Wait-Node -Window OpenLab -Name 'WAV exported' -Prefix
    Press 'FX rack'
    Press 'Factory chains'
    Press $PresetName
    $null = Wait-Node -Window OpenLab -Name 'Digital Compressor'
    Press 'Bypass'
    $null = Wait-Node -Window OpenLab -Name 'Enable'
    Press 'Undo'
    $null = Wait-Node -Window OpenLab -Name 'Edit undone'
    Press 'Save'
    $null = Wait-Node -Window OpenLab -Name 'Project saved'
    Assert-VocalRack
    Save-RackPreview
    Press 'Save rack preset'
    $preset=Join-Path $dir "$PresetName.olpreset"
    Choose-File 'Save rack preset' $preset
    Press 'Factory chains'
    Press ('Vocal ' + [char]0x2022 + ' Clear Lead')
    Press 'Load rack preset'
    Choose-File 'Load rack preset' $(if ($ImportPreset) { $ImportPreset } else { $preset })
    $null = Wait-Node -Window OpenLab -Name 'Digital Compressor'
    Press 'Save'
    $null = Wait-Node -Window OpenLab -Name 'Project saved'
    Assert-VocalRack
    Press 'Export WAV'
    $wet=Join-Path $dir "$PresetName Render.wav"
    Choose-File 'Export stereo WAV' $wet
    $null = Wait-Node -Window OpenLab -Name 'WAV exported' -Prefix
    if ((Get-Item $wet).Length -le (Get-Item $dry).Length) { throw 'Expected delay and room tail in the exported WAV' }
} finally { Stop-App }
"FX rack workflow passed for $PresetName. Artifacts are in $dir"
