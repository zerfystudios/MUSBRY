param(
    [string]$Executable = (Join-Path $PSScriptRoot '../target/release/openlab.exe'),
    [string]$Artifacts = (Join-Path $env:LOCALAPPDATA ('OpenLab/qa/arrangement-edits-' + [Guid]::NewGuid()))
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'studio-ui.ps1')
$exe = (Resolve-Path -LiteralPath $Executable).Path
$dir = (New-Item -ItemType Directory -Path $Artifacts).FullName
$env:OPENLAB_PREFERENCES_DIR = Join-Path $dir 'Preferences'
$project = Join-Path $dir 'Arrangement Edits.openlab'
$manifest = Join-Path $project 'Project.openlab'
$source = Join-Path $dir 'Lead fixture.wav'

Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class ArrangementEditPointer {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extraInfo);
}
'@

function Get-ForegroundStudio {
    $window = [ArrangementEditPointer]::GetForegroundWindow()
    $owner = [uint32]0
    $null = [ArrangementEditPointer]::GetWindowThreadProcessId($window, [ref]$owner)
    if ($owner -ne $script:app.Id) { throw 'The test window must have focus' }
    return $window
}

function Send-Shortcut([string]$Keys) {
    $null = Get-ForegroundStudio
    [Windows.Forms.SendKeys]::SendWait($Keys)
}

function Move-Pointer([Drawing.Point]$From, [Drawing.Point]$To = $From) {
    $null = Get-ForegroundStudio
    [Windows.Forms.Cursor]::Position = $From
    Start-Sleep -Milliseconds 100
    [ArrangementEditPointer]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    try {
        Start-Sleep -Milliseconds 85
        if ($From -ne $To) {
            [Windows.Forms.Cursor]::Position = [Drawing.Point]::new(
                [int](($From.X + $To.X) / 2), [int](($From.Y + $To.Y) / 2))
            Start-Sleep -Milliseconds 85
            [Windows.Forms.Cursor]::Position = $To
            Start-Sleep -Milliseconds 100
        }
    } finally { [ArrangementEditPointer]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero) }
    Start-Sleep -Milliseconds 120
}

function Save-Manifest {
    $previousWrite = (Get-Item -LiteralPath $manifest).LastWriteTimeUtc
    Press 'Save'
    $null = Wait-Node -Window OpenLab -Name 'Project saved'
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while ((Get-Item -LiteralPath $manifest).LastWriteTimeUtc -eq $previousWrite) {
        if ($timer.ElapsedMilliseconds -ge 1500) { throw 'The manifest was not saved' }
        Start-Sleep -Milliseconds 35
    }
    return Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
}

$writer = [IO.BinaryWriter]::new([IO.File]::Open($source, [IO.FileMode]::CreateNew))
try {
    $rate = 44100
    $bytes = 4 * $rate
    $writer.Write([Text.Encoding]::ASCII.GetBytes('RIFF')); $writer.Write([int](36 + $bytes))
    $writer.Write([Text.Encoding]::ASCII.GetBytes('WAVEfmt ')); $writer.Write([int]16)
    $writer.Write([int16]1); $writer.Write([int16]1); $writer.Write([int]$rate)
    $writer.Write([int](2 * $rate)); $writer.Write([int16]2); $writer.Write([int16]16)
    $writer.Write([Text.Encoding]::ASCII.GetBytes('data')); $writer.Write([int]$bytes)
    $writer.Write([byte[]]::new($bytes))
} finally { $writer.Dispose() }

$script:app = Start-Process -FilePath $exe -PassThru
try {
    Press 'New project'
    Choose-File 'Create an OpenLab project' $project
    $null = Wait-Node -Window OpenLab -Name 'Project created'
    Press 'Import WAV'
    Choose-File 'Import WAV' $source
    $null = Wait-Node -Window OpenLab -Name 'WAV imported'
    Press 'Add track'
    Press 'Audio track'
    $null = Wait-Node -Window OpenLab -Name 'Audio 2'
    Press 'Add track'
    Press 'Bus'
    $null = Wait-Node -Window OpenLab -Name 'Bus 3'
    $original = Save-Manifest
    $clip = $original.tracks[0].clips[0]
    $destination = $original.tracks[1].id
    $ruler = (Wait-Node -Window OpenLab -Name 'Seek on timeline').Current.BoundingRectangle
    $scale = [ArrangementEditPointer]::GetDpiForWindow((Get-ForegroundStudio)) / 96.0
    $x = [int]($ruler.Left + 26 * $scale)
    $leadY = [int]($ruler.Bottom + 38 * $scale)
    $audioY = [int]($ruler.Bottom + 113 * $scale)
    $busY = [int]($ruler.Bottom + 188 * $scale)
    $origin = [Drawing.Point]::new($x, $leadY)
    $sameTime = [Drawing.Point]::new($x, $audioY)

    Move-Pointer $origin ([Drawing.Point]::new($x, $busY))
    if ((Save-Manifest).revision -ne $original.revision) { throw 'Dropping audio onto a bus changed the project' }

    Move-Pointer $origin ([Drawing.Point]::new(($x + [int](48 * $scale)), $audioY))
    $moved = Save-Manifest
    if ($moved.tracks[0].clips.Count -ne 0 -or $moved.tracks[1].clips.Count -ne 1 -or
        $moved.tracks[1].clips[0].id -ne $clip.id -or
        [Math]::Abs($moved.tracks[1].clips[0].start / $moved.sample_rate - 1) -gt 0.06) {
        throw 'The clip did not move to the destination at the expected time'
    }
    Send-Shortcut '^z'
    $null = Wait-Node -Window OpenLab -Name 'Edit undone'
    $undone = Save-Manifest
    if ($undone.tracks[0].clips[0].id -ne $clip.id -or $undone.tracks[1].clips.Count -ne 0) {
        throw 'Ctrl+Z did not move the clip back'
    }

    Move-Pointer $origin $sameTime
    $moved = Save-Manifest
    if ($moved.tracks[1].clips[0].id -ne $clip.id -or $moved.tracks[1].clips[0].start -ne $clip.start) {
        throw 'A straight vertical drag should keep the clip at its original time'
    }
    Send-Shortcut '{DELETE}'
    if ((Save-Manifest).tracks.Count -ne 3) { throw 'Delete removed a track while its clip was selected' }

    $header = (Wait-Node -Window OpenLab -Name 'Audio 2').Current.BoundingRectangle
    Move-Pointer ([Drawing.Point]::new([int]($header.Left + $header.Width / 2), [int]($header.Top + $header.Height / 2)))
    Send-Shortcut '{DELETE}'
    $null = Wait-Node -Window OpenLab -Name 'Track deleted'
    $deleted = Save-Manifest
    if ($deleted.tracks.Count -ne 2 -or $destination -in $deleted.tracks.id -or
        !(Test-Path -LiteralPath (Join-Path $project "Media/$($clip.asset).wav"))) {
        throw 'Delete did not remove only the track and its arrangement contents'
    }
    Send-Shortcut '^z'
    $null = Wait-Node -Window OpenLab -Name 'Edit undone'
    $restored = Save-Manifest
    if ($restored.tracks[1].id -ne $destination -or $restored.tracks[1].clips[0].id -ne $clip.id) {
        throw 'Ctrl+Z did not restore the deleted track and clip'
    }
    Send-Shortcut '^+z'
    $null = Wait-Node -Window OpenLab -Name 'Edit redone'
    if ((Save-Manifest).tracks.Count -ne 2) { throw 'Redo did not remove the track again' }
} catch {
    Write-Host $_.ScriptStackTrace
    throw
} finally { Stop-App }
"Arrangement edit smoke passed. Artifacts are in $dir"
