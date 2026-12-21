Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
using System.Collections.Generic;

public class WinDirect {
    [DllImport("user32.dll")]
    public static extern IntPtr SendMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);

    [DllImport("user32.dll")]
    public static extern bool PostMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);

    [DllImport("user32.dll")]
    public static extern bool SetForegroundWindow(IntPtr hWnd);

    public const uint WM_LBUTTONDOWN = 0x0201;
    public const uint WM_LBUTTONUP = 0x0202;
    public const uint WM_MOUSEMOVE = 0x0200;
    public const uint MK_LBUTTON = 0x0001;

    public static void ClickHwnd(IntPtr hWnd, int x, int y) {
        IntPtr lParam = (IntPtr)((y << 16) | (x & 0xFFFF));
        PostMessage(hWnd, WM_MOUSEMOVE, IntPtr.Zero, lParam);
        System.Threading.Thread.Sleep(50);
        PostMessage(hWnd, WM_LBUTTONDOWN, (IntPtr)MK_LBUTTON, lParam);
        System.Threading.Thread.Sleep(80);
        PostMessage(hWnd, WM_LBUTTONUP, IntPtr.Zero, lParam);
    }
}
'@

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms

$filePath = "D:\herd\lojacelulares\docs\whatsapp-agent\15-comissoes-vendedores-tecnicos\comissao-sobre-faturamento-bruto-vs-comissao-sobre-lucro-liquido.md" # i18n-exempt: external document fixture path
$cleanTitle = "Comissão sobre faturamento bruto vs comissão sobre lucro líquido no CELIT" # i18n-exempt: external UI or document fixture

$proc = Get-Process -Id 66444
[WinDirect]::SetForegroundWindow($proc.MainWindowHandle)
Start-Sleep -Milliseconds 200

$root = [System.Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle)
$condDoc = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
    [System.Windows.Automation.ControlType]::Document
)
$doc = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condDoc)[0]
$allInDoc = $doc.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)

# 1. Fills in 'Nome do material'
$editNome = $null
foreach ($el in $allInDoc) {
    if ($el.Current.Name -like "*Nome do material*") {
        $editNome = $el
        break
    }
}

if ($editNome -ne $null) {
    Write-Host "Filling in 'Nome do material'..."
    try {
        $vp = [System.Windows.Automation.ValuePattern]$editNome.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
        $vp.SetValue($cleanTitle)
        Write-Host "OK: Name filled in via ValuePattern!"
    } catch {
        Write-Host "ValuePattern failed"
    }
}

# 2. Clicks the file button
$btnFile = $null
foreach ($el in $allInDoc) {
    if ($el.Current.Name -like "Arquivo (opcional):*") { # i18n-exempt: external ZapMax UI label
        $btnFile = $el
        break
    }
}

if ($btnFile -ne $null) {
    $rect = $btnFile.Current.BoundingRectangle
    # Clicks inside the 'Escolher arquivo' area (left of the button) # i18n-exempt: external ZapMax UI label
    $clickX = [int]($rect.X + 80)
    $clickY = [int]($rect.Y + ($rect.Height / 2))
    
    # Coordinates relative to RenderWidgetHostHWND (Left=5, Top=126)
    $clientX = $clickX - 5
    $clientY = $clickY - 126
    
    Write-Host "Clicking the file button at screen ($clickX, $clickY) / cliente ($clientX, $clientY)..." # i18n-exempt: external UI or document fixture
    
    # Finds the RenderWidgetHost HWND
    $hwnd = [IntPtr]0x1190E20
    [WinDirect]::ClickHwnd($hwnd, $clientX, $clientY)
    
    # Waits for the Abrir window to appear
    Write-Host "Waiting for the 'Abrir' window..."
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
        Write-Host "OK: Open dialog window detected!"
        [WinDirect]::SetForegroundWindow([IntPtr]$dialog.Current.NativeWindowHandle)
        Start-Sleep -Milliseconds 300
        
        # Finds the file name text field
        $condEdit = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
            [System.Windows.Automation.ControlType]::Edit
        )
        $editFile = $dialog.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condEdit)
        if ($editFile -ne $null) {
            $vpFile = [System.Windows.Automation.ValuePattern]$editFile.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
            $vpFile.SetValue($filePath)
            Write-Host "OK: Path entered in the text field!"
            Start-Sleep -Milliseconds 300
            
            # Clicks the dialog's Abrir button
            $condBtn = New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::NameProperty,
                "Abrir"
            )
            $btnAbrir = $dialog.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condBtn)
            if ($btnAbrir -ne $null) {
                $inv = [System.Windows.Automation.InvokePattern]$btnAbrir.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
                $inv.Invoke()
                Write-Host "OK: Abrir button clicked!"
            } else {
                [System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
            }
        }
    } else {
        Write-Host "Abrir window did not appear via PostMessage."
    }
}

Start-Sleep -Milliseconds 600

# Checks the file button state
$allInDoc2 = $doc.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
foreach ($el in $allInDoc2) {
    if ($el.Current.Name -like "Arquivo (opcional)*") { # i18n-exempt: external ZapMax UI label
        Write-Host "New name of the Arquivo button: $($el.Current.Name)" # i18n-exempt: external ZapMax UI label
    }
}
