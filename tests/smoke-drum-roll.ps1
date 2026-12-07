param(
    [string]$Executable = (Join-Path $PSScriptRoot '../target/release/openlab.exe'),
    [string]$Artifacts = (Join-Path $env:LOCALAPPDATA ('OpenLab/qa/drum-roll-' + [Guid]::NewGuid())),
    [switch]$Screenshot
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'studio-ui.ps1')
$exe = (Resolve-Path -LiteralPath $Executable).Path
$dir = (New-Item -ItemType Directory -Path $Artifacts).FullName
$env:OPENLAB_PREFERENCES_DIR = Join-Path $dir 'Preferences'
$project = Join-Path $dir 'Roll.openlab'
$manifest = Join-Path $project 'Project.openlab'

Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class DrumRollNative {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extraInfo);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr wnd, IntPtr dc, uint flags);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr wnd, out Rect rect);
    public struct Rect { public int left, top, right, bottom; }
}
'@

function Foreground-Studio {
    $handle = [DrumRollNative]::GetForegroundWindow()
    $owner = [uint32]0
    $null = [DrumRollNative]::GetWindowThreadProcessId($handle, [ref]$owner)
    if ($owner -ne $script:app.Id) { throw 'The test window must have focus' }
    return $handle
}

function Send-StudioKeys([string]$Keys) {
    $null = Foreground-Studio
    [Windows.Forms.SendKeys]::SendWait($Keys)
    Start-Sleep -Milliseconds 150
}

function Move-StudioPointer([double]$X, [double]$Y, [double]$ToX = $X, [double]$ToY = $Y) {
    $null = Foreground-Studio
    [Windows.Forms.Cursor]::Position = [Drawing.Point]::new([int]$X,[int]$Y)
    Start-Sleep -Milliseconds 90
    [DrumRollNative]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    try {
        Start-Sleep -Milliseconds 85
        if ($X -ne $ToX -or $Y -ne $ToY) {
            [Windows.Forms.Cursor]::Position = [Drawing.Point]::new([int](($X+$ToX)/2),[int](($Y+$ToY)/2))
            Start-Sleep -Milliseconds 85
            [Windows.Forms.Cursor]::Position = [Drawing.Point]::new([int]$ToX,[int]$ToY)
            Start-Sleep -Milliseconds 100
        }
    } finally { [DrumRollNative]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero) }
    Start-Sleep -Milliseconds 125
}

function Read-Project {
    $before = (Get-Item -LiteralPath $manifest).LastWriteTimeUtc
    Press 'Save'
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while ((Get-Item -LiteralPath $manifest).LastWriteTimeUtc -eq $before) {
        if ($timer.ElapsedMilliseconds -ge 1600) { throw 'The project was not saved' }
        Start-Sleep -Milliseconds 35
    }
    return Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
}

function Save-RollScreenshot {
    if (!$Screenshot) { return }
    $script:app.Refresh()
    $window = $script:app.MainWindowHandle
    $r = New-Object DrumRollNative+Rect
    if (!([DrumRollNative]::GetClientRect($window, [ref]$r))) { throw 'Missing window' }
    $bitmap = [Drawing.Bitmap]::new($r.right,$r.bottom)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    $dc = $graphics.GetHdc()
    try { if (!([DrumRollNative]::PrintWindow($window,$dc,3))) { throw 'Could not capture the roll' } }
    finally { $graphics.ReleaseHdc($dc); $graphics.Dispose() }
    try { $bitmap.Save((Join-Path $dir 'drum-piano-roll.png'),[Drawing.Imaging.ImageFormat]::Png) }
    finally { $bitmap.Dispose() }
}

$clipboard = [Windows.Forms.Clipboard]::GetDataObject()
$script:app = Start-Process -FilePath $exe -PassThru
try {
    Press 'New project'
    Choose-File 'Create an OpenLab project' $project
    $null = Wait-Node -Window OpenLab -Name 'Project created'
    Press 'Add track'
    Press 'Drum track'
    Press 'Piano roll for Kick'
    $null = Wait-Node -Window OpenLab -Name 'Drum piano roll grid'
    Start-Sleep -Milliseconds 400
    $grid = (Wait-Node -Window OpenLab -Name 'Drum piano roll grid').Current.BoundingRectangle
    $scale = [DrumRollNative]::GetDpiForWindow((Foreground-Studio)) / 96.0
    $left = $grid.Left + 58 * $scale
    $top = $grid.Top + 26 * $scale
    $step = ($grid.Right - $left) / 32
    $row = 15 * $scale
    $rate = (Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json).sample_rate
    $frames = [Math]::Floor($rate * 60 / (120 * 4))

    Move-StudioPointer ($left + 0.45 * $step) ($top + 12.5 * $row)
    Move-StudioPointer ($left + 8.47 * $step) ($top + 5.5 * $row)
    $song = Read-Project
    $notes = $song.tracks[0].notes
    if ($notes.Count -ne 2 -or $notes[0].key -ne 36 -or $notes[0].drum_pitch -ne 60 -or
        $notes[1].drum_pitch -ne 67 -or $notes[1].start -ne (8 * $frames)) {
        throw ("The roll placed unexpected notes. Grid $grid. " + ($notes | ConvertTo-Json -Compress))
    }

    Move-StudioPointer ($left + 8.40 * $step) ($top + 5.5 * $row) ($left + 10.40 * $step) ($top + 0.5 * $row)
    Move-StudioPointer ($left + 11 * $step - 3 * $scale) ($top + 0.5 * $row) ($left + 13 * $step - 3 * $scale) ($top + 0.5 * $row)
    Move-StudioPointer ($left + 10 * $step + 2 * $scale) ($grid.Bottom - 48 * $scale)
    $song = Read-Project
    $note = $song.tracks[0].notes[1]
    if ($note.start -ne (10 * $frames) -or $note.drum_pitch -ne 72 -or
        $note.frames -ne (3 * $frames) -or [Math]::Abs($note.velocity - 64) -gt 3) {
        throw ("The note move, resize, or velocity edit was not applied. " + ($note | ConvertTo-Json -Compress))
    }

    Send-StudioKeys '^c'
    Move-StudioPointer ($left + 14 * $step + 1 * $scale) ($grid.Top + 12 * $scale)
    Send-StudioKeys '^v'
    $song = Read-Project
    if ($song.tracks[0].notes.Count -ne 3 -or $song.tracks[0].notes[2].start -ne (14 * $frames)) {
        throw 'Copy and paste did not create the expected note'
    }
    Send-StudioKeys '{DELETE}'
    $cleared = Read-Project
    if ($cleared.tracks.Count -ne 1 -or $cleared.tracks[0].notes.Count -ne 2) {
        throw 'Delete should remove the selected note from the roll'
    }
    Send-StudioKeys '^z'
    $null = Wait-Node -Window OpenLab -Name 'Edit undone'
    if ((Read-Project).tracks[0].notes.Count -ne 3) { throw 'Undo did not restore the piano-roll note' }
    Save-RollScreenshot
    Press 'Back to drum rack'
    $mix = Join-Path $dir 'Roll.wav'
    Press 'Export WAV'
    Choose-File 'Export stereo WAV' $mix
    $null = Wait-Node -Window OpenLab -Name 'WAV exported' -Prefix
    if ((Get-Item -LiteralPath $mix).Length -lt 80000) { throw 'The pitched drum mix is missing audio' }
} catch { Write-Host $_.ScriptStackTrace; throw } finally {
    Stop-App
    if ([Windows.Forms.Clipboard]::GetText().StartsWith('OpenLab drum notes')) {
        if ($clipboard) { [Windows.Forms.Clipboard]::SetDataObject($clipboard, $true) }
        else { [Windows.Forms.Clipboard]::Clear() }
    }
}
"Drum piano roll smoke passed. Artifacts are in $dir"
