param(
    [string]$Executable = (Join-Path $PSScriptRoot '../target/release/openlab.exe'),
    [string]$Artifacts = (Join-Path $env:LOCALAPPDATA ('OpenLab/qa/studio-' + [Guid]::NewGuid())),
    [switch]$Extended
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms
$exe = (Resolve-Path -LiteralPath $Executable).Path
$null = New-Item -ItemType Directory -Path $Artifacts
$artifacts = (Resolve-Path -LiteralPath $Artifacts).Path
$projectPath = Join-Path $artifacts 'Studio Test.openlab'
$manifest = Join-Path $projectPath 'Project.openlab'
$mixPath = Join-Path $artifacts 'Studio Mix.wav'

function Wait-Node {
    param([string]$Window, [string]$Name, [switch]$Prefix, [string[]]$EditIds)
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    $property = [System.Windows.Automation.AutomationElement]::ProcessIdProperty
    $processCondition = [System.Windows.Automation.PropertyCondition]::new($property, $script:app.Id)
    $children = [System.Windows.Automation.TreeScope]::Children
    $descendants = [System.Windows.Automation.TreeScope]::Descendants
    $any = [System.Windows.Automation.Condition]::TrueCondition
    $nameProperty = [System.Windows.Automation.AutomationElement]::NameProperty
    $typeProperty = [System.Windows.Automation.AutomationElement]::ControlTypeProperty
    $windowCondition = [System.Windows.Automation.AndCondition]::new(
        [System.Windows.Automation.PropertyCondition]::new($nameProperty, $Window),
        [System.Windows.Automation.PropertyCondition]::new(
            $typeProperty, [System.Windows.Automation.ControlType]::Window
        )
    )
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while ($timer.Elapsed.TotalSeconds -lt 14) {
        if ($script:app.HasExited) { throw "OpenLab exited with code $($script:app.ExitCode)" }
        foreach ($top in $root.FindAll($children, $processCondition)) {
            $parent = if ($top.Current.Name -eq $Window) { $top } else { $top.FindFirst($descendants, $windowCondition) }
            if (!$parent) { continue }
            foreach ($node in $parent.FindAll($descendants, $any)) {
                if (($EditIds -and $node.Current.AutomationId -in $EditIds -and
                     $node.Current.ClassName -eq 'Edit') -or
                    ($Name -and ($node.Current.Name -eq $Name -or
                        ($Prefix -and $node.Current.Name -and $node.Current.Name.StartsWith($Name))))) {
                    return $node
                }
            }
        }
        Start-Sleep -Milliseconds 40
    }
    throw "OpenLab did not expose '$Name$EditIds' in '$Window'"
}

function Press {
    param([string]$Name, [string]$Window = 'OpenLab')
    $node = Wait-Node -Window $Window -Name $Name
    $pattern = $node.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
    $pattern.Invoke()
}

function Choose-File {
    param([string]$Window, [string]$Path)
    $edit = Wait-Node -Window $Window -EditIds @('1001', '1148')
    $pattern = $edit.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    $edit.SetFocus()
    if ([System.Windows.Automation.AutomationElement]::FocusedElement.Current.ProcessId -ne $script:app.Id) {
        throw 'The expected OpenLab file dialog did not receive keyboard focus'
    }
    [System.Windows.Forms.SendKeys]::SendWait('^a')
    $inputKeys = [regex]::Replace($Path, '[+^%~(){}\[\]]', { param($match) '{' + $match.Value + '}' })
    [System.Windows.Forms.SendKeys]::SendWait($inputKeys)
    if ($pattern.Current.Value -ne $Path) { throw 'The file dialog did not retain the requested path' }
    [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
}

function Stop-App {
    if (!$script:app.HasExited) {
        $null = $script:app.CloseMainWindow()
        if (!$script:app.WaitForExit(3000)) {
            $script:app.Kill()
            $script:app.WaitForExit()
        }
    }
    $script:app.Dispose()
}

Write-Host 'This check records briefly from the default input and plays the studio mix.'
$script:app = Start-Process -FilePath $exe -PassThru
try {
    Press -Name 'New project'
    Choose-File -Window 'Create an OpenLab project' -Path $projectPath
    $null = Wait-Node -Window 'OpenLab' -Name 'Project created'
    if (!(Test-Path -LiteralPath $manifest)) { throw 'The file dialog did not create the requested project' }
    Press -Name 'Record'
    $null = Wait-Node -Window 'OpenLab' -Name 'Recording from the Windows default input'
    Start-Sleep -Milliseconds 1300
    Press -Name 'Stop'
    (Wait-Node -Window 'OpenLab' -Name 'Recording saved' -Prefix).Current.Name

    $captured = Get-ChildItem -LiteralPath (Join-Path $projectPath 'Media') -Filter '*.wav'
    if (@($captured).Count -ne 1) { throw 'Expected one managed recording WAV' }
    Press -Name 'Import WAV'
    Choose-File -Window 'Import WAV' -Path $captured.FullName
    $null = Wait-Node -Window 'OpenLab' -Name 'WAV imported'
    Press -Name 'Play'
    $null = Wait-Node -Window 'OpenLab' -Name 'Playing'
    $null = Wait-Node -Window 'OpenLab' -Name 'Playback ended'
    Press -Name 'Move to playhead'
    Press -Name 'Save'
    $null = Wait-Node -Window 'OpenLab' -Name 'Project saved'
    Press -Name 'Export WAV'
    Choose-File -Window 'Export stereo WAV' -Path $mixPath
    (Wait-Node -Window 'OpenLab' -Name 'WAV exported' -Prefix).Current.Name
    $doc = Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
    if ($doc.tracks.Count -ne 2) { throw 'Two tracks were expected in the saved manifest' }
    $firstClip = $doc.tracks[0].clips[0]
    $firstAsset = $doc.assets.PSObject.Properties[$firstClip.asset].Value
    if ($doc.tracks[1].clips[0].start -ne $firstAsset.frames) {
        throw 'Move to playhead did not place the imported clip at the end of the first take'
    }
    if ((Get-Item -LiteralPath $mixPath).Length -le 68) { throw 'Mixdown is missing audio frames' }
} finally {
    Stop-App
}

$script:app = Start-Process -FilePath $exe -PassThru
try {
    Press -Name 'Open project'
    Choose-File -Window 'Open Project.openlab' -Path $manifest
    $null = Wait-Node -Window 'OpenLab' -Name 'Project opened'
    $null = Wait-Node -Window 'OpenLab' -Name 'Timeline'
    Press -Name 'Play'
    $null = Wait-Node -Window 'OpenLab' -Name 'Playback ended'
    if ($Extended) {
        Press -Name $doc.tracks[0].name
        Press -Name 'Freeze track'
        $null = Wait-Node -Window 'OpenLab' -Name 'Track frozen'
        Press -Name 'Unfreeze'
        $null = Wait-Node -Window 'OpenLab' -Name 'Original sources and inserts restored'
        Press -Name 'Undo'
        $null = Wait-Node -Window 'OpenLab' -Name 'Edit undone'
        $null = Wait-Node -Window 'OpenLab' -Name 'Unfreeze'
        Press -Name 'Redo'
        $null = Wait-Node -Window 'OpenLab' -Name 'Edit redone'
        Press -Name 'Add track'
        Press -Name 'Synth track'
        Press -Name 'A4 step 1'
        Press -Name 'Effects rack'
        Press -Name 'Add stock effect'
        Press -Name 'Vocal leveling'
        Press -Name 'Add track'
        Press -Name 'Drum track'
        Press -Name 'Kick step 1'
        Press -Name 'Snare step 5'
        Press -Name 'Rewind'
        Press -Name 'Play'
        $null = Wait-Node -Window 'OpenLab' -Name 'Playback ended'
        Press -Name 'Save'
        $null = Wait-Node -Window 'OpenLab' -Name 'Project saved'
        $advanced = Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
        $synth = $advanced.tracks | Where-Object kind -eq 'synth'
        $drums = $advanced.tracks | Where-Object kind -eq 'drums'
        if ($advanced.tracks[0].frozen -or $synth.notes[0].key -ne 69 -or
            $synth.inserts[0].settings.type -ne 'compressor' -or $drums.notes.Count -ne 2) {
            throw 'The edited instruments, effect, or freeze state was not preserved'
        }
        Press -Name 'Export WAV'
        $extendedMix = Join-Path $artifacts 'Studio instruments.wav'
        Choose-File -Window 'Export stereo WAV' -Path $extendedMix
        (Wait-Node -Window 'OpenLab' -Name 'WAV exported' -Prefix).Current.Name
        if ((Get-Item -LiteralPath $extendedMix).Length -le 68) { throw 'Extended mix is missing audio frames' }
    }
} finally {
    Stop-App
}
Write-Output "Studio test passed. Artifacts are in $artifacts"
