param(
    [string]$Executable = (Join-Path $PSScriptRoot '../target/release/openlab.exe'),
    [ValidateRange(1, 20)][int]$Runs = 3,
    [switch]$Studio
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$binary = (Resolve-Path -LiteralPath $Executable).Path
$label = [System.Windows.Automation.PropertyCondition]::new(
    [System.Windows.Automation.AutomationElement]::NameProperty, 'Ready'
)
for ($run = 1; $run -le $Runs; $run++) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $startup = @{ FilePath = $binary; PassThru = $true }
    if (!$Studio) { $startup.ArgumentList = '--audio-check' }
    $process = Start-Process @startup
    try {
        $root = $null
        while ($timer.Elapsed.TotalSeconds -lt 10) {
            $process.Refresh()
            if ($process.HasExited) { throw "OpenLab exited with code $($process.ExitCode)" }
            if ($process.MainWindowHandle -ne [IntPtr]::Zero) {
                $root = [System.Windows.Automation.AutomationElement]::FromHandle(
                    $process.MainWindowHandle
                )
                if ($root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $label)) {
                    break
                }
            }
            Start-Sleep -Milliseconds 15
        }
        $timer.Stop()
        if ($timer.Elapsed.TotalSeconds -ge 10) { throw 'OpenLab did not expose its Ready status' }
        Start-Sleep -Seconds 2
        $process.Refresh()
        [pscustomobject]@{
            Run = $run
            ReadyMs = [Math]::Round($timer.Elapsed.TotalMilliseconds, 1)
            WorkingSetMiB = [Math]::Round($process.WorkingSet64 / 1MB, 1)
            PeakWorkingSetMiB = [Math]::Round($process.PeakWorkingSet64 / 1MB, 1)
            PrivateMiB = [Math]::Round($process.PrivateMemorySize64 / 1MB, 1)
        }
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
}
