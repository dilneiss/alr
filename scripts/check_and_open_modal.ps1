Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

$proc = Get-Process -Id 66444
$root = [System.Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle)
$condDoc = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
    [System.Windows.Automation.ControlType]::Document
)
$doc = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condDoc)[0]

# Searches for the modal window
$condModal = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::NameProperty,
    "Ensinar algo novo ao agente" # i18n-exempt: external Zap Max UI selector
)
$modal = $doc.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condModal)

if ($modal -ne $null) {
Write-Host "The 'Ensinar algo novo ao agente' modal IS OPEN!" # i18n-exempt: external ZapMax UI label
    $allModal = $modal.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    for ($i = 0; $i -lt $allModal.Count; $i++) {
        $el = $allModal[$i]
        $name = $el.Current.Name
        $type = $el.Current.ControlType.ProgrammaticName
        $r = $el.Current.BoundingRectangle
        if ($name) {
            Write-Host ($i.ToString() + " | " + $type + " | '" + $name + "' | Rect: " + $r.X + "," + $r.Y + "," + $r.Width + "," + $r.Height)
        }
    }
} else {
Write-Host "Modal is not open. Looking for the 'Adicionar material' button..." # i18n-exempt: external ZapMax UI label
    $condBtn = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
        [System.Windows.Automation.ControlType]::Button
    )
    $allBtns = $doc.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condBtn)
    foreach ($b in $allBtns) {
        if ($b.Current.Name -like "*Adicionar material*") { # i18n-exempt: external Zap Max UI selector
            Write-Host ("Button encontrado: " + $b.Current.Name)
            $inv = [System.Windows.Automation.InvokePattern]$b.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
            $inv.Invoke()
Write-Host "Clicked the 'Adicionar material' button!" # i18n-exempt: external ZapMax UI label
            break
        }
    }
}
