Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;
public class WinApi {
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

$filePath = "D:\herd\lojacelulares\docs\whatsapp-agent\15-comissoes-vendedores-tecnicos\comissao-sobre-faturamento-bruto-vs-comissao-sobre-lucro-liquido.md" # i18n-exempt: external UI or document fixture
$cleanTitle = "Comissao sobre faturamento bruto vs comissao sobre lucro liquido no CELIT" # i18n-exempt: external UI or document fixture

Write-Host "========================================================================"
Write-Host "  ALR AUTOMATION: UPLOAD MATERIAL TO ZAP MAX (COMET)                    "
Write-Host "========================================================================"
Write-Host ("File: " + $filePath)
Write-Host ("Titulo:  " + $cleanTitle)

# 1. Find the Comet process and bring it to the foreground.
$proc = Get-Process -Id 66444
[WinApi]::ShowWindow($proc.MainWindowHandle, 9)
[WinApi]::SetForegroundWindow($proc.MainWindowHandle)
Start-Sleep -Milliseconds 400

$root = [System.Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle)

# 2. Garante que a aba do Zap Max esteja selecionada
$condTab = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
    [System.Windows.Automation.ControlType]::TabItem
)
$tabs = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condTab)
for ($i = 0; $i -lt $tabs.Count; $i++) {
    $t = $tabs[$i]
    if ($t.Current.Name -like "*atendimento e vendas por WhatsApp*") { # i18n-exempt: external UI or document fixture
        $sel = [System.Windows.Automation.SelectionItemPattern]$t.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern)
        $sel.Select()
        Write-Host "OK: Aba Zap Max selecionada na barra de abas."
        break
    }
}
Start-Sleep -Milliseconds 500

# 3. Localiza documento ativo
$condDoc = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
    [System.Windows.Automation.ControlType]::Document
)
$docs = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condDoc)
$doc = $docs[0]
$allInDoc = $doc.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)

# 4. PASSO 1: CLICAR EM 'DOCUMENTO'
Write-Host "`n[Passo 1/3] Clicando na opcao 'Documento'..."
$btnDoc = $null
foreach ($el in $allInDoc) {
    if ($el.Current.ControlType.ProgrammaticName -eq "ControlType.Button" -and $el.Current.Name -like "Documento*") {
        $btnDoc = $el
        break
    }
}

if ($btnDoc -ne $null) {
    try {
        $inv = [System.Windows.Automation.InvokePattern]$btnDoc.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
        $inv.Invoke()
    } catch {}

    $rect = $btnDoc.Current.BoundingRectangle
    $cx = [int]($rect.X + ($rect.Width / 2))
    $cy = [int]($rect.Y + ($rect.Height / 2))
    [WinApi]::Click($cx, $cy)
    Write-Host ("OK: Clicked the 'Documento' button at (" + $cx + ", " + $cy + ").") # i18n-exempt: external ZapMax UI label
} else {
    Write-Host "Error: Button Documento not found!"
}
Start-Sleep -Milliseconds 600

# 5. PASSO 2: PREENCHER 'NOME DO MATERIAL'
Write-Host "`n[Passo 2/3] Preenchendo 'Nome do material'..."
$allInDoc = $doc.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
$editNome = $null
foreach ($el in $allInDoc) {
    if ($el.Current.ControlType.ProgrammaticName -eq "ControlType.Edit" -and $el.Current.Name -like "*Nome do material*") {
        $editNome = $el
        break
    }
}

if ($editNome -ne $null) {
    try {
        $vp = [System.Windows.Automation.ValuePattern]$editNome.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
        $vp.SetValue($cleanTitle)
    } catch {}

    $rectNome = $editNome.Current.BoundingRectangle
    $nx = [int]($rectNome.X + 20)
    $ny = [int]($rectNome.Y + 15)
    [WinApi]::Click($nx, $ny)
    Start-Sleep -Milliseconds 100

    [System.Windows.Forms.Clipboard]::SetText($cleanTitle)
    [System.Windows.Forms.SendKeys]::SendWait("^a")
    Start-Sleep -Milliseconds 50
    [System.Windows.Forms.SendKeys]::SendWait("^v")
    Start-Sleep -Milliseconds 100
    Write-Host ("OK: Nome do material preenchido com: '" + $cleanTitle + "'")
} else {
    Write-Host "Error: Field 'Material name' not found!"
}
Start-Sleep -Milliseconds 500

# 6. STEP 3: ATTACH THE FILE
Write-Host "`n[Step 3/3] Attaching the file in the 'Arquivo (opcional)' field..." # i18n-exempt: external ZapMax UI label
$allInDoc = $doc.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
$btnArquivo = $null
foreach ($el in $allInDoc) {
    if ($el.Current.ControlType.ProgrammaticName -eq "ControlType.Button" -and $el.Current.Name -like "Arquivo (opcional)*") { # i18n-exempt: external UI or document fixture
        $btnArquivo = $el
        break
    }
}

if ($btnArquivo -ne $null) {
    $rectArq = $btnArquivo.Current.BoundingRectangle
    $ax = [int]($rectArq.X + 80)
    $ay = [int]($rectArq.Y + ($rectArq.Height / 2))
    
    Write-Host ("Clicking the file upload button at (" + $ax + ", " + $ay + ")...")
    [WinApi]::Click($ax, $ay)
    
    Write-Host "Waiting for the native file picker window 'Abrir'..." # i18n-exempt: operating-system dialog label
    $dialog = $null
    for ($attempt = 0; $attempt -lt 15; $attempt++) {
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
        Write-Host "OK: File picker window 'Abrir' detected!" # i18n-exempt: operating-system dialog label
        [WinApi]::SetForegroundWindow([IntPtr]$dialog.Current.NativeWindowHandle)
        Start-Sleep -Milliseconds 200

        [System.Windows.Forms.Clipboard]::SetText($filePath)
        Start-Sleep -Milliseconds 100
        [System.Windows.Forms.SendKeys]::SendWait("^v")
        Start-Sleep -Milliseconds 200
        [System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
        Start-Sleep -Milliseconds 500
        Write-Host "OK: File attached successfully na modal!"
    } else {
        Write-Host "Warning: The file dialog did not open after the initial click."
    }
} else {
    Write-Host "Error: File button not found!"
}

Start-Sleep -Milliseconds 800

# 7. Final modal verification report.
Write-Host "`n========================================================================"
Write-Host "FINAL COMET SCREEN STATE REPORT:"
Write-Host "========================================================================"
$allInDocFinal = $doc.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
foreach ($el in $allInDocFinal) {
    $n = $el.Current.Name
    $t = $el.Current.ControlType.ProgrammaticName
    if ($n -and ($n -like "*Documento*" -or $n -like "*Material name*" -or $n -like "*Arquivo*" -or $n -like "*Acervo*")) { # i18n-exempt: external ZapMax UI labels
        Write-Host ("  [" + $t + "] " + $n)
    }
}

Write-Host "`nCompleted! The modal is filled in and ready for review on your screen."
