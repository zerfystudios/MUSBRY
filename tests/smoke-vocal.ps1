param(
    [string]$Executable = (Join-Path $PSScriptRoot '../target/release/openlab.exe'),
    [string]$Artifacts = (Join-Path $env:LOCALAPPDATA ('OpenLab/qa/vocal-' + [Guid]::NewGuid())),
    [string[]]$Plugins = @(),
    [switch]$IdentifyKey,
    [switch]$Screenshots
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'studio-ui.ps1')
$exe = (Resolve-Path -LiteralPath $Executable).Path
$dir = (New-Item -ItemType Directory -Path $Artifacts).FullName
$env:OPENLAB_PREFERENCES_DIR = Join-Path $dir 'Preferences'
$project = Join-Path $dir 'Vocal.openlab'
$tone = Join-Path $dir 'Detuned voice test.wav'
$manifest = Join-Path $project 'Project.openlab'

if ($Screenshots) {
    Add-Type -AssemblyName System.Drawing
    Add-Type @'
using System;
using System.Runtime.InteropServices;
public class OpenLabVocalPreview {
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hwnd, out Rect r);
    public struct Rect {public int left,top,right,bottom;}
}
'@
}
function Capture([string]$Name) {
    if (!$Screenshots) { return }
    Start-Sleep -Milliseconds 200
    $app.Refresh()
    $handle = $app.MainWindowHandle
    $r = New-Object OpenLabVocalPreview+Rect
    if (![OpenLabVocalPreview]::GetClientRect($handle,[ref]$r)) { throw 'Missing client area' }
    $bitmap = New-Object Drawing.Bitmap($r.right,$r.bottom)
    $g = [Drawing.Graphics]::FromImage($bitmap)
    $dc = $g.GetHdc()
    try { if (![OpenLabVocalPreview]::PrintWindow($handle,$dc,3)) {throw 'Could not capture app'} }
    finally { $g.ReleaseHdc($dc); $g.Dispose() }
    try { $bitmap.Save((Join-Path $dir "$Name.png"),[Drawing.Imaging.ImageFormat]::Png) }
    finally { $bitmap.Dispose() }
}
function Source-Wav([string]$Path, [int]$Rate) {
    $writer = [IO.BinaryWriter]::new([IO.File]::Open($Path,[IO.FileMode]::CreateNew))
    try {
        $notes = @(65,67,69,70,72,74,70,69,67,72,76,65,65)
        $noteFrames = [int]($Rate*0.25)
        $length = if ($IdentifyKey) {[int]($notes.Count*$noteFrames)} else {[int](2*$Rate)}
        $writer.Write([Text.Encoding]::ASCII.GetBytes('RIFF')); $writer.Write([int](36+2*$length))
        $writer.Write([Text.Encoding]::ASCII.GetBytes('WAVEfmt '));$writer.Write([int]16)
        $writer.Write([int16]1);$writer.Write([int16]1);$writer.Write($Rate)
        $writer.Write([int](2*$Rate));$writer.Write([int16]2);$writer.Write([int16]16)
        $writer.Write([Text.Encoding]::ASCII.GetBytes('data'));$writer.Write([int](2*$length))
        for ($i=0;$i -lt $length;$i++) {
            $t=$i/$Rate
            $hz = if ($IdentifyKey) {
                $note = $notes[[int][Math]::Floor($i/$noteFrames)]
                if (($i % $noteFrames) -lt $noteFrames*0.86) {440*[Math]::Pow(2,($note-69-0.17)/12)} else {0}
            } elseif ($t -lt 0.68) { 429 } elseif ($t -gt 0.83 -and $t -lt 1.48) { 339 } else { 0 }
            $phase = 2*[Math]::PI*$hz*$t
            $writer.Write([int16](7000*[Math]::Sin($phase)+1900*[Math]::Sin(2*$phase)))
        }
    } finally { $writer.Dispose() }
}
$script:app = Start-Process -FilePath $exe -PassThru
try {
    Press 'New project'
    Choose-File 'Create an OpenLab project' $project
    $null = Wait-Node -Window OpenLab -Name 'Project created'
    $null = Wait-Node -Window OpenLab -Name 'Drop a WAV or MIDI file here'
    Capture 'empty-arrangement'
    $source = Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
    Source-Wav $tone $source.sample_rate
    Press 'Import WAV'
    Choose-File 'Import WAV' $tone
    $null = Wait-Node -Window OpenLab -Name 'WAV imported' -Prefix
    Press 'Vocal pitch'
    if (!$IdentifyKey) {
        Press 'Apply vocal tuning'
        $null = Wait-Node -Window OpenLab -Name 'OpenTune rendered to clip'
    }
    Press 'Analyze pitch'
    $analysis = Wait-Node -Window OpenLab -Name 'Pitch analysis complete' -Prefix
    if ($IdentifyKey) {
        if ($analysis.Current.Name -notmatch 'Estimated vocal key F major') {throw "Inferred an unexpected key: $($analysis.Current.Name)"}
        $null = Wait-Node -Window OpenLab -Name 'Using F major'
    } else {
        if ($analysis.Current.Name -notmatch 'Best guess (.+)$') {throw "Expected a tentative key for the short phrase: $($analysis.Current.Name)"}
        $guessed = $Matches[1]
        $null = Wait-Node -Window OpenLab -Name "Using $guessed"
        $alternate = Wait-Node -Window OpenLab -Name 'Try ' -Prefix
        $alternativeName = $alternate.Current.Name.Substring(4)
        $alternate.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
        $null = Wait-Node -Window OpenLab -Name "Using $alternativeName"
    }
    $strength = (Wait-Node -Window OpenLab -Name 'Correction amount').GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern)
    $retune = (Wait-Node -Window OpenLab -Name 'Retune time').GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern)
    $strength.SetValue(38)
    $retune.SetValue(90)
    Press 'Hard snap'
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while (($strength.Current.Value -ne 100 -or $retune.Current.Value -ne 0) -and $timer.Elapsed.TotalSeconds -lt 3) {
        Start-Sleep -Milliseconds 30
    }
    if ($strength.Current.Value -ne 100 -or $retune.Current.Value -ne 0) { throw 'Hard snap did not set 100% correction at 0 ms' }
    Capture 'open-tune'
    Press 'Apply vocal tuning'
    $null = Wait-Node -Window OpenLab -Name 'OpenTune rendered to clip'
    Press 'Export WAV'
    Choose-File 'Export stereo WAV' (Join-Path $dir 'OpenTune.wav')
    $null = Wait-Node -Window OpenLab -Name 'WAV exported' -Prefix
    Press 'OpenPitch'
    Press 'Up semitone'
    Capture 'pitch-dock'
    Press 'Render pitch edits'
    $null = Wait-Node -Window OpenLab -Name 'OpenPitch rendered to clip'
    Press 'Export WAV'
    Choose-File 'Export stereo WAV' (Join-Path $dir 'OpenPitch.wav')
    $null = Wait-Node -Window OpenLab -Name 'WAV exported' -Prefix
    Press 'Hear original'
    $null = Wait-Node -Window OpenLab -Name 'Hear processed'
    Press 'Save'
    $null = Wait-Node -Window OpenLab -Name 'Project saved'
    $after = Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
    if (!$after.tracks[0].clips[0].processed.bypass) { throw 'Original toggle did not persist' }

    foreach ($plugin in $Plugins) {
        if ($plugin -eq $Plugins[0]) {Press 'Plugins'}
        Press 'Import plugin file'
        Choose-File 'Import VST3 or CLAP' $plugin
        $null = Wait-Node -Window OpenLab -Name 'Plugin imported'
        Press 'Render plugin to clip'
        $pluginName = [IO.Path]::GetFileNameWithoutExtension($plugin)
        $null = Wait-Node -Window OpenLab -Name "$pluginName rendered to clip"
        Press 'Export WAV'
        $ext = [IO.Path]::GetExtension($plugin).TrimStart('.')
        Choose-File 'Export stereo WAV' (Join-Path $dir "External $ext.wav")
        $null = Wait-Node -Window OpenLab -Name 'WAV exported' -Prefix
        Press 'Vocal pitch'
        Press 'Hear original'
        $null = Wait-Node -Window OpenLab -Name 'Hear processed'
        Press 'Plugins'
        Capture "external-$ext"
    }
    Press 'FX rack'
    Press 'Factory chains'
    Press ('Vocal ' + [char]0x2022 + ' Clear Lead')
    $null = Wait-Node -Window OpenLab -Name 'High-pass filter'
    Press 'Save'
    $null = Wait-Node -Window OpenLab -Name 'Project saved'
    $saved = Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
    if ($saved.tracks[0].inserts.Count -lt 3) { throw 'Missing factory rack' }
    Capture 'effects-dock'
} finally {Stop-App}
"Vocal and plugin workflow passed. Artifacts are in $dir"
