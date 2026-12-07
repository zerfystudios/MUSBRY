param(
    [string]$Executable = (Join-Path $PSScriptRoot '../target/release/openlab.exe'),
    [string]$Artifacts = (Join-Path $env:LOCALAPPDATA ('OpenLab/qa/project-identity-' + [Guid]::NewGuid()))
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'studio-ui.ps1')
$exe = (Resolve-Path -LiteralPath $Executable).Path
$null = New-Item -ItemType Directory -Path $Artifacts
$artifacts = (Resolve-Path -LiteralPath $Artifacts).Path
$env:OPENLAB_PREFERENCES_DIR = Join-Path $artifacts 'Preferences'
$projectPath = Join-Path $artifacts 'Project Identity.openlab'
$manifest = Join-Path $projectPath 'Project.openlab'
$first = Join-Path $artifacts 'First arrangement.wav'
$second = Join-Path $artifacts 'Second arrangement.wav'

Add-Type -TypeDefinition @'
using System;
using System.IO;

public static class IdentityFixture {
    private const double Tau = 2 * Math.PI;

    private static double Frequency(int midi) {
        return 440 * Math.Pow(2, (midi - 69) / 12.0);
    }

    public static void Write(string path, int rate, int bpm, int root, bool minor) {
        double period = 60.0 / bpm;
        int frames = (int)((period * 20 + 0.27) * rate);
        int[][] chords = minor
            ? new[] { new[] {0, 3, 7}, new[] {8, 12, 15}, new[] {5, 8, 12}, new[] {7, 10, 14}, new[] {0, 3, 7} }
            : new[] { new[] {0, 4, 7}, new[] {5, 9, 12}, new[] {2, 5, 9}, new[] {7, 11, 14}, new[] {0, 4, 7} };
        uint noise = 0x66faab32;
        using (var wav = new BinaryWriter(File.Create(path))) {
            wav.Write(0x46464952); // RIFF
            wav.Write(36 + frames * 4);
            wav.Write(0x45564157); // WAVE
            wav.Write(0x20746d66); // fmt
            wav.Write(16);
            wav.Write((short)1);
            wav.Write((short)2);
            wav.Write(rate);
            wav.Write(rate * 4);
            wav.Write((short)4);
            wav.Write((short)16);
            wav.Write(0x61746164); // data
            wav.Write(frames * 4);
            for (int i = 0; i < frames; i++) {
                double time = (double)i / rate - 0.27;
                if (time < 0) {
                    wav.Write(0);
                    continue;
                }
                int beat = (int)(time / period);
                double offset = time - beat * period;
                int[] chord = chords[beat / 4];
                double bass = 0.19 * Math.Sin(Tau * Frequency(36 + root + chord[0]) * time);
                double pad = 0;
                foreach (int interval in chord) {
                    double phase = Tau * Frequency(48 + root + interval) * time;
                    pad += (Math.Sin(phase) + 0.25 * Math.Sin(phase * 2) + 0.12 * Math.Sin(phase * 3)) * 0.08;
                }
                pad *= Math.Min(1, offset / 0.02);
                double kick = 0.46 * Math.Sin(Tau * (51 * offset + 1.4 * (1 - Math.Exp(-95 * offset)))) * Math.Exp(-42 * offset);
                noise ^= noise << 13;
                noise ^= noise >> 17;
                noise ^= noise << 5;
                double hat = (noise / (double)uint.MaxValue - 0.5) * Math.Exp(-110 * (offset % (period / 2))) * 0.32;
                wav.Write((short)(32767 * (bass + pad + kick + hat)));
                wav.Write((short)(32767 * (bass - pad + kick - 0.35 * hat)));
            }
        }
    }
}
'@

[IdentityFixture]::Write($first, 48000, 112, 9, $true)
[IdentityFixture]::Write($second, 44100, 146, 6, $false)

function Save-Manifest {
    Press -Name 'Save'
    $null = Wait-Node -Window 'OpenLab' -Name 'Project saved'
    Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
}

function Assert-Identity {
    param($Song, [int]$Tracks)
    if ($Song.tempo_bpm -lt 111 -or $Song.tempo_bpm -gt 113 -or $Song.key.root -ne 9 -or
        $Song.key.mode -ne 'minor' -or !$Song.first_wav_import_done -or $Song.tracks.Count -ne $Tracks) {
        throw 'The project did not retain the first import tempo, key and expected track count'
    }
}

function Read-TempoControl {
    $control = Wait-Node -Window 'OpenLab' -Name 'Project tempo'
    $control.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern)
}

$script:app = Start-Process -FilePath $exe -PassThru
try {
    Press -Name 'New project'
    Choose-File -Window 'Create an OpenLab project' -Path $projectPath
    $null = Wait-Node -Window 'OpenLab' -Name 'Project created'
    Press -Name 'Import WAV'
    Choose-File -Window 'Import WAV' -Path $first
    $status = (Wait-Node -Window 'OpenLab' -Name 'WAV imported' -Prefix).Current.Name
    if ($status -notmatch '11[1-3] BPM.*A minor') { throw "Unexpected first import result '$status'" }
    $initial = Save-Manifest
    Assert-Identity -Song $initial -Tracks 1
    if ((Read-TempoControl).Current.Value -ne $initial.tempo_bpm) { throw 'The transport did not show the detected BPM' }
    $null = Wait-Node -Window 'OpenLab' -Name 'Project key'
    $clip = $initial.tracks[0].clips[0]
    $asset = $initial.assets.PSObject.Properties[$clip.asset].Value
    $expectedFrames = [math]::Floor((20 * 60 / 112 + 0.27) * 48000) * $initial.sample_rate / 48000
    if ($clip.start -ne 0 -or [math]::Abs($asset.frames - $expectedFrames) -gt 1) {
        throw 'Detection altered the imported clip timing'
    }

    Press -Name 'Undo'
    $null = Wait-Node -Window 'OpenLab' -Name 'Edit undone'
    $undone = Save-Manifest
    if ($undone.tempo_bpm -ne 120 -or $undone.key -or $undone.first_wav_import_done -or $undone.tracks.Count -ne 0) {
        throw 'Undo did not restore the pre-import project settings and track count'
    }
    Press -Name 'Redo'
    $null = Wait-Node -Window 'OpenLab' -Name 'Edit redone'
    Assert-Identity -Song (Save-Manifest) -Tracks 1

    Press -Name 'Import WAV'
    Choose-File -Window 'Import WAV' -Path $second
    $null = Wait-Node -Window 'OpenLab' -Name 'WAV imported'
    Assert-Identity -Song (Save-Manifest) -Tracks 2
} finally {
    Stop-App
}

$script:app = Start-Process -FilePath $exe -PassThru
try {
    Press -Name 'Open project'
    Choose-File -Window 'Open Project.openlab' -Path $manifest
    $null = Wait-Node -Window 'OpenLab' -Name 'Project opened'
    if ((Read-TempoControl).Current.Value -ne $initial.tempo_bpm) { throw 'The transport did not restore the saved BPM' }
    Assert-Identity -Song (Save-Manifest) -Tracks 2
    (Read-TempoControl).SetValue(115)
    Press -Name 'Project key'
    Press -Name 'C major'
    $null = Wait-Node -Window 'OpenLab' -Name ('Project key ' + [char]0xb7 + ' C major')
    $override = Save-Manifest
    if ($override.tempo_bpm -ne 115 -or $override.key.root -ne 0 -or $override.key.mode -ne 'major') {
        throw 'The transport did not save the manual BPM and key edits'
    }
} finally {
    Stop-App
}
Write-Output "$status. First import, undo and redo, later import, reopen, and transport overrides passed. Artifacts are in $artifacts"
