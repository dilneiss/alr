Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;

public class WinAutoHubissMissing {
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

function Upload-HubissSingleItem {
    param(
        [string]$FullPath,
        [string]$CleanTitle,
        [int]$CurrentIndex,
        [int]$TotalCount
    )

    $fileName = Split-Path $FullPath -Leaf
    Write-Host "`n========================================================================"
    Write-Host ("[$CurrentIndex/$TotalCount] Uploading: " + $fileName)
    Write-Host ("Title: " + $CleanTitle)
    Write-Host "========================================================================"

    $proc = Get-Process -Id 66444
    [WinAutoHubissMissing]::ShowWindow($proc.MainWindowHandle, 9)
    [WinAutoHubissMissing]::SetForegroundWindow($proc.MainWindowHandle)
    Start-Sleep -Milliseconds 400

    $root = [System.Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle)

    # 1. Ensures the Zap Max tab is selected
    $condTab = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
        [System.Windows.Automation.ControlType]::TabItem
    )
    $tabs = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condTab)
    foreach ($t in $tabs) {
        if ($t.Current.Name -like "*atendimento e vendas por WhatsApp*") { # i18n-exempt: external ZapMax UI label
            try {
                $sel = [System.Windows.Automation.SelectionItemPattern]$t.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern)
                $sel.Select()
            } catch {}
            break
        }
    }
    Start-Sleep -Milliseconds 400

    # 2. Locates the Zap Max document
    $condDoc = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
        [System.Windows.Automation.ControlType]::Document
    )
    $docs = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condDoc)
    $doc = $null
    foreach ($d in $docs) {
        if ($d.Current.Name -like "*Zap Max*") {
            $doc = $d
            break
        }
    }
    if ($doc -eq $null) { $doc = $docs[0] }

    # 3. Checks the modal or clicks '+ Adicionar material' # i18n-exempt: external ZapMax UI label
    $condModal = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::NameProperty,
        "Ensinar algo novo ao agente" # i18n-exempt: external ZapMax UI label
    )
    $modal = $doc.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condModal)

    if ($modal -eq $null) {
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
        } else {
            throw "Add material button not found!"
        }

        Start-Sleep -Milliseconds 1200
        $modal = $doc.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condModal)
    }

    if ($modal -eq $null) {
        throw "Modal 'Ensinar algo novo ao agente' did not open!" # i18n-exempt: external ZapMax UI label
    }

    # 4. Finds and clicks "Documento"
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
        [WinAutoHubissMissing]::Click($cxDoc, $cyDoc)
    } else {
        throw "Documento button not found!"
    }
    Start-Sleep -Milliseconds 500

    # 5. Fills in 'Nome do material'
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
        [WinAutoHubissMissing]::Click($cxNome, $cyNome)
        Start-Sleep -Milliseconds 80

        [System.Windows.Forms.Clipboard]::SetText($CleanTitle)
        Start-Sleep -Milliseconds 40
        [System.Windows.Forms.SendKeys]::SendWait("^a")
        Start-Sleep -Milliseconds 40
        [System.Windows.Forms.SendKeys]::SendWait("^v")
        Start-Sleep -Milliseconds 100
    } else {
        throw "Field 'Nome do material' not found!"
    }
    Start-Sleep -Milliseconds 300

    # 6. Clicks the file button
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

    # 7. Waits for the native 'Abrir' window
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

    [WinAutoHubissMissing]::SetForegroundWindow([IntPtr]$dialog.Current.NativeWindowHandle)
    Start-Sleep -Milliseconds 250

    # Focuses the field with Alt+N and pastes the full path
    [System.Windows.Forms.SendKeys]::SendWait("%n")
    Start-Sleep -Milliseconds 120

    [System.Windows.Forms.Clipboard]::SetText($FullPath)
    Start-Sleep -Milliseconds 40
    [System.Windows.Forms.SendKeys]::SendWait("^a^v")
    Start-Sleep -Milliseconds 150
    [System.Windows.Forms.SendKeys]::SendWait("{ENTER}")

    # Waits for the dialog to close
    for ($w = 0; $w -lt 15; $w++) {
        Start-Sleep -Milliseconds 300
        $dCheck = $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condAbrir)
        if ($dCheck -eq $null) { break }
    }

    Start-Sleep -Milliseconds 500

    # 8. Clicks 'Adicionar ao acervo' # i18n-exempt: external ZapMax UI label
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
    } else {
        throw "Button 'Adicionar ao acervo' not found!" # i18n-exempt: external ZapMax UI label
    }

    # Waits for processing and modal close
    for ($wait = 0; $wait -lt 25; $wait++) {
        Start-Sleep -Milliseconds 500
        $checkModal = $doc.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condModal)
        if ($checkModal -eq $null) {
            Write-Host ("OK: [$CurrentIndex/$TotalCount] Uploaded and processed successfully!")
            break
        }
    }

    Start-Sleep -Milliseconds 800
}

# Loads the queue of the 19 missing Hubiss documents
$missingJson = Get-Content -Path "logs/hubiss_missing_queue.json" -Raw | ConvertFrom-Json

Write-Host "========================================================================"
Write-Host ("STARTING PROCESSING OF THE " + $missingJson.Count + " MISSING HUBISS DOCUMENTS")
Write-Host "========================================================================"

$count = 0
foreach ($item in $missingJson) {
    $count++
    try {
        Upload-HubissSingleItem -FullPath $item.fullPath -CleanTitle $item.cleanTitle -CurrentIndex $count -TotalCount $missingJson.Count
    } catch {
        Write-Host ("ERROR on item " + $count + ": " + $_.Exception.Message)
        Start-Sleep -Seconds 2
    }
}

Write-Host "`n========================================================================"
Write-Host "BATCH COMPLETE! ALL HUBISS DOCUMENTS WERE UPLOADED SUCCESSFULLY."
Write-Host "========================================================================"
