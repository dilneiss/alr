Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms

$filePath = "D:\herd\lojacelulares\docs\whatsapp-agent\15-comissoes-vendedores-tecnicos\comissao-sobre-faturamento-bruto-vs-comissao-sobre-lucro-liquido.md" # i18n-exempt: external document fixture path

$proc = Get-Process -Id 66444
$root = [System.Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle)

$condDoc = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
    [System.Windows.Automation.ControlType]::Document
)
$doc = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condDoc)[0]
$allInDoc = $doc.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)

$btnFile = $null
foreach ($el in $allInDoc) {
    if ($el.Current.ControlType.ProgrammaticName -eq "ControlType.Button" -and $el.Current.Name -like "Arquivo (opcional)*") { # i18n-exempt: external ZapMax UI label
        $btnFile = $el
        break
    }
}

if ($btnFile -ne $null) {
    Write-Host "Focusing the file button and sending SPACE..."
    $btnFile.SetFocus()
    Start-Sleep -Milliseconds 150
    
    # Starts a background job to send SPACE and wait for the dialog
    $sb = {
        param($path)
        Add-Type -AssemblyName System.Windows.Forms
        Add-Type -AssemblyName UIAutomationClient
        
        # Sends SPACE to trigger the file selector
        [System.Windows.Forms.SendKeys]::SendWait(" ")
        
        # Waits for the Abrir window
        $dlg = $null
        for ($i = 0; $i -lt 15; $i++) {
            Start-Sleep -Milliseconds 300
            $dlg = [System.Windows.Automation.AutomationElement]::RootElement.FindFirst(
                [System.Windows.Automation.TreeScope]::Children,
                (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, "Abrir"))
            )
            if ($dlg -ne $null) { break }
        }
        
        if ($dlg -ne $null) {
            Write-Output "Dialog detected: $($dlg.Current.Name)"
            Start-Sleep -Milliseconds 200
            [System.Windows.Forms.Clipboard]::SetText($path)
            [System.Windows.Forms.SendKeys]::SendWait("^v")
            Start-Sleep -Milliseconds 200
            [System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
            Write-Output "File sent in the dialog!"
        } else {
            Write-Output "Dialog not detected"
        }
    }
    
    $job = Start-Job -ScriptBlock $sb -ArgumentList @($filePath)
    Wait-Job $job -Timeout 8 | Out-Null
    Receive-Job $job
    Remove-Job $job -Force
}
