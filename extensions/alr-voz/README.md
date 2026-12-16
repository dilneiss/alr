# 🎙️ ALR Voice — Voice Navigation Extension for Google Chrome (ALR System 1)

> **Control Chrome entirely by voice in real time, powered by ALR's System 1 intelligence and typed-decision engine.**

This extension connects Chrome directly to the local **ALR (Autonomous Learning Runtime)**, with a side panel, continuous Brazilian Portuguese speech recognition (`pt-BR`), smart debouncing that detects new speech, real-time telemetry, calibrated intent-probability bars, and a transparent action history.

---

## 📸 Features

- 🎙️ **Continuous, Real-Time Recognition**: Captures speech without interruption through the native Web Speech API.
- ⚡ **Sub-Millisecond Inference**: Connects to the ALR backend at `http://localhost:3000/v1/systemone` to classify intents at no cost ($0.00).
- 🔄 **Smart Cancellation on New Speech**: If you keep speaking before the pause, pending requests are cancelled and the full phrase is processed (for example, *"abre o YouTube para mim"* $\to$ *"agora pesquisa bolo de cenoura"*). <!-- i18n-exempt: pt-BR voice-input examples -->
- 🌐 **Open, Flexible Commands**:
  - **Any website**: *"abre o YouTube para mim"*, *"abre o portal de notícias do G1"*, *"entra no Mercado Livre"*, *"abre a página do GitHub"*, *"abre o Trading Desk na porta 3800"*, *"abre o site da Amazon"*. <!-- i18n-exempt: pt-BR voice-input examples -->
  - **Direct searches**: *"agora pesquisa bolo de cenoura"*, *"pesquisa notícias de tecnologia hoje"*, *"busca por curso de Rust avançado"*, *"pesquisa preço de iPhone no Mercado Livre"*. <!-- i18n-exempt: pt-BR voice-input examples -->
  - **Tab navigation**: *"trocar de aba"*, *"muda para a aba anterior"*, *"abre uma nova aba"*, *"fecha essa aba"*. <!-- i18n-exempt: pt-BR voice-input examples -->
  - **Scrolling and history**: *"rola para baixo"*, *"rola para cima"*, *"volta para a página anterior"*, *"atualiza a página"*. <!-- i18n-exempt: pt-BR voice-input examples -->
- 📊 **Metrics Dashboard and Telemetry**:
  - Modelo ativo (`alr-systemone-native-v1`).
  - Latest decision and median $p50$ latency in real microseconds ($\sim 11\text{ µs}$).
  - Total calls and requests cancelled when new speech is detected.
  - Cumulative cost in dollars ($0.00 with local ALR).
  - An **ACTED** card with calibrated intent-probability bars.
- 📋 **Transparent Action History**: Shows exactly what was heard, the Chrome action, its target or URL, and measured latency.

---

## 🚀 Install in Google Chrome

### Step 1: Open the Chrome Extensions page
In Google Chrome, enter this address in the address bar:
```
chrome://extensions
```
and press **Enter**.

### Step 2: Turn on Developer mode
Turn on the switch in the upper-right corner:
> **Developer mode**.

### Step 3: Load the extension
1. Click **Load unpacked** in the upper-left corner.
2. In the folder picker, select this repository's extension folder:
   ```
   extensions/alr-voz
   ```
3. Click **Select Folder**.
4. The **"ALR Voice - Autonomous Voice Browser"** extension appears in the list with the official ALR logo and version 1.0.0.

---

## 📌 Pin and open the side panel

1. Click the extensions puzzle icon in the upper-right corner of Chrome.
2. Click the pin icon next to **ALR Voice**.
3. Click the **ALR Voice** icon. The **side panel** opens on the right with the microphone ready.

---

## 🗣️ Example voice commands

| What you say | What the extension does | Action shown on the card |
| :--- | :--- | :--- |
| *"abre o YouTube para mim"* <!-- i18n-exempt: pt-BR voice input --> | Opens `https://www.youtube.com` | **Opened YouTube** (`open site: 1.00`) |
| *"agora pesquisa bolo de cenoura"* <!-- i18n-exempt: pt-BR voice input --> | Searches YouTube for "bolo de cenoura" | **Searched "bolo de cenoura" on YouTube** (`search: 1.00`) |
| *"abre o Google"* <!-- i18n-exempt: pt-BR voice input --> | Opens `https://www.google.com` | **Opened Google** (`open site: 1.00`) |
| *"pesquisa notícias do Brasil hoje"* <!-- i18n-exempt: pt-BR voice input --> | Searches Google for the requested phrase | **Searched for the requested phrase** (`search: 1.00`) |
| *"abre o Trading Desk"* <!-- i18n-exempt: pt-BR voice input --> | Opens the local ALR cockpit at `http://localhost:3800` | **Opened Trading Desk (Port 3800)** |
| *"trocar de aba"* <!-- i18n-exempt: pt-BR voice input --> | Switches to the next open tab | **Switched tabs** (`switch tab: 1.00`) |
| *"muda para a aba anterior"* <!-- i18n-exempt: pt-BR voice input --> | Switches to the previous browser tab | **Switched tabs** (`switch tab: 1.00`) |
| *"rola para baixo"* <!-- i18n-exempt: pt-BR voice input --> | Scrolls the active page down by 600 px | **Scrolled down** |
| *"volta para a página anterior"* <!-- i18n-exempt: pt-BR voice input --> | Goes back in the active tab's history | **Went back one page** |
| *"fecha essa aba"* <!-- i18n-exempt: pt-BR voice input --> | Closes the active tab | **Closed the active tab** |
| *"abre uma nova aba"* <!-- i18n-exempt: pt-BR voice input --> | Opens a blank Chrome tab | **Opened a new tab** |
| *"atualiza a página"* <!-- i18n-exempt: pt-BR voice input --> | Reloads the active page | **Reloaded the page** |

---

## ⚙️ Settings

Click the gear icon in the extension header to configure:
- **ALR server URL**: `http://localhost:3000` (ALR Playground/API).
- **Recognition language**: Portuguese (Brazil, `pt-BR`), English (US, `en-US`), or Spanish (`es-ES`).
- **Confidence threshold**: 75% to 95%.
- **Model name in the HUD**: `alr-systemone-native-v1`.
