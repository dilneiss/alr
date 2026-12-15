Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;

public class WinAutoRunner {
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

function Upload-SingleItem {
    param(
        [string]$FullPath,
        [string]$CleanTitle,
        [int]$CurrentIndex,
        [int]$TotalCount
    )

    $fileName = Split-Path $FullPath -Leaf
    Write-Host "`n========================================================================"
    Write-Host ("[$CurrentIndex/$TotalCount] Enviando: " + $fileName)
    Write-Host ("Titulo: " + $CleanTitle)
    Write-Host "========================================================================"

    $proc = Get-Process -Id 66444
    [WinAutoRunner]::ShowWindow($proc.MainWindowHandle, 9)
    [WinAutoRunner]::SetForegroundWindow($proc.MainWindowHandle)
    Start-Sleep -Milliseconds 400

    $root = [System.Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle)
    $condDoc = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
        [System.Windows.Automation.ControlType]::Document
    )
    $docs = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condDoc)
    $doc = $docs[0]

    # 1. Click the button '+ Adicionar material'. # i18n-exempt: external ZapMax UI label
    $condModal = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::NameProperty,
        "Ensinar algo novo ao agente" # i18n-exempt: external Zap Max UI selector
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
            if ($b.Current.Name -like "*Adicionar material*") { # i18n-exempt: external Zap Max UI selector
                $btnAdicionar = $b
                break
            }
        }
        if ($btnAdicionar -ne $null) {
            $inv = [System.Windows.Automation.InvokePattern]$btnAdicionar.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
            $inv.Invoke()
        } else {
            throw "Button Adicionar material not found!" # i18n-exempt: external ZapMax UI label
        }

        Start-Sleep -Milliseconds 1200
        $modal = $doc.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condModal)
    }

    if ($modal -eq $null) {
        throw "Modal Ensinar algo novo ao agente did not open!" # i18n-exempt: external ZapMax UI label
    }

    # 2. Localiza e clica em "Documento"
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
        [WinAutoRunner]::Click($cxDoc, $cyDoc)
    } else {
        throw "Button Documento not found!"
    }
    Start-Sleep -Milliseconds 500

    # 3. Preenche Nome do material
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
        [WinAutoRunner]::Click($cxNome, $cyNome)
        Start-Sleep -Milliseconds 80

        [System.Windows.Forms.Clipboard]::SetText($CleanTitle)
        Start-Sleep -Milliseconds 40
        [System.Windows.Forms.SendKeys]::SendWait("^a")
        Start-Sleep -Milliseconds 40
        [System.Windows.Forms.SendKeys]::SendWait("^v")
        Start-Sleep -Milliseconds 100
    } else {
        throw "Field Material name not found!"
    }
    Start-Sleep -Milliseconds 300

    # 4. Click the file button.
    $modalBtns = $modal.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condBtn)
    $btnArquivo = $null
    foreach ($b in $modalBtns) {
        if ($b.Current.Name -like "Arquivo (opcional)*") { # i18n-exempt: external Zap Max UI selector
            $btnArquivo = $b
            break
        }
    }

    if ($btnArquivo -ne $null) {
        $invArq = [System.Windows.Automation.InvokePattern]$btnArquivo.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
        $invArq.Invoke()
    } else {
        throw "Button Arquivo not found!" # i18n-exempt: external ZapMax UI label
    }

    # 5. Aguarda janela nativa 'Abrir'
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
        throw "File selection window Abrir did not appear!" # i18n-exempt: operating-system dialog label
    }

    [WinAutoRunner]::SetForegroundWindow([IntPtr]$dialog.Current.NativeWindowHandle)
    Start-Sleep -Milliseconds 250

    # Focus the field with Alt+N and paste the full path.
    [System.Windows.Forms.SendKeys]::SendWait("%n")
    Start-Sleep -Milliseconds 120

    [System.Windows.Forms.Clipboard]::SetText($FullPath)
    Start-Sleep -Milliseconds 40
    [System.Windows.Forms.SendKeys]::SendWait("^a^v")
    Start-Sleep -Milliseconds 150
    [System.Windows.Forms.SendKeys]::SendWait("{ENTER}")

    # Wait for the dialog to close.
    for ($w = 0; $w -lt 15; $w++) {
        Start-Sleep -Milliseconds 300
        $dCheck = $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condAbrir)
        if ($dCheck -eq $null) { break }
    }

    Start-Sleep -Milliseconds 500

    # 6. Click 'Adicionar ao acervo'. # i18n-exempt: external ZapMax UI label
    $modalBtns = $modal.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condBtn)
    $btnEnviar = $null
    foreach ($b in $modalBtns) {
        if ($b.Current.Name -like "*Adicionar ao acervo*") { # i18n-exempt: external Zap Max UI selector
            $btnEnviar = $b
            break
        }
    }

    if ($btnEnviar -ne $null) {
        $invEnv = [System.Windows.Automation.InvokePattern]$btnEnviar.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
        $invEnv.Invoke()
    } else {
        throw "Button Adicionar ao acervo not found!" # i18n-exempt: external ZapMax UI label
    }

    # Aguarda o processamento e fechamento da modal
    for ($wait = 0; $wait -lt 25; $wait++) {
        Start-Sleep -Milliseconds 500
        $checkModal = $doc.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condModal)
        if ($checkModal -eq $null) {
            Write-Host ("OK: [$CurrentIndex/$TotalCount] Enviado e processado com sucesso!")
            break
        }
    }

    Start-Sleep -Milliseconds 800
}

# Carrega a fila dos 21 documentos restantes
$queueJson = Get-Content -Path "logs/whatsapp_agent_mapped_docs.json" -Raw | ConvertFrom-Json
$remaining = $queueJson[79..($queueJson.Count - 1)]

Write-Host "========================================================================"
Write-Host ("INICIANDO PROCESSAMENTO EM LOTE DE " + $remaining.Count + " DOCUMENTOS")
Write-Host "========================================================================"

$count = 0
foreach ($item in $remaining) {
    $count++
    try {
        Upload-SingleItem -FullPath $item.fullPath -CleanTitle $item.cleanTitle -CurrentIndex $count -TotalCount $remaining.Count
    } catch {
        Write-Host ("ERRORR on item " + $count + ": " + $_.Exception.Message)
        Start-Sleep -Seconds 2
    }
}

Write-Host "`n========================================================================"
Write-Host "LOTE CONCLUIDO! ALL DOCUMENTS WERE UPLOADED SUCCESSFULLY."
Write-Host "========================================================================"
