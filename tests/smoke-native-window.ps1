param(
    [string]$Executable = (Join-Path $PSScriptRoot '../target/release/openlab.exe'),
    [string]$WorkingDirectory = (Join-Path $PSScriptRoot '..')
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$binary = (Resolve-Path -LiteralPath $Executable).Path
$directory = (Resolve-Path -LiteralPath $WorkingDirectory).Path

function Wait-ForName([Diagnostics.Process]$App, [string]$Name, [switch]$Exact) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while ($timer.Elapsed.TotalSeconds -lt 12) {
        $App.Refresh()
        if ($App.HasExited) { throw "OpenLab exited with code $($App.ExitCode)" }
        if ($App.MainWindowHandle -ne [IntPtr]::Zero) {
            $root = [System.Windows.Automation.AutomationElement]::FromHandle($App.MainWindowHandle)
            $nodes = $root.FindAll(
                [System.Windows.Automation.TreeScope]::Descendants,
                [System.Windows.Automation.Condition]::TrueCondition
            )
            foreach ($node in $nodes) {
                if ($node.Current.Name -eq $Name -or
                    (!$Exact -and $node.Current.Name -and $node.Current.Name.StartsWith($Name))) {
                    return $node
                }
            }
        }
        Start-Sleep -Milliseconds 40
    }
    throw "OpenLab did not expose '$Name'"
}

function Invoke-Button([Diagnostics.Process]$App, [string]$Name) {
    $button = Wait-ForName $App $Name -Exact
    $pattern = $button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
    $pattern.Invoke()
}

Write-Host 'Recording briefly from the default input and replaying the resulting WAV.'
$process = Start-Process -FilePath $binary -ArgumentList '--audio-check' -WorkingDirectory $directory -PassThru
try {
    $null = Wait-ForName $process 'Ready'
    Invoke-Button $process Record
    $null = Wait-ForName $process 'Recording from'
    Start-Sleep -Milliseconds 850
    Invoke-Button $process Stop
    $saved = Wait-ForName $process 'WAV saved'
    Write-Output $saved.Current.Name
    Invoke-Button $process Play
    $completed = Wait-ForName $process 'Playback complete'
    Write-Output $completed.Current.Name
} finally {
    if (!$process.HasExited) {
        $null = $process.CloseMainWindow()
        if (!$process.WaitForExit(4000)) {
            $process.Kill()
            $process.WaitForExit()
        }
    }
    $process.Dispose()
}
