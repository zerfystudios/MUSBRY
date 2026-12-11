param(
    [string]$Executable = (Join-Path $PSScriptRoot '../target/release/openlab.exe'),
    [string]$Artifacts = (Join-Path $env:LOCALAPPDATA ('OpenLab/qa/creative-' + [Guid]::NewGuid())),
    [switch]$Screenshots,
    [switch]$StudioPalettes
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'studio-ui.ps1')
$exe = (Resolve-Path -LiteralPath $Executable).Path
$null = New-Item -ItemType Directory -Path $Artifacts
$dir = (Resolve-Path -LiteralPath $Artifacts).Path
$env:OPENLAB_PREFERENCES_DIR = Join-Path $dir 'Preferences'
$projectPath = Join-Path $dir 'Night Drive.openlab'
$manifest = Join-Path $projectPath 'Project.openlab'
$raw = Join-Path $dir 'Night Drive.wav'
$leveled = Join-Path $dir 'Night Drive Master.wav'
$sheet = Join-Path $dir 'Night Drive.txt'
$preset = Join-Path $dir 'Room.olpreset'
if ($Screenshots) {
    Add-Type -AssemblyName System.Drawing
    Add-Type @'
using System;
using System.Runtime.InteropServices;
public class OpenLabPreview {
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hwnd, out Rect r);
    public struct Rect {public int left,top,right,bottom;}
}
'@
}
function Save-Preview([string]$Name) {
    if (!$Screenshots) { return }
    Start-Sleep -Milliseconds 220
    $app.Refresh()
    $hwnd = $app.MainWindowHandle
    $rect = New-Object OpenLabPreview+Rect
    if (!([OpenLabPreview]::GetClientRect($hwnd,[ref]$rect))) { throw 'Missing studio client rectangle' }
    $bitmap = New-Object Drawing.Bitmap($rect.right,$rect.bottom)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    $dc = $graphics.GetHdc()
    try { if (!([OpenLabPreview]::PrintWindow($hwnd,$dc,3))) { throw 'Could not capture studio client' } }
    finally { $graphics.ReleaseHdc($dc); $graphics.Dispose() }
    try { $bitmap.Save((Join-Path $dir "$Name.png"),[Drawing.Imaging.ImageFormat]::Png) } finally { $bitmap.Dispose() }
}
function Check-Palette([string]$Name, [string[]]$Swatches) {
    if (!$Screenshots) { return }
    Save-Preview $Name
    $bitmap = [Drawing.Bitmap]::new((Join-Path $dir "$Name.png"))
    $counts = @{}
    foreach ($hex in $Swatches) { $counts[[Convert]::ToInt32($hex, 16)] = 0 }
    try {
        for ($y = 9; $y -lt $bitmap.Height; $y += 17) {
            for ($x = 40; $x -lt $bitmap.Width; $x += 19) {
                $pixel = $bitmap.GetPixel($x, $y).ToArgb() -band 0xffffff
                if ($counts.ContainsKey($pixel)) { $counts[$pixel]++ }
            }
        }
    } finally { $bitmap.Dispose() }
    foreach ($hex in $Swatches) {
        if ($counts[[Convert]::ToInt32($hex, 16)] -lt 20) { throw "$Name did not render enough of #$hex" }
    }
}
$script:app = Start-Process -FilePath $exe -PassThru
try {
    $null = Wait-Node -Window OpenLab -Name 'Create Night Drive session'
    Save-Preview 'home'
    Press 'Create Night Drive session'
    Choose-File 'Create an OpenLab project' $projectPath
    $null = Wait-Node -Window OpenLab -Name 'Night Drive session created'
    $doc = Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
    if ($doc.tracks.Count -ne 4 -or $doc.sections.Count -ne 2) { throw 'Missing editable starter data' }
    Save-Preview 'studio'
    Press 'Mix console'
    Press 'Play'
    $null = Wait-Node -Window OpenLab -Name 'Playing'
    Start-Sleep -Milliseconds 300
    $meter = Wait-Node -Window OpenLab -Name 'Stereo peak meter, left ' -Prefix
    if ($meter.Current.Name -notmatch 'dBFS') { throw 'No live output level during starter playback' }
    Save-Preview 'console'
    Press 'Stop'
    $null = Wait-Node -Window OpenLab -Name 'Playback ended'
    Press 'Songbook'
    $section = Wait-Node -Window OpenLab -Name '00:04.000' -Prefix
    $section.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
    $lyrics = Wait-Node -Window OpenLab -Name 'Lyrics and notes' -TextEntry
    $lyrics.SetFocus()
    if ([System.Windows.Automation.AutomationElement]::FocusedElement.Current.ProcessId -ne $app.Id) { throw 'Songbook editor did not receive focus' }
    [System.Windows.Forms.SendKeys]::SendWait('Under city lights')
    Press 'Export song sheet'
    Choose-File 'Export song sheet' $sheet
    $null = Wait-Node -Window OpenLab -Name 'Song sheet exported'
    if ((Get-Content -LiteralPath $sheet -Raw) -notmatch '\[00:04.000\] Lift') { throw 'Missing timestamp in song sheet' }
    if ((Get-Content -LiteralPath $sheet -Raw) -notmatch 'Under city lights') { throw 'Lyrics missing from exported song sheet' }
    Press 'Arrangement'
    Press 'Export WAV'
    Choose-File 'Export stereo WAV' $raw
    $null = Wait-Node -Window OpenLab -Name 'WAV exported' -Prefix
    Press 'Mastering'
    Press 'Analyze mix'
    $null = Wait-Node -Window OpenLab -Name 'Measurement complete'
    Press 'Measure reference WAV'
    Choose-File 'Measure reference WAV' $raw
    $null = Wait-Node -Window OpenLab -Name 'Night Drive.wav'
    Save-Preview 'mastering'
    foreach ($audition in @('Audition matched reference','Audition matched mix')) {
        Press $audition
        $null = Wait-Node -Window OpenLab -Name 'Playing level-matched audition'
        Start-Sleep -Milliseconds 350
        Press 'Stop'
        $null = Wait-Node -Window OpenLab -Name 'Audition ended'
    }
    Press 'Export leveled WAV'
    Choose-File 'Export leveled WAV' $leveled
    $null = Wait-Node -Window OpenLab -Name 'WAV exported' -Prefix
    if ((Get-Item $leveled).Length -ne (Get-Item $raw).Length) { throw 'Export length changed' }
    Press 'Arrangement'
    Press 'Glass keys'
    Press 'FX rack'
    Press 'Add stock effect'
    Press 'Vocal leveling'
    Press 'Save rack preset'
    Choose-File 'Save rack preset' $preset
    Press 'Options'
    Press 'Remove effect'
    Press 'Load rack preset'
    Choose-File 'Load rack preset' $preset
    $null = Wait-Node -Window OpenLab -Name 'Compressor'
    Press 'Save'
    $null = Wait-Node -Window OpenLab -Name 'Project saved'
    $doc = Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
    if ($doc.tracks[2].inserts.Count -ne 1) { throw 'Portable rack was not recalled' }
    $tone = Join-Path $dir 'Single note.wav'
    $rate = [int]$doc.sample_rate
    $writer = [IO.BinaryWriter]::new([IO.File]::Open($tone,[IO.FileMode]::CreateNew))
    try {
        $writer.Write([Text.Encoding]::ASCII.GetBytes('RIFF')); $writer.Write([int](36 + 2*$rate))
        $writer.Write([Text.Encoding]::ASCII.GetBytes('WAVEfmt ')); $writer.Write([int]16)
        $writer.Write([int16]1);$writer.Write([int16]1);$writer.Write($rate);$writer.Write([int](2*$rate));$writer.Write([int16]2);$writer.Write([int16]16)
        $writer.Write([Text.Encoding]::ASCII.GetBytes('data'));$writer.Write([int](2*$rate))
        for ($i=0;$i -lt $rate;$i++) { $writer.Write([int16](9000*[Math]::Sin(2*[Math]::PI*440*$i/$rate))) }
    } finally { $writer.Dispose() }
    Press 'Import WAV'
    Choose-File 'Import WAV' $tone
    $null = Wait-Node -Window OpenLab -Name 'WAV imported' -Prefix
    Press 'MIDI'
    Press 'Extract melody from clip'
    $null = Wait-Node -Window OpenLab -Name 'Melody extracted' -Prefix
    Press 'Save'
    $null = Wait-Node -Window OpenLab -Name 'Project saved'
    $edited = Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
    $melody = $edited.tracks | Where-Object name -eq 'Extracted melody'
    if ($melody.notes.Count -ne 1 -or $melody.notes[0].key -ne 69) { throw 'Extracted note did not reach the saved synth track' }
} finally { Stop-App }
$script:app = Start-Process -FilePath $exe -PassThru
try {
    Press 'Night Drive'
    $null = Wait-Node -Window OpenLab -Name 'Project opened'
    Press 'Theme'
    Press 'Forest'
    $null = Wait-Node -Window OpenLab -Name 'Forest theme applied'
    if ((Get-Content (Join-Path $env:OPENLAB_PREFERENCES_DIR 'studio-theme.txt') -Raw) -ne 'Forest') { throw 'Theme preference was not saved' }
    if ($StudioPalettes) {
        # Timeline canvas, top chrome and the first MIDI region.
        $swatches = [ordered]@{
            FruityLab = @('30424b','475457','574b63')
            ProLab = @('b9bdb9','b9bdbf','c9d19e')
            Logistical = @('2f2f30','aaa9a7','3a639c')
        }
        foreach ($theme in $swatches.Keys) {
            Press 'Theme'
            Press $theme
            $null = Wait-Node -Window OpenLab -Name "$theme theme applied"
            if ((Get-Content (Join-Path $env:OPENLAB_PREFERENCES_DIR 'studio-theme.txt') -Raw) -ne $theme) { throw "$theme was not saved" }
            Check-Palette $theme $swatches[$theme]
            Press 'Mix console'
            $null = Wait-Node -Window OpenLab -Name 'Inserts   0'
            Save-Preview "$theme console"
            Press 'Arrangement'
            $null = Wait-Node -Window OpenLab -Name 'Seek on timeline'
        }
    }
} finally { Stop-App }
if ($StudioPalettes) {
    $script:app = Start-Process -FilePath $exe -PassThru
    try {
        Press 'Night Drive'
        $null = Wait-Node -Window OpenLab -Name 'Project opened'
        Check-Palette 'Logistical reopened' $swatches['Logistical']
    } finally { Stop-App }
}
Write-Output "Creative studio passed. Artifacts are in $dir"
