Add-Type -AssemblyName WindowsBase
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms

$filePath = "D:\herd\lojacelulares\docs\whatsapp-agent\15-comissoes-vendedores-tecnicos\comissao-sobre-faturamento-bruto-vs-comissao-sobre-lucro-liquido.md" # i18n-exempt: external document fixture path

$proc = Get-Process -Id 66444
$root = [System.Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle)

# Searches for the Abrir window among Comet's descendants
$condAbrir = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ClassNameProperty,
    "#32770"
)
$abrirDialog = $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condAbrir)

if ($abrirDialog -ne $null) {
    Write-Host ("Abrir window found: " + $abrirDialog.Current.Name)
    
    # Searches for the Edit field
    $condEdit = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
        [System.Windows.Automation.ControlType]::Edit
    )
    $editBox = $abrirDialog.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condEdit)
    
    if ($editBox -ne $null) {
        Write-Host "File field found!"
        try {
            $vp = $editBox.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
            $vp.SetValue($filePath)
            Write-Host ("Path filled in via ValuePattern: " + $filePath)
        } catch {
            Write-Host "Trying via SendKeys..."
            $editBox.SetFocus()
            [System.Windows.Forms.Clipboard]::SetText($filePath)
            [System.Windows.Forms.SendKeys]::SendWait("^a^v")
        }
        
        Start-Sleep -Milliseconds 300
        
        # Searches for the Abrir button
        $condBtn = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
            [System.Windows.Automation.ControlType]::Button
        )
        $buttons = $abrirDialog.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condBtn)
        $btnConfirm = $null
        foreach ($b in $buttons) {
            $n = $b.Current.Name
            if ($n -like "*Abrir*" -or $n -like "*Open*") {
                $btnConfirm = $b
                break
            }
        }
        
        if ($btnConfirm -ne $null) {
            Write-Host ("Clicking the button: " + $btnConfirm.Current.Name)
            $inv = $btnConfirm.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
            $inv.Invoke()
            Write-Host "OK: Abrir button clicked successfully!"
        } else {
            Write-Host "Sending ENTER..."
            $editBox.SetFocus()
            [System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
        }
    }
} else {
    Write-Host "Abrir window not found as a direct descendant!"
}
