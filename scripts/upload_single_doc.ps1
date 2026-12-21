Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;

public class WinAuto {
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

    public static void DoubleClick(int x, int y) {
        SetCursorPos(x, y);
        System.Threading.Thread.Sleep(50);
        mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
        mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
        System.Threading.Thread.Sleep(50);
        mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
        mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
    }
}
'@

function Upload-ZapMaxDocument {
    param(
        [string]$FileName,
        [string]$CleanTitle
    )

    Write-Host "`n========================================================================"
    Write-Host ("Processing: " + $FileName)
    Write-Host ("Title:      " + $CleanTitle)
    Write-Host "========================================================================"

    $proc = Get-Process -Id 66444
    [WinAuto]::ShowWindow($proc.MainWindowHandle, 9)
    [WinAuto]::SetForegroundWindow($proc.MainWindowHandle)
    Start-Sleep -Milliseconds 300

    $root = [System.Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle)
    $condDoc = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
        [System.Windows.Automation.ControlType]::Document
    )
    $docs = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condDoc)
    $doc = $docs[0]

    # 1. Checks whether the modal is already open; otherwise clicks "+ Adicionar material" # i18n-exempt: external ZapMax UI label
    $condModal = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::NameProperty,
        "Ensinar algo novo ao agente" # i18n-exempt: external ZapMax UI label
    )
    $modal = $doc.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condModal)

    if ($modal -eq $null) {
        Write-Host "1. Clicking the '+ Adicionar material' button..." # i18n-exempt: external ZapMax UI label
        $condBtn = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
            [System.Windows.Automation.ControlType]::Button
        )
        $allBtns = $doc.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condBtn)
        $btnAdicionar = $null
        foreach ($b in $allBtns) {
            if ($b.Current.Name -like "*Adicionar material*") { # i18n-exempt: external ZapMax UI label
                $btnAdicionar = $b
                break
            }
        }
        if ($btnAdicionar -ne $null) {
            $inv = [System.Windows.Automation.InvokePattern]$btnAdicionar.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
            $inv.Invoke()
            Write-Host "OK: '+ Adicionar material' button clicked!" # i18n-exempt: external ZapMax UI label
        } else {
            throw "Add material button not found!"
        }

        Start-Sleep -Milliseconds 1200
        $modal = $doc.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condModal)
    }

    if ($modal -eq $null) {
        throw "Modal 'Ensinar algo novo ao agente' did not open!" # i18n-exempt: external ZapMax UI label
    }

    # 2. Finds and clicks "Documento"
    Write-Host "2. Selecting the 'Documento' option..."
    $condBtn = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
        [System.Windows.Automation.ControlType]::Button
    )
    $modalBtns = $modal.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condBtn)
    $btnDoc = $null
    foreach ($b in $modalBtns) {
        if ($b.Current.Name -like "Documento*") {
            $btnDoc = $b
            break
        }
    }

    if ($btnDoc -ne $null) {
        $inv = [System.Windows.Automation.InvokePattern]$btnDoc.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
        $inv.Invoke()
        
        $rDoc = $btnDoc.Current.BoundingRectangle
        $cxDoc = [int]($rDoc.X + ($rDoc.Width / 2))
        $cyDoc = [int]($rDoc.Y + ($rDoc.Height / 2))
        [WinAuto]::Click($cxDoc, $cyDoc)
        Write-Host "OK: 'Documento' card clicked!"
    } else {
        throw "Documento button not found!"
    }
    Start-Sleep -Milliseconds 600

    # 3. Fills in 'Nome do material'
    Write-Host "3. Filling in 'Nome do material'..."
    $condEdit = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
        [System.Windows.Automation.ControlType]::Edit
    )
    $modalEdits = $modal.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condEdit)
    $editNome = $null
    foreach ($e in $modalEdits) {
        if ($e.Current.Name -like "*Nome do material*") {
            $editNome = $e
            break
        }
    }

    if ($editNome -ne $null) {
        $rNome = $editNome.Current.BoundingRectangle
        $cxNome = [int]($rNome.X + 50)
        $cyNome = [int]($rNome.Y + ($rNome.Height / 2))
        [WinAuto]::Click($cxNome, $cyNome)
        Start-Sleep -Milliseconds 100

        [System.Windows.Forms.Clipboard]::SetText($CleanTitle)
        Start-Sleep -Milliseconds 50
        [System.Windows.Forms.SendKeys]::SendWait("^a")
        Start-Sleep -Milliseconds 50
        [System.Windows.Forms.SendKeys]::SendWait("^v")
        Start-Sleep -Milliseconds 150
        Write-Host ("OK: Name filled in: '" + $CleanTitle + "'")
    } else {
        throw "Field 'Nome do material' not found!"
    }
    Start-Sleep -Milliseconds 400

    # 4. Clicks the file button
    Write-Host "4. Opening file selection..."
    $modalBtns = $modal.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condBtn)
    $btnArquivo = $null
    foreach ($b in $modalBtns) {
        if ($b.Current.Name -like "Arquivo (opcional)*") { # i18n-exempt: external ZapMax UI label
            $btnArquivo = $b
            break
        }
    }

    if ($btnArquivo -ne $null) {
        $invArq = [System.Windows.Automation.InvokePattern]$btnArquivo.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
        $invArq.Invoke()
    } else {
        throw "File button not found!"
    }

    # 5. Waits for the native 'Abrir' window
    Write-Host "5. Waiting for the Open dialog..."
    $condAbrir = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ClassNameProperty,
        "#32770"
    )
    $dialog = $null
    for ($i = 0; $i -lt 15; $i++) {
        Start-Sleep -Milliseconds 300
        $dialog = $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condAbrir)
        if ($dialog -ne $null) { break }
    }

    if ($dialog -eq $null) {
        throw "Open file selection window did not appear!"
    }

    Write-Host "OK: Open dialog detected!"
    Start-Sleep -Milliseconds 400

    # Locates the file in the dialog file list
    $condItem = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::NameProperty,
        $FileName
    )
    $itemFile = $dialog.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condItem)

    if ($itemFile -ne $null) {
        $rItem = $itemFile.Current.BoundingRectangle
        $cxItem = [int]($rItem.X + 40)
        $cyItem = [int]($rItem.Y + ($rItem.Height / 2))
        Write-Host ("Selecting item '" + $FileName + "' with a double click...")
        [WinAuto]::DoubleClick($cxItem, $cyItem)
    } else {
        Write-Host "Item not visible in the direct list. Looking for a text field..."
        $editFile = $dialog.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condEdit)
        if ($editFile -ne $null) {
            $vp = $editFile.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
            $vp.SetValue($FileName)
            Start-Sleep -Milliseconds 200
            [System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
        } else {
            throw ("Could not locate file " + $FileName + " in the dialog!")
        }
    }

    Start-Sleep -Milliseconds 800

    # 6. Clicks 'Adicionar ao acervo' # i18n-exempt: external ZapMax UI label
    Write-Host "6. Clicking 'Adicionar ao acervo'..." # i18n-exempt: external ZapMax UI label
    $modalBtns = $modal.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condBtn)
    $btnEnviar = $null
    foreach ($b in $modalBtns) {
        if ($b.Current.Name -like "*Adicionar ao acervo*") { # i18n-exempt: external ZapMax UI label
            $btnEnviar = $b
            break
        }
    }

    if ($btnEnviar -ne $null) {
        $invEnv = [System.Windows.Automation.InvokePattern]$btnEnviar.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
        $invEnv.Invoke()
        Write-Host "OK: 'Adicionar ao acervo' clicked successfully!" # i18n-exempt: external ZapMax UI label
    } else {
        throw "Button 'Adicionar ao acervo' not found!" # i18n-exempt: external ZapMax UI label
    }

    # Waits for processing and modal close
    Write-Host "Waiting for upload and modal close..."
    for ($wait = 0; $wait -lt 25; $wait++) {
        Start-Sleep -Milliseconds 500
        $checkModal = $doc.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condModal)
        if ($checkModal -eq $null) {
            Write-Host "OK: Modal closed! Material uploaded successfully."
            break
        }
    }
}

Upload-ZapMaxDocument -FileName "como-configurar-regras-de-comissao-para-vendedores-e-tecnicos.md" -CleanTitle "Como configurar regras de comissao para vendedores e tecnicos no CELIT?" # i18n-exempt: external document fixture path
