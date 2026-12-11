param(
    [string]$Executable = (Join-Path $PSScriptRoot '../target/release/openlab.exe'),
    [string]$Artifacts = (Join-Path $env:LOCALAPPDATA ('OpenLab/qa/arrangement-edits-' + [Guid]::NewGuid())),
    [switch]$TrackTools,
    [switch]$ClipClipboard,
    [switch]$VocalEdits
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
    [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extraInfo);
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

function Move-Pointer([Drawing.Point]$From, [Drawing.Point]$To = $From, [switch]$Secondary, [switch]$Control) {
    $null = Get-ForegroundStudio
    [Windows.Forms.Cursor]::Position = $From
    Start-Sleep -Milliseconds 100
    $down = if ($Secondary) { 8 } else { 2 }
    $up = if ($Secondary) { 16 } else { 4 }
    if ($Control) {
        [ArrangementEditPointer]::keybd_event(0x11, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 70
    }
    try {
        [ArrangementEditPointer]::mouse_event($down, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 85
        if ($From -ne $To) {
            [Windows.Forms.Cursor]::Position = [Drawing.Point]::new(
                [int](($From.X + $To.X) / 2), [int](($From.Y + $To.Y) / 2))
            Start-Sleep -Milliseconds 85
            [Windows.Forms.Cursor]::Position = $To
            Start-Sleep -Milliseconds 100
        }
    } finally {
        [ArrangementEditPointer]::mouse_event($up, 0, 0, 0, [UIntPtr]::Zero)
        if ($Control) {
            Start-Sleep -Milliseconds 70
            [ArrangementEditPointer]::keybd_event(0x11, 0, 2, [UIntPtr]::Zero)
        }
    }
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

$clipboard = if ($TrackTools -or $ClipClipboard) { [Windows.Forms.Clipboard]::GetDataObject() }
$script:app = Start-Process -FilePath $exe -PassThru
try {
    Press 'New project'
    Choose-File 'Create an OpenLab project' $project
    $null = Wait-Node -Window OpenLab -Name 'Project created'
    Press 'Import WAV'
    Choose-File 'Import WAV' $source
    $null = Wait-Node -Window OpenLab -Name 'WAV imported' -Prefix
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

    if ($VocalEdits) {
        $originalWav = Join-Path $project "Media/$($clip.asset).wav"
        $originalHash = (Get-FileHash -LiteralPath $originalWav).Hash
        Move-Pointer $origin -Secondary
        Press 'Denoise'
        $null = Wait-Node -Window OpenLab -Name 'Denoise applied'
        $cleaned = Save-Manifest
        $region = $cleaned.tracks[0].clips[0]
        if ($region.id -ne $clip.id -or $region.asset -ne $clip.asset -or $region.start -ne $clip.start -or
            !$region.denoised.asset -or $region.denoised.asset -eq $clip.asset -or
            !(Test-Path -LiteralPath (Join-Path $project "Media/$($region.denoised.asset).wav")) -or
            (Get-FileHash -LiteralPath $originalWav).Hash -ne $originalHash) {
            throw 'Denoise did not preserve the original take and timeline position'
        }
        Send-Shortcut '^z'
        $null = Wait-Node -Window OpenLab -Name 'Edit undone'
        if ((Save-Manifest).tracks[0].clips[0].denoised) { throw 'Undo did not restore the original source' }
        Send-Shortcut '^+z'
        $null = Wait-Node -Window OpenLab -Name 'Edit redone'
        if ((Save-Manifest).tracks[0].clips[0].denoised.asset -ne $region.denoised.asset) {
            throw 'Redo did not restore the cleaned source'
        }

        $header = (Wait-Node -Window OpenLab -Name 'Audio 2').Current.BoundingRectangle
        $namePoint = [Drawing.Point]::new([int]($header.Left + $header.Width / 2), [int]($header.Top + $header.Height / 2))
        Move-Pointer $namePoint -Secondary
        Press 'Rename track'
        $null = Wait-Node -Window OpenLab -Name 'Track name' -TextEntry
        Send-Shortcut '^a'
        Send-Shortcut 'Vocal Doubles'
        Send-Shortcut '{ENTER}'
        $null = Wait-Node -Window OpenLab -Name 'Track renamed'
        $renamed = Save-Manifest
        if ($renamed.tracks[1].name -ne 'Vocal Doubles' -or $renamed.tracks[1].id -ne $destination) {
            throw 'Renaming did not update the same track in the saved project'
        }
        $header = (Wait-Node -Window OpenLab -Name 'Vocal Doubles').Current.BoundingRectangle
        Move-Pointer ([Drawing.Point]::new([int]($header.Left + $header.Width / 2), [int]($header.Top + $header.Height / 2)))
        Send-Shortcut '{F2}'
        $null = Wait-Node -Window OpenLab -Name 'Track name' -TextEntry
        Send-Shortcut '^a'
        Send-Shortcut 'Cancelled'
        Send-Shortcut '{ESC}'
        if ((Save-Manifest).tracks[1].name -ne 'Vocal Doubles') { throw 'Escape should cancel renaming' }
        Send-Shortcut '^z'
        $null = Wait-Node -Window OpenLab -Name 'Edit undone'
        if ((Save-Manifest).tracks[1].name -ne 'Audio 2') { throw 'Undo did not restore the track name' }
    }

    if ($ClipClipboard) {
        Move-Pointer $origin
        Send-Shortcut '^c'
        $null = Wait-Node -Window OpenLab -Name 'Clip copied'
        Move-Pointer $sameTime
        Move-Pointer ([Drawing.Point]::new([int]($ruler.Left + 3 * 48 * $scale + 1), [int]($ruler.Top + $ruler.Height / 2)))
        Send-Shortcut '^v'
        $null = Wait-Node -Window OpenLab -Name 'Clip pasted'
        $keyboard = Save-Manifest
        $pastedClip = $keyboard.tracks[1].clips[0]
        if ($keyboard.tracks[0].clips.Count -ne 1 -or $keyboard.tracks[1].clips.Count -ne 1 -or
            $pastedClip.id -eq $clip.id -or $pastedClip.asset -ne $clip.asset -or
            [Math]::Abs($pastedClip.start / $keyboard.sample_rate - 3) -gt 0.05) {
            throw 'Keyboard paste did not place a new clip at the playhead on Audio 2'
        }
        Send-Shortcut '^z'
        $null = Wait-Node -Window OpenLab -Name 'Edit undone'
        if ((Save-Manifest).tracks[1].clips.Count -ne 0) { throw 'Undo did not remove the pasted clip' }
        Send-Shortcut '^+z'
        $null = Wait-Node -Window OpenLab -Name 'Edit redone'
        if ((Save-Manifest).tracks[1].clips[0].id -ne $pastedClip.id) { throw 'Redo did not restore the pasted clip' }
        Send-Shortcut '^z'
        $null = Wait-Node -Window OpenLab -Name 'Edit undone'

        Move-Pointer $origin -Secondary
        Press 'Copy clip'
        $null = Wait-Node -Window OpenLab -Name 'Clip copied'
        Move-Pointer ([Drawing.Point]::new([int]($ruler.Left + 5 * 48 * $scale + 1), $audioY)) -Secondary
        Press 'Paste clip here'
        $null = Wait-Node -Window OpenLab -Name 'Clip pasted'
        $context = Save-Manifest
        $pastedClip = $context.tracks[1].clips[0]
        if ($context.tracks[1].clips.Count -ne 1 -or $pastedClip.asset -ne $clip.asset -or
            [Math]::Abs($pastedClip.start / $context.sample_rate - 5) -gt 0.05) {
            throw 'Context paste used the playhead instead of the clicked lane position'
        }
        $header = (Wait-Node -Window OpenLab -Name 'Audio 2').Current.BoundingRectangle
        Move-Pointer ([Drawing.Point]::new([int]($header.Left + $header.Width / 2), [int]($header.Top + $header.Height / 2))) -Secondary
        Press 'Duplicate track'
        $null = Wait-Node -Window OpenLab -Name 'Track duplicated'
        $duplicated = Save-Manifest
        $copy = $duplicated.tracks[2]
        if ($duplicated.tracks.Count -ne 4 -or $copy.name -ne 'Audio 2 copy' -or $copy.id -eq $destination -or
            $copy.clips[0].id -eq $pastedClip.id -or $copy.clips[0].asset -ne $clip.asset -or
            $copy.clips[0].start -ne $pastedClip.start -or [Windows.Forms.Clipboard]::GetText() -notlike 'OpenLab clip *') {
            throw 'Header duplication did not preserve timing and media, or it replaced the clip clipboard'
        }
        Send-Shortcut '^z'
        $null = Wait-Node -Window OpenLab -Name 'Edit undone'
        if ((Save-Manifest).tracks.Count -ne 3) { throw 'Undo did not remove the duplicate track' }

        $otherClip = [Drawing.Point]::new([int]($ruler.Left + 5.5 * 48 * $scale), $audioY)
        Move-Pointer $origin
        Move-Pointer $otherClip -Control
        $null = Wait-Node -Window OpenLab -Name '2 clips selected'
        $shift = [int](48 * $scale)
        $shiftedOrigin = [Drawing.Point]::new($origin.X + $shift, $leadY)
        $shiftedOther = [Drawing.Point]::new($otherClip.X + $shift, $audioY)
        Move-Pointer $origin $shiftedOrigin
        $groupMoved = Save-Manifest
        $left = $groupMoved.tracks[0].clips[0]
        $right = $groupMoved.tracks[1].clips[0]
        $spacing = $pastedClip.start - $clip.start
        if ($left.id -ne $clip.id -or $right.id -ne $pastedClip.id -or
            $right.start - $left.start -ne $spacing -or
            [Math]::Abs($left.start / $groupMoved.sample_rate - 1) -gt 0.06) {
            throw 'Group dragging failed to move both clips by the same amount'
        }

        Move-Pointer $shiftedOther -Control
        Move-Pointer $shiftedOther -Control
        Send-Shortcut '^c'
        $null = Wait-Node -Window OpenLab -Name 'Clips copied'
        Move-Pointer ([Drawing.Point]::new([int]($ruler.Left + 4 * 48 * $scale + 1), [int]($ruler.Top + $ruler.Height / 2)))
        Send-Shortcut '^v'
        $null = Wait-Node -Window OpenLab -Name 'Clips pasted'
        $keyboard = Save-Manifest
        $keyboardLeft = $keyboard.tracks[0].clips[1]
        $keyboardRight = $keyboard.tracks[1].clips[1]
        if ($keyboardLeft.id -eq $left.id -or $keyboardRight.id -eq $right.id -or
            $keyboardRight.start - $keyboardLeft.start -ne $spacing -or
            [Math]::Abs($keyboardLeft.start / $keyboard.sample_rate - 4) -gt 0.05) {
            throw 'Keyboard group paste did not keep the lane offsets and spacing at the playhead'
        }
        Send-Shortcut '{DELETE}'
        $null = Wait-Node -Window OpenLab -Name 'Clips deleted'
        $deletedGroup = Save-Manifest
        if ($deletedGroup.tracks.Count -ne 3 -or $deletedGroup.tracks[0].clips.id -ne $left.id -or
            $deletedGroup.tracks[1].clips.id -ne $right.id) {
            throw 'Delete did not remove exactly the selected group'
        }
        Send-Shortcut '^z'
        $null = Wait-Node -Window OpenLab -Name 'Edit undone'
        $restoredGroup = Save-Manifest
        if ($restoredGroup.tracks[0].clips[1].id -ne $keyboardLeft.id -or
            $restoredGroup.tracks[1].clips[1].id -ne $keyboardRight.id) {
            throw 'One undo did not restore both deleted clips'
        }
        Send-Shortcut '^z'
        $null = Wait-Node -Window OpenLab -Name 'Edit undone'
        if ((Save-Manifest).tracks[0].clips.Count -ne 1) { throw 'Undo did not remove the group paste' }

        Move-Pointer $shiftedOrigin
        Move-Pointer $shiftedOther -Control
        Move-Pointer $shiftedOther -Control
        Send-Shortcut '^c'
        $null = Wait-Node -Window OpenLab -Name 'Clip copied'
        Move-Pointer $shiftedOther -Control
        Move-Pointer $shiftedOrigin -Secondary
        Press 'Copy selected clips'
        $null = Wait-Node -Window OpenLab -Name 'Clips copied'
        Move-Pointer ([Drawing.Point]::new([int]($ruler.Left + 5 * 48 * $scale + 1), $leadY)) -Secondary
        Press 'Paste clips here'
        $null = Wait-Node -Window OpenLab -Name 'Clips pasted'
        $context = Save-Manifest
        if ($context.tracks[1].clips[1].start - $context.tracks[0].clips[1].start -ne $spacing -or
            [Math]::Abs($context.tracks[0].clips[1].start / $context.sample_rate - 5) -gt 0.05) {
            throw 'Context group paste did not use the clicked position while keeping clip spacing'
        }
        Send-Shortcut '^z'
        $null = Wait-Node -Window OpenLab -Name 'Edit undone'
        Send-Shortcut '^z'
        $null = Wait-Node -Window OpenLab -Name 'Edit undone'
        $unmovedGroup = Save-Manifest
        if ($unmovedGroup.tracks[0].clips[0].start -ne $clip.start -or
            $unmovedGroup.tracks[1].clips[0].start -ne $pastedClip.start) {
            throw 'One undo did not return both dragged clips to their original positions'
        }
        Send-Shortcut '^z'
        $restored = Save-Manifest
        if ($restored.tracks[1].clips.Count -ne 0 -or $restored.tracks[0].clips[0].id -ne $clip.id) {
            throw 'The clipboard edits did not undo independently'
        }
    }

    $beforeInvalidDrop = (Save-Manifest).revision
    Move-Pointer $origin ([Drawing.Point]::new($x, $busY))
    if ((Save-Manifest).revision -ne $beforeInvalidDrop) { throw 'Dropping audio onto a bus changed the project' }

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
    $null = Wait-Node -Window OpenLab -Name 'Clip deleted'
    $deletedClip = Save-Manifest
    if ($deletedClip.tracks.Count -ne 3 -or $deletedClip.tracks[1].clips.Count -ne 0) {
        throw 'Delete did not remove only the selected clip'
    }
    Send-Shortcut '^z'
    $null = Wait-Node -Window OpenLab -Name 'Edit undone'
    if ((Save-Manifest).tracks[1].clips[0].id -ne $clip.id) { throw 'Undo did not restore the deleted clip' }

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

    if ($TrackTools) {
        Send-Shortcut '^z'
        $null = Wait-Node -Window OpenLab -Name 'Edit undone'
        $header = (Wait-Node -Window OpenLab -Name 'Audio 2').Current.BoundingRectangle
        Move-Pointer ([Drawing.Point]::new([int]($header.Left + $header.Width / 2), [int]($header.Top + $header.Height / 2)))
        Send-Shortcut '^c'
        $null = Wait-Node -Window OpenLab -Name 'Track copied'
        Send-Shortcut '^v'
        $null = Wait-Node -Window OpenLab -Name 'Track pasted'
        $pasted = Save-Manifest
        $copy = $pasted.tracks[2]
        if ($pasted.tracks.Count -ne 4 -or $copy.name -ne 'Audio 2 copy' -or
            $copy.clips[0].asset -ne $clip.asset -or $copy.clips[0].id -eq $clip.id) {
            throw 'The pasted track did not get its own clip with shared source media'
        }

        $header = (Wait-Node -Window OpenLab -Name 'Audio 2 copy').Current.BoundingRectangle
        $from = [Drawing.Point]::new([int]($header.Left + $header.Width / 2), [int]($header.Top + $header.Height / 2))
        Move-Pointer $from ([Drawing.Point]::new($from.X, [int]($ruler.Bottom + 10 * $scale)))
        if ((Save-Manifest).tracks[0].id -ne $copy.id) { throw 'Dragging the header did not move the pasted track above the original' }

        Move-Pointer $origin
        Press 'Clip controls'
        $paint = (Wait-Node -Window OpenLab -Name 'Paint repeats').Current.BoundingRectangle
        Move-Pointer ([Drawing.Point]::new([int]($paint.Left + $paint.Width / 2), [int]($paint.Top + $paint.Height / 2)))
        $through = [Drawing.Point]::new([int]($ruler.Left + 7.2 * 48 * $scale), $leadY)
        Move-Pointer $origin $through -Secondary
        $painted = Save-Manifest
        $afterPaint = $painted.tracks[0].clips
        $expected = @(0, (2 * $painted.sample_rate), (4 * $painted.sample_rate), (6 * $painted.sample_rate))
        if (($afterPaint.start -join ',') -ne ($expected -join ',') -or
            $painted.tracks[2].clips.Count -ne 1) {
            throw ('Right-drag did not paint contiguous repeats. ' + ($afterPaint.start -join ','))
        }
        Send-Shortcut '^z'
        $null = Wait-Node -Window OpenLab -Name 'Edit undone'
        if ((Save-Manifest).tracks[0].clips.Count -ne 1) { throw 'Undo did not remove the whole brush stroke' }
        Press 'Clip controls'

        Press 'Add track'
        Press 'Drum track'
        $null = Wait-Node -Window OpenLab -Name 'Kick step 16'
        Start-Sleep -Milliseconds 400
        $rack = (Wait-Node -Window OpenLab -Name 'Drum sequencer').Current.BoundingRectangle
        $grip = [Drawing.Point]::new([int]($rack.Right - 3 * $scale), [int]($rack.Bottom - 3 * $scale))
        if ($rack.Width -lt 300 -or $rack.Height -lt 120) { throw "Invalid drum rack bounds $rack" }
        Move-Pointer $grip ([Drawing.Point]::new([int]($grip.X + 440 * $scale), $grip.Y))
        Press 'Kick bar 2 step 1'
        $wide = Save-Manifest
        $drum = $wide.tracks[-1]
        $bar = [Math]::Floor($wide.sample_rate * 60 / (120 * 4)) * 16
        if ($drum.notes.Count -ne 1 -or $drum.notes[0].start -ne $bar) {
            throw 'The step revealed by resizing did not land in the next bar'
        }
    }
} catch {
    Write-Host $_.ScriptStackTrace
    throw
} finally {
    Stop-App
    if (($TrackTools -or $ClipClipboard) -and [Windows.Forms.Clipboard]::GetText() -match '^OpenLab (track|clip) ') {
        if ($clipboard) { [Windows.Forms.Clipboard]::SetDataObject($clipboard, $true) }
        else { [Windows.Forms.Clipboard]::Clear() }
    }
}
"Arrangement edit smoke passed. Artifacts are in $dir"
