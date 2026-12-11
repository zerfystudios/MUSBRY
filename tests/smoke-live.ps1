param(
    [string]$Executable = (Join-Path $PSScriptRoot '../target/release/openlab.exe'),
    [string]$Artifacts = (Join-Path $env:LOCALAPPDATA ('OpenLab/qa/live-' + [Guid]::NewGuid())),
    [int]$ProjectRate,
    [int]$SourceRate,
    [string]$InputDevice,
    [string]$OutputDevice,
    [int]$MonoChannel = 1,
    [switch]$OpenTune,
    [switch]$LowBuffers,
    [switch]$LiveFx
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'studio-ui.ps1')
$exe = (Resolve-Path -LiteralPath $Executable).Path
$dir = (New-Item -ItemType Directory -Path $Artifacts).FullName
$env:OPENLAB_PREFERENCES_DIR = Join-Path $dir 'Preferences'
$project = Join-Path $dir 'Live Transport.openlab'
$manifest = Join-Path $project 'Project.openlab'
$source = Join-Path $dir 'Backing.wav'
$recordingStatus = if ($InputDevice) { 'Recording from the selected audio input' } else { 'Recording from the Windows default input' }
if ([bool]$InputDevice -ne [bool]$OutputDevice) { throw 'Supply both InputDevice and OutputDevice to test explicit routing' }
if ($LowBuffers -and !$OpenTune) { throw 'Use OpenTune with LowBuffers to verify live device periods' }
if ($LiveFx -and !$OpenTune) { throw 'Use OpenTune with LiveFx to verify the monitor rack' }

Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class LiveTransportPointer {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extraInfo);
}
'@

function Get-StudioForeground {
    $foreground = [LiveTransportPointer]::GetForegroundWindow()
    $foregroundProcess = [uint32]0
    $null = [LiveTransportPointer]::GetWindowThreadProcessId($foreground, [ref]$foregroundProcess)
    if ($foregroundProcess -ne $script:app.Id) { throw 'The test window must have mouse focus' }
    return $foreground
}

function Set-StudioToggle([string]$Name, [bool]$Enabled) {
    $control = Wait-Node -Window OpenLab -Name $Name
    $pattern = $control.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
    $expected = if ($Enabled) { 'On' } else { 'Off' }
    if ($pattern.Current.ToggleState.ToString() -ne $expected) {
        $pattern.Toggle()
    }
    $timeout = [Diagnostics.Stopwatch]::StartNew()
    while ($pattern.Current.ToggleState.ToString() -ne $expected) {
        if ($timeout.ElapsedMilliseconds -gt 1500) { throw "Could not set $Name to $expected" }
        Start-Sleep -Milliseconds 40
    }
}

function Move-Playhead([double]$Seconds, [double]$DragFrom = -1) {
    $ruler = Wait-Node -Window OpenLab -Name 'Seek on timeline'
    if (!$ruler.Current.IsEnabled) { throw 'The timeline ruler is disabled' }
    $bounds = $ruler.Current.BoundingRectangle
    $scale = [LiveTransportPointer]::GetDpiForWindow((Get-StudioForeground)) / 96.0
    # Land inside the requested second even when UIA rounds the left edge to a pixel.
    $x = [int][Math]::Ceiling($bounds.Left + 48 * $Seconds * $scale) + 1
    $y = [int]($bounds.Top + $bounds.Height / 2)
    if ($x -gt $bounds.Right - 5) { throw 'The test window needs a wider timeline ruler' }
    $from = if ($DragFrom -ge 0) { [int]($bounds.Left + 48 * $DragFrom * $scale) } else { $x }
    [Windows.Forms.Cursor]::Position = [Drawing.Point]::new($from, $y)
    Start-Sleep -Milliseconds 80
    [LiveTransportPointer]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    try {
        Start-Sleep -Milliseconds 70
        if ($DragFrom -ge 0) {
            [Windows.Forms.Cursor]::Position = [Drawing.Point]::new([int](($from + $x) / 2), $y)
            Start-Sleep -Milliseconds 90
            [Windows.Forms.Cursor]::Position = [Drawing.Point]::new($x, $y)
            Start-Sleep -Milliseconds 90
        }
    } finally {
        [LiveTransportPointer]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
    }
}

function Select-AudioChoice([string]$Control, [string]$Choice) {
    $combo = Wait-Node -Window OpenLab -Name $Control -ControlType ([System.Windows.Automation.ControlType]::ComboBox)
    $combo.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
    $node = Wait-Node -Window OpenLab -Name $Choice
    $pattern = $null
    if ($node.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
        $pattern.Invoke()
    } else {
        $node.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
    }
    $value = $combo.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while ($value.Current.Value -ne $Choice) {
        if ($timer.Elapsed.TotalSeconds -gt 3) { throw "$Control retained '$($value.Current.Value)' after choosing '$Choice'" }
        Start-Sleep -Milliseconds 50
    }
}

function Read-Level([string]$Meter) {
    $label = (Wait-Node -Window OpenLab -Name "$Meter peak meter, left " -Prefix).Current.Name
    if ($label -match 'left (-?[\d.]+) dBFS') { return [double]$Matches[1] }
    return -120.0
}

function Set-MonitorCorrection([int]$Percent) {
    $amount = Wait-Node -Window OpenLab -Name 'Correction amount'
    $amount.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern).SetValue($Percent)
    $null = Wait-Node -Window OpenLab -Name "$Percent% live correction"
}

function Enable-TestMonitoring {
    Set-StudioToggle 'Live OpenTune' $true
    $level = Wait-Node -Window OpenLab -Name 'Monitor level'
    $level.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern).SetValue(-36)
    Press 'Hard snap'
}

Write-Host 'This check plays a generated backing tone and briefly records from the configured input.'
$script:app = Start-Process -FilePath $exe -PassThru
try {
    if ($InputDevice -or $LowBuffers) {
        Press 'Audio settings'
        Press 'Refresh devices'
        $choices = @{}
        if ($InputDevice) {
            $choices['Recording input'] = $InputDevice
            $choices['Recording channels'] = "Mono $([char]0xb7) channel $MonoChannel"
            $choices['Playback output'] = $OutputDevice
            Select-AudioChoice 'Recording input' $choices['Recording input']
            Select-AudioChoice 'Recording channels' $choices['Recording channels']
            Select-AudioChoice 'Playback output' $choices['Playback output']
        }
        if ($LowBuffers) {
            foreach ($label in @('Input buffer', 'Output buffer')) {
                $choices[$label] = 'Lowest available'
                Select-AudioChoice $label $choices[$label]
            }
        }
        Press 'Apply devices'
        $null = Wait-Node -Window OpenLab -Name 'Audio settings saved'
        $savedPath = Join-Path $env:OPENLAB_PREFERENCES_DIR 'audio-devices.json'
        $saved = Get-Content -LiteralPath $savedPath -Raw | ConvertFrom-Json
        if ($InputDevice -and (!$saved.input_id -or !$saved.output_id -or $saved.mono_channel -ne $MonoChannel)) { throw 'Explicit routing was not saved' }
        if ($LowBuffers -and ($saved.input_buffer -ne 1 -or $saved.output_buffer -ne 1)) { throw 'Lowest buffers were not saved' }
        Stop-App
        $script:app = Start-Process -FilePath $exe -PassThru
        Press 'Audio settings'
        foreach ($entry in $choices.GetEnumerator()) {
            $combo = Wait-Node -Window OpenLab -Name $entry.Key -ControlType ([System.Windows.Automation.ControlType]::ComboBox)
            $value = $combo.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
            if ($value.Current.Value -ne $entry.Value) { throw "Restart lost the selection for $($entry.Key)" }
        }
        if ($InputDevice) { Select-AudioChoice 'Recording input' 'Windows default' }
        if ($LowBuffers) { Select-AudioChoice 'Input buffer' 'Automatic' }
        Press 'Cancel'
    }
    Press 'New project'
    Choose-File 'Create an OpenLab project' $project
    $null = Wait-Node -Window OpenLab -Name 'Project created'
    $empty = Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
    if ($ProjectRate -and $ProjectRate -ne $empty.sample_rate) {
        Stop-App
        $empty.sample_rate = $ProjectRate
        [IO.File]::WriteAllText($manifest, ($empty | ConvertTo-Json -Depth 10))
        $script:app = Start-Process -FilePath $exe -ArgumentList ('"{0}"' -f $manifest) -PassThru
        $null = Wait-Node -Window OpenLab -Name 'Project opened'
    }
    $rate = [int]$empty.sample_rate
    if (!$SourceRate) { $SourceRate = $rate }
    $writer = [IO.BinaryWriter]::new([IO.File]::Open($source, [IO.FileMode]::CreateNew))
    try {
        $samples = 20 * $SourceRate
        $writer.Write([Text.Encoding]::ASCII.GetBytes('RIFF')); $writer.Write([int](36 + 2 * $samples))
        $writer.Write([Text.Encoding]::ASCII.GetBytes('WAVEfmt ')); $writer.Write([int]16)
        $writer.Write([int16]1); $writer.Write([int16]1); $writer.Write($SourceRate); $writer.Write([int](2 * $SourceRate))
        $writer.Write([int16]2); $writer.Write([int16]16)
        $writer.Write([Text.Encoding]::ASCII.GetBytes('data')); $writer.Write([int](2 * $samples))
        $tone = [IO.MemoryStream]::new()
        $sampleWriter = [IO.BinaryWriter]::new($tone)
        try {
            for ($i = 0; $i -lt $SourceRate; $i++) {
                $sampleWriter.Write([int16](4500 * [Math]::Sin(2 * [Math]::PI * 440 * $i / $SourceRate)))
            }
            $second = $tone.ToArray()
            for ($i = 0; $i -lt 20; $i++) { $writer.Write($second) }
        } finally { $sampleWriter.Dispose() }
    } finally { $writer.Dispose() }
    Press 'Import WAV'
    Choose-File 'Import WAV' $source
    $null = Wait-Node -Window OpenLab -Name 'WAV imported' -Prefix
    Press 'Save'
    $null = Wait-Node -Window OpenLab -Name 'Project saved'
    $initial = Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
    $backingAsset = $initial.assets.PSObject.Properties[$initial.tracks[0].clips[0].asset].Value
    if ($backingAsset.frames -ne (20 * $rate)) { throw 'The imported backing duration changed' }
    $mute = "Mute $($initial.tracks[0].name)"

    Press 'Play'
    $null = Wait-Node -Window OpenLab -Name 'Playing'
    Move-Playhead 6
    Start-Sleep -Milliseconds 350
    $null = Wait-Node -Window OpenLab -Name '00:06.' -Prefix
    Move-Playhead 1 -DragFrom 6
    Start-Sleep -Milliseconds 260
    $null = Wait-Node -Window OpenLab -Name '00:01.' -Prefix
    $playing = Read-Level 'Stereo'
    if ($playing -lt -24) { throw 'The backing tone did not play after the live seek' }

    Press 'Clip controls'
    Press '+3 dB'
    Start-Sleep -Milliseconds 350
    if ((Read-Level 'Stereo') -lt ($playing + 2.0)) { throw 'The live clip track gain edit did not affect output' }
    Press 'Add track'
    Press 'Audio track'
    $null = Wait-Node -Window OpenLab -Name 'Track added'
    if ((Read-Level 'Stereo') -lt -24) { throw 'The structural edit interrupted normal playback' }
    Press 'FX rack'
    Press 'Factory chains'
    Press 'midwxst'
    $null = Wait-Node -Window OpenLab -Name 'Digital Compressor'
    Press 'Undo'
    $null = Wait-Node -Window OpenLab -Name 'Edit undone'
    if ((Read-Level 'Stereo') -lt -24) { throw 'Playback stopped during FX edits' }
    Press 'Stop'
    $null = Wait-Node -Window OpenLab -Name 'Playback ended'
    Press 'Rewind'
    $null = Wait-Node -Window OpenLab -Name '00:00.000'
    Move-Playhead 2
    $null = Wait-Node -Window OpenLab -Name '00:02.' -Prefix

    if ($OpenTune) {
        $media = Join-Path $project 'Media'
        $before = @(Get-ChildItem -LiteralPath $media -Filter '*.wav').Count
        Enable-TestMonitoring
        $null = Wait-Node -Window OpenLab -Name 'Live OpenTune active'
        if ($LiveFx) {
            Press 'FX rack'
            Press 'Factory chains'
            Press 'Laroi Preset'
            $null = Wait-Node -Window OpenLab -Name "Live FX $([char]0xb7) 7 active"
            Press 'Bypass'
            $null = Wait-Node -Window OpenLab -Name "Live FX $([char]0xb7) 6 active"
            Press 'Enable'
            $null = Wait-Node -Window OpenLab -Name "Live FX $([char]0xb7) 7 active"
            Press 'Vocal pitch'
        }
        if ($LowBuffers) {
            $previewBuffers = (Wait-Node -Window OpenLab -Name 'Live buffers' -Prefix).Current.Name
            if ($previewBuffers -match 'unavailable') { throw "Preview reported $previewBuffers" }
            Write-Output "Preview $previewBuffers"
        }
        Set-MonitorCorrection 36
        if (@(Get-ChildItem -LiteralPath $media -Filter '*.wav').Count -ne $before) {
            throw 'Monitoring before Record created an audio file'
        }
    }
    Press 'Record'
    $null = Wait-Node -Window OpenLab -Name $recordingStatus
    if ($OpenTune) {
        $null = Wait-Node -Window OpenLab -Name '36% live correction'
        if ($LiveFx) {
            $null = Wait-Node -Window OpenLab -Name "Live FX $([char]0xb7) 7 active"
            Set-StudioToggle 'Monitor track FX' $false
            $null = Wait-Node -Window OpenLab -Name "Live FX $([char]0xb7) 0 active"
            $null = Wait-Node -Window OpenLab -Name '36% live correction'
            Set-StudioToggle 'Monitor track FX' $true
            $null = Wait-Node -Window OpenLab -Name "Live FX $([char]0xb7) 7 active"
        }
        if ($LowBuffers) {
            $recordBuffers = (Wait-Node -Window OpenLab -Name 'Live buffers' -Prefix).Current.Name
            if ($recordBuffers -ne $previewBuffers) { throw "Record changed the device periods. Preview: $previewBuffers. Record: $recordBuffers" }
            Write-Output "Record $recordBuffers"
        }
        Set-MonitorCorrection 0
        Set-MonitorCorrection 83
    }
    Start-Sleep -Milliseconds 420
    $backing = Read-Level 'Backing'
    if ($backing -lt -24) { throw 'The backing tone did not play during capture' }
    Set-StudioToggle $mute $true
    Start-Sleep -Milliseconds 760
    $muted = Read-Level 'Backing'
    if ($muted -gt ($backing - 10)) { throw 'Track mute did not quiet the backing during recording' }
    Press 'Mix console'
    $null = Wait-Node -Window OpenLab -Name 'Mute applies to backing playback until recording stops.'
    Set-StudioToggle $mute $false
    Start-Sleep -Milliseconds 360
    $restored = Read-Level 'Backing'
    if ($restored -lt ($backing - 1)) {
        throw "The backing did not return when unmuted in the console. Levels $backing / $muted / $restored."
    }
    Press 'Arrangement'
    $null = Wait-Node -Window OpenLab -Name 'Seek on timeline'
    Set-StudioToggle $mute $true
    if ($OpenTune) {
        Set-StudioToggle 'Live OpenTune' $false
        Set-StudioToggle 'Live OpenTune' $true
        $null = Wait-Node -Window OpenLab -Name '83% live correction'
    }
    Start-Sleep -Milliseconds 180
    Press 'Stop'
    $null = Wait-Node -Window OpenLab -Name 'Recording saved' -Prefix
    Press 'Save'
    $null = Wait-Node -Window OpenLab -Name 'Project saved'
    $doc = Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
    if ($doc.tracks.Count -ne 2 -or $doc.tracks[0].gain_db -ne 3 -or $doc.tracks[0].muted -or $doc.tracks[1].clips.Count -ne 1) {
        throw 'Live edits, temporary mute or recorded take were not persisted as expected'
    }
    $take = $doc.tracks[1].clips[0]
    if ($take.processed) { throw 'The monitor effect was incorrectly printed into the take' }
    if ($LiveFx -and ($doc.tracks[1].rack_name -ne 'Laroi Preset' -or @($doc.tracks[1].inserts | Where-Object enabled).Count -ne 7)) {
        throw 'Monitoring bypass changed the saved track rack'
    }
    $asset = $doc.assets.PSObject.Properties[$take.asset].Value
    if ([Math]::Abs($take.start / $rate - 2) -gt 0.05 -or $asset.frames -lt $rate) {
        throw 'The take is missing or misplaced'
    }
    $takeFile = Join-Path (Join-Path $project 'Media') "$($take.asset).wav"
    $header = [IO.BinaryReader]::new([IO.File]::OpenRead($takeFile))
    try {
        $header.BaseStream.Position = 22
        if ($InputDevice -and $header.ReadInt16() -ne 1) { throw 'Selected mono input did not produce a mono WAV' }
        $header.BaseStream.Position = 24
        if ($header.ReadInt32() -ne $rate) { throw 'The take was not stored at the project sample rate' }
    } finally { $header.Dispose() }
    "Input fixture: $SourceRate Hz. Project and recorded take: $rate Hz. Captured $($asset.frames) frames."
    "Backing before mute: $backing dBFS. During mute: $muted dBFS."
    if ($OpenTune) {
        $emptyPath = Join-Path $dir 'Monitor Only.openlab'
        Press 'New project'
        Choose-File 'Create an OpenLab project' $emptyPath
        $null = Wait-Node -Window OpenLab -Name 'Project created'
        Press 'Record'
        $null = Wait-Node -Window OpenLab -Name $recordingStatus
        Enable-TestMonitoring
        $null = Wait-Node -Window OpenLab -Name '100% live correction'
        Start-Sleep -Milliseconds 450
        Press 'Stop'
        $null = Wait-Node -Window OpenLab -Name 'Recording saved' -Prefix
        Press 'Save'
        $null = Wait-Node -Window OpenLab -Name 'Project saved'
        $song = Get-Content -LiteralPath (Join-Path $emptyPath 'Project.openlab') -Raw | ConvertFrom-Json
        if ($song.tracks.Count -ne 1 -or $song.tracks[0].clips.Count -ne 1 -or $song.tracks[0].clips[0].processed) {
            throw 'Recording without backing did not produce a single dry clip'
        }
        Write-Output 'Live OpenTune responded before Record, followed amount changes during a take, and enabled mid-take on an empty arrangement'
    }
} catch {
    Write-Host $_.ScriptStackTrace
    throw
} finally { Stop-App }
"Live transport smoke passed. Artifacts are in $dir"
