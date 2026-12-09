Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms

function Wait-Node {
    param([string]$Window, [string]$Name, [switch]$Prefix, [string[]]$EditIds, [switch]$TextEntry, [System.Windows.Automation.ControlType]$ControlType)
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
            try {
                $nodes = $parent.FindAll($descendants, $any)
            } catch [System.Windows.Automation.ElementNotAvailableException] {
                continue # The app can replace its accessibility tree while opening a dialog.
            }
            foreach ($node in $nodes) {
                if ($ControlType -and $node.Current.ControlType -ne $ControlType) { continue }
                if ($TextEntry -and $node.Current.ControlType -ne [System.Windows.Automation.ControlType]::Edit) { continue }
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
    $inputKeys = [regex]::Replace($Path, '[+^%~(){}\[\]]', { param($match) '{' + $match.Value + '}' })
    for ($attempt=0; $attempt -lt 3; $attempt++) {
        $edit.SetFocus()
        Start-Sleep -Milliseconds 100
        if ([System.Windows.Automation.AutomationElement]::FocusedElement.Current.ProcessId -ne $script:app.Id) { continue }
        [System.Windows.Forms.SendKeys]::SendWait('^a')
        [System.Windows.Forms.SendKeys]::SendWait($inputKeys)
        if ($pattern.Current.Value -eq $Path) { break }
        Start-Sleep -Milliseconds 150
    }
    if ($pattern.Current.Value -ne $Path) { throw "The '$Window' file dialog did not retain the requested path" }
    if ([System.Windows.Automation.AutomationElement]::FocusedElement.Current.ProcessId -ne $script:app.Id) {
        throw "The '$Window' dialog lost keyboard focus before submission"
    }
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
