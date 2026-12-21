Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;

public class NativeInput {
    [DllImport("user32.dll")]
    public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")]
    public static extern void mouse_event(uint dwFlags, uint dx, uint dy, uint dwData, int dwExtraInfo);
    [DllImport("user32.dll")]
    public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")]
    public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);

    public const uint MOUSEEVENTF_LEFTDOWN = 0x0002;
    public const uint MOUSEEVENTF_LEFTUP = 0x0004;

    public static void Click(int x, int y) {
        SetCursorPos(x, y);
        System.Threading.Thread.Sleep(80);
        mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
        System.Threading.Thread.Sleep(80);
        mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
    }
}
'@

$filePath = "D:\herd\lojacelulares\docs\whatsapp-agent\15-comissoes-vendedores-tecnicos\comissao-sobre-faturamento-bruto-vs-comissao-sobre-lucro-liquido.md" # i18n-exempt: external document fixture path
$cleanTitle = "Comissao sobre faturamento bruto vs comissao sobre lucro liquido no CELIT" # i18n-exempt: external document fixture

Write-Host "========================================================================"
Write-Host "  ALR AUTOMATION: MATERIAL UPLOAD TO ZAP MAX (COMET)               "
Write-Host "========================================================================"
Write-Host ("File: " + $filePath)
Write-Host ("Title:   " + $cleanTitle)

# 1. Brings the Comet window to the foreground
$proc = Get-Process -Id 66444
[NativeInput]::ShowWindow($proc.MainWindowHandle, 9)
[NativeInput]::SetForegroundWindow($proc.MainWindowHandle)
Start-Sleep -Milliseconds 400

$root = [System.Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle)
$condDoc = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
    [System.Windows.Automation.ControlType]::Document
)
$doc = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condDoc)[0]

$condModal = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::NameProperty,
    "Ensinar algo novo ao agente" # i18n-exempt: external ZapMax UI label
)
$modal = $doc.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condModal)

if ($modal -eq $null) {
    Write-Host "Error: Modal not found!"
    exit 1
}

# 2. Finds elements inside the modal
$allModal = $modal.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)

$btnDocumento = $null
$editNome = $null
$btnArquivo = $null

foreach ($el in $allModal) {
    $n = $el.Current.Name
    $t = $el.Current.ControlType.ProgrammaticName
    if ($t -eq "ControlType.Button" -and $n -like "Documento*") {
        $btnDocumento = $el
    }
    if ($t -eq "ControlType.Edit" -and $n -like "*Nome do material*") {
        $editNome = $el
    }
    if ($t -eq "ControlType.Button" -and $n -like "Arquivo (opcional)*") { # i18n-exempt: external ZapMax UI label
        $btnArquivo = $el
    }
}

# STEP 1: CLICK ON DOCUMENTO
Write-Host "`n[1/3] Clicking the 'Documento' card..."
if ($btnDocumento -ne $null) {
    $rectDoc = $btnDocumento.Current.BoundingRectangle
    $cxDoc = [int]($rectDoc.X + ($rectDoc.Width / 2))
    $cyDoc = [int]($rectDoc.Y + ($rectDoc.Height / 2))

    # Tries InvokePattern
    try {
        $invDoc = [System.Windows.Automation.InvokePattern]$btnDocumento.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
        $invDoc.Invoke()
    } catch {}

    # Physical click at the center of the Documento card
    [NativeInput]::Click($cxDoc, $cyDoc)
    Write-Host ("OK: 'Documento' button clicked at (" + $cxDoc + ", " + $cyDoc + ")!")
} else {
    Write-Host "Error: Documento button not found!"
}
Start-Sleep -Milliseconds 600

# STEP 2: FILL IN 'Nome do material'
Write-Host "`n[2/3] Filling in 'Nome do material'..."
if ($editNome -ne $null) {
    $rectNome = $editNome.Current.BoundingRectangle
    $cxNome = [int]($rectNome.X + 50)
    $cyNome = [int]($rectNome.Y + ($rectNome.Height / 2))

    [NativeInput]::Click($cxNome, $cyNome)
    Start-Sleep -Milliseconds 150

    try {
        $vpNome = [System.Windows.Automation.ValuePattern]$editNome.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
        $vpNome.SetValue($cleanTitle)
    } catch {}

    [System.Windows.Forms.Clipboard]::SetText($cleanTitle)
    Start-Sleep -Milliseconds 50
    [System.Windows.Forms.SendKeys]::SendWait("^a")
    Start-Sleep -Milliseconds 50
    [System.Windows.Forms.SendKeys]::SendWait("^v")
    Start-Sleep -Milliseconds 150
    Write-Host ("OK: Title filled in: '" + $cleanTitle + "'")
} else {
    Write-Host "Error: Field 'Nome do material' not found!"
}
Start-Sleep -Milliseconds 500

# STEP 3: ATTACH FILE
Write-Host "`n[3/3] Attaching the file in the 'Arquivo (opcional)' field..." # i18n-exempt: external ZapMax UI label
if ($btnArquivo -ne $null) {
    $rectArq = $btnArquivo.Current.BoundingRectangle
    $cxArq = [int]($rectArq.X + 80)
    $cyArq = [int]($rectArq.Y + ($rectArq.Height / 2))

    Write-Host ("Clicking the 'Escolher arquivo' button at (" + $cxArq + ", " + $cyArq + ")...") # i18n-exempt: external ZapMax UI label
    [NativeInput]::Click($cxArq, $cyArq)

    Write-Host "Waiting for the native 'Abrir' file selection window..."
    $dialog = $null
    for ($i = 0; $i -lt 15; $i++) {
        Start-Sleep -Milliseconds 300
        $dialog = [System.Windows.Automation.AutomationElement]::RootElement.FindFirst(
            [System.Windows.Automation.TreeScope]::Children,
            (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, "Abrir"))
        )
        if ($dialog -ne $null) { break }
        
        $dialog = [System.Windows.Automation.AutomationElement]::RootElement.FindFirst(
            [System.Windows.Automation.TreeScope]::Children,
            (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, "Open"))
        )
        if ($dialog -ne $null) { break }
    }

    if ($dialog -ne $null) {
        Write-Host "OK: 'Abrir' dialog open!"
        [NativeInput]::SetForegroundWindow([IntPtr]$dialog.Current.NativeWindowHandle)
        Start-Sleep -Milliseconds 200

        [System.Windows.Forms.Clipboard]::SetText($filePath)
        Start-Sleep -Milliseconds 100

        [System.Windows.Forms.SendKeys]::SendWait("^v")
        Start-Sleep -Milliseconds 200
        [System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
        Start-Sleep -Milliseconds 600
        Write-Host "OK: File attached to the modal successfully!"
    } else {
        Write-Host "Trying a second click as a double click..."
        [NativeInput]::Click($cxArq, $cyArq)
        Start-Sleep -Milliseconds 100
        [NativeInput]::Click($cxArq, $cyArq)
    }
} else {
    Write-Host "Error: File button not found!"
}

Start-Sleep -Milliseconds 800

# FINAL REPORT
Write-Host "`n========================================================================"
Write-Host "FINAL REPORT OF THE ON-SCREEN STATE:"
Write-Host "========================================================================"
$allModalFinal = $modal.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
foreach ($el in $allModalFinal) {
    $n = $el.Current.Name
    $t = $el.Current.ControlType.ProgrammaticName
    if ($n -and ($n -like "*Documento*" -or $n -like "*Nome do material*" -or $n -like "*Arquivo*" -or $n -like "*Acervo*")) { # i18n-exempt: external ZapMax UI label
        Write-Host ("  [" + $t + "] " + $n)
    }
}

Write-Host "`nDone! Modal filled and available on your screen for review."
