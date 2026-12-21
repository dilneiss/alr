Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms

$proc = Get-Process -Id 66444
$root = [System.Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle)

$condAbrir = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ClassNameProperty,
    "#32770"
)
$abrirDialog = $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condAbrir)

if ($abrirDialog -ne $null) {
    Write-Host "Abrir dialog found!"
    
    # Searches for the file item by name
    $condItem = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::NameProperty,
        "comissao-sobre-faturamento-bruto-vs-comissao-sobre-lucro-liquido.md" # i18n-exempt: external document fixture path
    )
    $item = $abrirDialog.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condItem)
    
    if ($item -ne $null) {
        Write-Host "Item found: $($item.Current.Name)"
        $sel = [System.Windows.Automation.SelectionItemPattern]$item.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern)
        $sel.Select()
        Write-Host "OK: Item selected!"
        
        Start-Sleep -Milliseconds 200
        
        # Searches for the Abrir button
        $condBtn = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::AutomationIdProperty,
            "1"
        )
        $btnAbrir = $abrirDialog.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condBtn)
        
        if ($btnAbrir -ne $null) {
            Write-Host "Clicking the Abrir button..."
            try {
                $inv = [System.Windows.Automation.InvokePattern]$btnAbrir.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
                $inv.Invoke()
                Write-Host "OK: Abrir button clicked successfully!"
            } catch {
                Write-Host "Trying via SendKeys ENTER..."
                $item.SetFocus()
                [System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
            }
        } else {
            Write-Host "Sending ENTER on the item..."
            $item.SetFocus()
            [System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
        }
    } else {
        Write-Host "Item comissao...md not found in the list!"
    }
}
