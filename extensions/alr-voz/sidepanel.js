// ALR Voice - Autonomous Voice Browser controller (sidepanel.js)

// Global application state
const state = {
  isListening: false,
  recognition: null,
  backendUrl: "http://localhost:3000",
  language: "pt-BR",
  confidenceThreshold: 0.75,
  modelName: "alr-systemone-native-v1",

  // Metrics
  totalCalls: 0,
  canceledCalls: 0,
  totalActions: 0,
  latencies: [],

  // Idempotency and duplicate-prevention lock
  lastExecutedText: "",
  lastExecutedTimestamp: 0,
  isActionExecuting: false,
  lastCompletedPhrase: "",
  // Debounce & Fala
  speechDebounceTimer: null,
  currentTranscript: "",
  recentTranscripts: [],

  // Executed action history
  actionsLog: [],
};

// Elementos do DOM
const els = {
  statusDot: document.getElementById("header-status-dot"),
  btnToggleMic: document.getElementById("btn-toggle-mic"),
  micBtnLabel: document.getElementById("mic-btn-label"),
  transcriptBubbles: document.getElementById("transcript-bubbles"),

  // Dashboard
  valModelName: document.getElementById("val-model-name"),
  valLastDecision: document.getElementById("val-last-decision"),
  valP50: document.getElementById("val-p50"),
  valCallsCount: document.getElementById("val-calls-count"),
  valCanceledCalls: document.getElementById("val-canceled-calls"),
  valActionsCount: document.getElementById("val-actions-count"),

  // Decision
  decisionCard: document.getElementById("decision-card"),
  decisionTimeBadge: document.getElementById("decision-time-badge"),
  decisionStatusTitle: document.getElementById("decision-status-title"),
  decisionActionDesc: document.getElementById("decision-action-desc"),
  decisionSpeechQuote: document.getElementById("decision-speech-quote"),
  intentionBarsSection: document.getElementById("intention-bars-section"),
  intentionBarsList: document.getElementById("intention-bars-list"),

  // Action log
  actionsLogList: document.getElementById("actions-log-list"),
  logCountChip: document.getElementById("log-count-chip"),
  btnClearLog: document.getElementById("btn-clear-log"),

  // Settings Modal
  settingsModal: document.getElementById("settings-modal"),
  btnOpenSettings: document.getElementById("btn-open-settings"),
  btnCloseSettings: document.getElementById("btn-close-settings"),
  btnSaveSettings: document.getElementById("btn-save-settings"),
  cfgBackendUrl: document.getElementById("cfg-backend-url"),
  cfgLanguage: document.getElementById("cfg-language"),
  cfgThreshold: document.getElementById("cfg-threshold"),
  cfgThresholdVal: document.getElementById("cfg-threshold-val"),
  cfgModelAlias: document.getElementById("cfg-model-alias"),
};

// Initialization
document.addEventListener("DOMContentLoaded", async () => {
  await loadSavedSettings();
  setupEventListeners();
  initSpeechRecognition();
  renderActionsLog();
  // Wait for a user click before listening to avoid Chrome audio-permission issues
  updateMicButtonUI(false);
  updateLiveSpeechBubble("Click \"Listen\" and say a command (for example: \"abre o YouTube\", \"pesquisa bolo de cenoura\")...", true); // i18n-exempt: pt-BR voice-input examples
});

// Load saved settings and action history
async function loadSavedSettings() {
  if (chrome.storage && chrome.storage.local) {
    const data = await chrome.storage.local.get([
      "backendUrl",
      "language",
      "confidenceThreshold",
      "modelName",
      "totalCalls",
      "totalActions",
      "actionsLog",
    ]);
    if (data.backendUrl) state.backendUrl = data.backendUrl;
    if (data.language) state.language = data.language;
    if (data.confidenceThreshold) state.confidenceThreshold = data.confidenceThreshold;
    if (data.modelName) state.modelName = data.modelName;
    if (data.totalCalls) state.totalCalls = data.totalCalls;
    if (data.totalActions) state.totalActions = data.totalActions;
    if (Array.isArray(data.actionsLog)) state.actionsLog = data.actionsLog;

    // Update fields
    els.cfgBackendUrl.value = state.backendUrl;
    els.cfgLanguage.value = state.language;
    els.cfgThreshold.value = Math.round(state.confidenceThreshold * 100);
    els.cfgThresholdVal.textContent = `${Math.round(state.confidenceThreshold * 100)}%`;
    els.cfgModelAlias.value = state.modelName;
    els.valModelName.textContent = state.modelName;
    updateMetricsUI();
  }
}

// Set up interface events
function setupEventListeners() {
  els.btnToggleMic.addEventListener("click", () => {
    if (state.isListening) {
      stopListening();
    } else {
      startListening();
    }
  });

  els.btnOpenSettings.addEventListener("click", () => {
    els.settingsModal.style.display = "flex";
  });

  els.btnCloseSettings.addEventListener("click", () => {
    els.settingsModal.style.display = "none";
  });

  els.cfgThreshold.addEventListener("input", (e) => {
    els.cfgThresholdVal.textContent = `${e.target.value}%`;
  });

  els.btnClearLog.addEventListener("click", async () => {
    state.actionsLog = [];
    if (chrome.storage && chrome.storage.local) {
      await chrome.storage.local.set({ actionsLog: [] });
    }
    renderActionsLog();
  });

  els.btnSaveSettings.addEventListener("click", async () => {
    state.backendUrl = els.cfgBackendUrl.value.trim() || "http://localhost:3000";
    state.language = els.cfgLanguage.value;
    state.confidenceThreshold = parseInt(els.cfgThreshold.value, 10) / 100.0;
    state.modelName = els.cfgModelAlias.value.trim() || "alr-systemone-native-v1";
    els.valModelName.textContent = state.modelName;

    if (chrome.storage && chrome.storage.local) {
      await chrome.storage.local.set({
        backendUrl: state.backendUrl,
        language: state.language,
        confidenceThreshold: state.confidenceThreshold,
        modelName: state.modelName,
      });
    }

    els.settingsModal.style.display = "none";
    if (state.recognition) {
      state.recognition.lang = state.language;
    }
  });
}

// Initialize continuous speech recognition (Web Speech API)
function initSpeechRecognition() {
  const SpeechRecognition = window.SpeechRecognition || window.webkitSpeechRecognition;
  if (!SpeechRecognition) {
    alert("Speech recognition is not supported in this browser. Please use Google Chrome.");
    return;
  }

  const rec = new SpeechRecognition();
  rec.continuous = true;
  rec.interimResults = true;
  rec.lang = state.language;

  rec.onstart = () => {
    state.isListening = true;
    updateMicButtonUI(true);
  };

  rec.onend = () => {
    if (state.isListening) {
      try {
        rec.start();
      } catch (err) {
        console.warn("Error restarting speech recognition:", err);
      }
    } else {
      updateMicButtonUI(false);
    }
  };

  rec.onerror = (event) => {
    if (event.error === "not-allowed" || event.error === "service-not-allowed") {
      state.isListening = false;
      updateMicButtonUI(false);
      promptMicrophonePermissionTab();
    } else if (event.error !== "no-speech") {
      console.warn("Speech recognition error:", event.error);
    }
  };

  rec.onresult = (event) => {
    let interim = "";
    let final = "";

    for (let i = event.resultIndex; i < event.results.length; ++i) {
      const transcript = event.results[i][0].transcript;
      if (event.results[i].isFinal) {
        final += transcript;
      } else {
        interim += transcript;
      }
    }

    const liveText = (final || interim).trim();
    if (!liveText) return;

    state.currentTranscript = liveText;
    updateLiveSpeechBubble(liveText, !final);

    // Debounce requests sent to ALR
    if (state.speechDebounceTimer) {
      clearTimeout(state.speechDebounceTimer);
      state.canceledCalls += 1;
      els.valCanceledCalls.textContent = `${state.canceledCalls} cancelled by new speech`;
    }

    // Wait for a 550 ms pause in speech before dispatching the decision
    state.speechDebounceTimer = setTimeout(() => {
      dispatchVoiceDecision(state.currentTranscript);
    }, 550);
  };

  state.recognition = rec;
}
async function startListening() {
  if (!state.recognition) initSpeechRecognition();
  state.isListening = true;

  try {
    state.recognition.start();
    updateMicButtonUI(true);
    updateLiveSpeechBubble("🎙️ Listening... Say a command now (for example: 'abre o YouTube', 'pesquisa bolo de cenoura')...", true); // i18n-exempt: pt-BR voice-input examples
  } catch (err) {
    console.warn("Error starting recognition; requesting permission:", err);
    promptMicrophonePermissionTab();
  }
}

function promptMicrophonePermissionTab() {
  updateLiveSpeechBubble("⚠️ Authorizing microphone access... A tab opened in Chrome. Click 'Allow microphone' there to continue.", true);
  updateMicButtonUI(false);
  if (chrome.tabs && chrome.tabs.create) {
    chrome.tabs.create({ url: chrome.runtime.getURL("permission.html") });
  } else {
    window.open("permission.html", "_blank");
  }
}

// Listen for a permission-tab message after microphone access is granted
if (typeof chrome !== "undefined" && chrome.runtime && chrome.runtime.onMessage) {
  chrome.runtime.onMessage.addListener((message) => {
    if (message.type === "MIC_PERMITTED") {
      if (!state.recognition) initSpeechRecognition();
      state.isListening = true;
      try {
        state.recognition.start();
        updateMicButtonUI(true);
        updateLiveSpeechBubble("🎙️ Microphone access granted! Listening... Say a command now.", true);
      } catch (err) {
        console.log("Speech recognition is already running:", err);
      }
    }
  });
}

function stopListening() {
  state.isListening = false;
  if (state.recognition) {
    try {
      state.recognition.stop();
    } catch (e) {}
  }
  updateMicButtonUI(false);
}

function updateMicButtonUI(isActive) {
  if (isActive) {
    els.btnToggleMic.className = "main-mic-btn active";
    els.micBtnLabel.textContent = "Stop";
    els.statusDot.style.backgroundColor = "var(--accent-orange)";
    els.statusDot.style.boxShadow = "0 0 8px rgba(249, 115, 22, 0.7)";
  } else {
    els.btnToggleMic.className = "main-mic-btn idle";
    els.micBtnLabel.textContent = "Listen";
    els.statusDot.style.backgroundColor = "var(--text-muted)";
    els.statusDot.style.boxShadow = "none";
  }
}

// Reactive speech-bubble manager (avoid repeating the same phrase)
function updateLiveSpeechBubble(text, isInterim) {
  if (!els.transcriptBubbles) return;
  const cleanText = (text || "").trim();
  if (!cleanText) return;

  let html = "";

  // Show the previous phrase above in gray when it differs from the current one
  if (state.lastCompletedPhrase && state.lastCompletedPhrase.toLowerCase() !== cleanText.toLowerCase()) {
    html += `<div class="transcript-bubble" style="color: #64748b; font-size: 13px; margin-bottom: 4px;">${escapeHtml(state.lastCompletedPhrase)}</div>`;
  }

  // Current active phrase (white, exactly one line)
  const interimClass = isInterim ? "interim" : "";
  html += `<div class="transcript-bubble active-live ${interimClass}" id="current-live-bubble">${escapeHtml(cleanText)}</div>`;

  els.transcriptBubbles.innerHTML = html;

  const container = document.getElementById("transcript-container");
  if (container) container.scrollTop = container.scrollHeight;
}

function escapeHtml(str) {
  return (str || "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

// Strict noise filter: reject isolated words (for example, "test", "hi", "good morning") and sounds without a clear command
function isActionableSpeech(text) {
  const clean = text.trim().toLowerCase();
  const words = clean.split(/\s+/).filter(Boolean);
  if (words.length === 0) return false;

  // Explicitly allowed single-word commands
  const singleWordCommands = ["voltar", "avançar", "avancar", "recarregar"]; // i18n-exempt: supported pt-BR voice commands
  if (words.length === 1) {
    return singleWordCommands.includes(words[0]);
  }

  // Two or more words require a clear browser-action verb or imperative phrase
  const hasActionTrigger = /\b(abre|abrir|acessa|acessar|entra no|entra na|ir para|pesquisa|pesquisar|busca|buscar|procura|procurar|clica|clicar|clique|seleciona|selecionar|aperta|apertar|analisa|analisar|trocar de aba|mudar de aba|muda de aba|próxima aba|aba anterior|fechar aba|fecha a aba|fecha essa aba|nova aba|nova guia|rola para|rolar para|desce a página|sobe a página|volta|voltar|avança|avançar|recarrega|recarregar|atualiza|atualizar|o que tem na tela)\b/i.test(clean); // i18n-exempt: supported pt-BR voice-command patterns

  return hasActionTrigger;
}

// Send speech to ALR System 1 (/v1/systemone)
async function dispatchVoiceDecision(spokenText) {
  if (!spokenText || spokenText.trim().length < 2) return;

  const cleanCmd = spokenText.trim().toLowerCase();
  const now = Date.now();

  // Idempotency lock: prevent the same spoken phrase from running again within 2,000 ms
  if (cleanCmd === state.lastExecutedText && (now - state.lastExecutedTimestamp) < 2000) {
    console.log("[ALR Anti-Duplication] Identical command skipped by the idempotency lock:", cleanCmd);
    return;
  }

  // Prevent reentrant actions while another action is in progress
  if (state.isActionExecuting) {
    console.log("[ALR Anti-Duplication] Action in progress; skipping concurrent trigger:", cleanCmd);
    return;
  }

  state.totalCalls += 1;
  const t0 = performance.now();


  // Noise gate: reject a single isolated word (for example, "test") or background video speech
  if (!isActionableSpeech(spokenText)) {
    const elapsedMs = performance.now() - t0;
    state.latencies.push(elapsedMs);
    updateMetricsTelemetry(elapsedMs);

    els.decisionCard.className = "decision-card state-waiting";
    els.decisionTimeBadge.textContent = `${Math.round(elapsedMs)} ms`;
    els.decisionStatusTitle.textContent = "WAITING";
    els.decisionActionDesc.textContent = "Speech detected, but no clear action command was found.";
    els.decisionSpeechQuote.style.display = "block";
    els.decisionSpeechQuote.textContent = `"${spokenText}"`;
    renderIntentionBars({ nenhum: 1.0, abrir_site: 0.0, pesquisar: 0.0 }, "nenhum");
    return;
  }

  state.lastExecutedText = cleanCmd;
  state.lastExecutedTimestamp = now;
  state.isActionExecuting = true;

  // Typed choice question for open, general-purpose intent selection
  const payload = {
    state: spokenText,
    temperature: 1.0,
    questions: {
      action: {
        type: "choice",
        instructions: "Which explicit browser command did the user request?",
        criteria: {
          abrir_site: "Explicit voice command to open a website or web service (for example: 'abre o YouTube', 'acessa o GitHub')", // i18n-exempt: pt-BR voice-input examples
          pesquisar: "Explicit voice command to search for a term (for example: 'pesquisa bolo de cenoura', 'busca notícias')", // i18n-exempt: pt-BR voice-input examples
          clicar_elemento: "Command to click a link, button, video, or element by ordinal or visible text (for example: 'clica no terceiro link', 'clica em Entrar')", // i18n-exempt: pt-BR voice-input examples
          analisar_tela: "Command to analyze the active screen or image with ALR computer vision (for example: 'analisa a tela')", // i18n-exempt: pt-BR voice-input example
          trocar_aba: "Command to switch browser tabs (for example: 'trocar de aba', 'próxima aba')", // i18n-exempt: pt-BR voice-input examples
          fechar_aba: "Command to close the active tab (for example: 'fecha essa aba')", // i18n-exempt: pt-BR voice-input example
          nova_aba: "Command to open a new tab (for example: 'abre nova aba')", // i18n-exempt: pt-BR voice-input example
          rolar_pagina: "Command to scroll the page (for example: 'rola para baixo', 'sobe')", // i18n-exempt: pt-BR voice-input examples
          voltar: "Command to go back in browser history (for example: 'volta para a página anterior')", // i18n-exempt: pt-BR voice-input example
          avancar: "Command to go forward in browser history (for example: 'avança para a próxima página')", // i18n-exempt: pt-BR voice-input example
          recarregar: "Command to reload the page (for example: 'atualiza a página', 'recarregar')", // i18n-exempt: pt-BR voice-input examples
          nenhum: "Isolated words, side conversations, background sounds, or speech without an explicit action command"
        }
      }
    }
  };

  let decisionResult = null;
  let elapsedMs = 0;

  try {
    const resp = await fetch(`${state.backendUrl}/v1/systemone`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    });

    if (resp.ok) {
      const data = await resp.json();
      elapsedMs = data.latency_micros ? (data.latency_micros / 1000.0) : (performance.now() - t0);
      decisionResult = parseAlrSystemOneResponse(data, spokenText);
    } else {
      throw new Error(`Status ${resp.status}`);
    }
  } catch (err) {
    elapsedMs = performance.now() - t0;
    decisionResult = evaluateUniversalVoiceCommand(spokenText);
  }

  state.latencies.push(elapsedMs);
  updateMetricsTelemetry(elapsedMs);

  if (decisionResult) {
    await executeAndRenderDecision(decisionResult, spokenText, elapsedMs);
  }
}
// Interpret the response from ALR /v1/systemone
function parseAlrSystemOneResponse(data, spokenText) {
  const ans = data.answers && data.answers.action;
  if (!ans) return evaluateUniversalVoiceCommand(spokenText);

  const selectedAction = ans.choice || "nenhum";
  const probs = ans.probabilities || {};
  const confidence = ans.confidence || 0.95;

  const executionDetails = resolveUniversalActionParameters(selectedAction, spokenText);

  return {
    action: selectedAction,
    confidence: confidence,
    probabilities: probs,
    displayAction: executionDetails.displayText,
    browserCommand: executionDetails.command,
    params: executionDetails.params,
  };
}

// Open-ended general-purpose command evaluator (no rigid predefined map)
// Calibrated fallback evaluator
function evaluateUniversalVoiceCommand(text) {
  const lower = text.toLowerCase();
  let action = "nenhum";
  let probs = {
    abrir_site: 0.0,
    pesquisar: 0.0,
    trocar_aba: 0.0,
    fechar_aba: 0.0,
    voltar: 0.0,
    nenhum: 1.0,
  };

  const hasOpenVerb = /\b(abre|abrir|acessa|acessar|entra no|entra na|ir para)\b/i.test(lower); // i18n-exempt: supported pt-BR voice commands
  const hasSearchVerb = /\b(pesquisa|pesquisar|busca|buscar|procura|procurar)\b/i.test(lower); // i18n-exempt: supported pt-BR voice commands
  const hasClickVerb = /\b(clica|clicar|clique|seleciona|selecionar|aperta|apertar)\b/i.test(lower);
  const hasVisionVerb = lower.includes("analisa a tela") || lower.includes("analisar tela") || lower.includes("o que tem na tela") || lower.includes("analisa essa imagem") || lower.includes("extrair cores"); // i18n-exempt: supported pt-BR voice commands

  if (hasVisionVerb) {
    action = "analisar_tela";
    probs.analisar_tela = 1.0;
    probs.nenhum = 0.0;
  } else if (hasClickVerb) {
    action = "clicar_elemento";
    probs.clicar_elemento = 1.0;
    probs.nenhum = 0.0;
  } else if (hasOpenVerb) {
    action = "abrir_site";
    probs.abrir_site = 1.0;
    probs.nenhum = 0.0;
  } else if (hasSearchVerb) {
    action = "pesquisar";
    probs.pesquisar = 1.0;
    probs.nenhum = 0.0;
  } else if (lower.includes("trocar de aba") || lower.includes("mudar de aba") || lower.includes("muda de aba") || lower.includes("próxima aba") || lower.includes("aba anterior")) { // i18n-exempt: supported pt-BR voice commands
    action = "trocar_aba";
    probs.trocar_aba = 1.0;
    probs.nenhum = 0.0;
  } else if (lower.includes("fecha a aba") || lower.includes("fechar aba") || lower.includes("fecha essa aba")) { // i18n-exempt: supported pt-BR voice commands
    action = "fechar_aba";
    probs.fechar_aba = 1.0;
    probs.nenhum = 0.0;
  } else if (lower.includes("nova aba") || lower.includes("nova guia")) { // i18n-exempt: supported pt-BR voice commands
    action = "nova_aba";
    probs.nova_aba = 1.0;
    probs.nenhum = 0.0;
  } else if (lower.includes("volta") || lower.includes("voltar") || lower.includes("página anterior")) { // i18n-exempt: supported pt-BR voice commands
    action = "voltar";
    probs.voltar = 1.0;
    probs.nenhum = 0.0;
  } else if (lower.includes("avança") || lower.includes("avançar")) { // i18n-exempt: supported pt-BR voice commands
    action = "avancar";
    probs.avancar = 1.0;
    probs.nenhum = 0.0;
  } else if (lower.includes("recarrega") || lower.includes("atualiza a página") || lower.includes("dar f5")) { // i18n-exempt: supported pt-BR voice commands
    action = "recarregar";
    probs.recarregar = 1.0;
    probs.nenhum = 0.0;
  } else if (lower.includes("rola para") || lower.includes("rolar para") || lower.includes("desce a página") || lower.includes("sobe a página")) { // i18n-exempt: supported pt-BR voice commands
    action = "rolar_pagina";
    probs.rolar_pagina = 1.0;
    probs.nenhum = 0.0;
  }
  const executionDetails = resolveUniversalActionParameters(action, text);

  return {
    action,
    confidence: action === "nenhum" ? 0.99 : 0.96,
    probabilities: probs,
    displayAction: executionDetails.displayText,
    browserCommand: executionDetails.command,
    params: executionDetails.params,
  };
}

// Resolve parameters dynamically for any URL or search term
function resolveUniversalActionParameters(action, text) {
  const lower = text.toLowerCase();

  switch (action) {
    case "abrir_site": {
      // Remove strict Portuguese voice-command prefixes
      let target = text.replace(/^(por favor\s+)?(abre o site do|abre o site da|abre o portal do|abre o portal da|abre a página do|abre a página da|abre o|abre a|abrir o|abrir a|acessa o|acessa a|acessar o|acessar a|entra no|entra na|ir para o|ir para a|ir para|abre|abrir|acessa|acessar)\s+/gi, "").trim(); // i18n-exempt: supported pt-BR voice-command prefixes
      target = target.replace(/(\s+para mim|\s+por favor|\s+agora)$/gi, "").trim(); // i18n-exempt: supported pt-BR voice-command suffixes

      if (!target || target.length < 2) {
        return { command: "none", params: {}, displayText: "Waiting for a website name" };
      }

      // Require a navigation verb in the original speech
      const hasNavigationVerb = /\b(abre|abrir|acessa|acessar|entra no|entra na|ir para)\b/i.test(text); // i18n-exempt: supported pt-BR voice commands
      if (!hasNavigationVerb) {
        return { command: "none", params: {}, displayText: "Incomplete command (navigation verb required)" };
      }

      const tLower = target.toLowerCase();

      // Known canonical services
      if (tLower.includes("youtube")) {
        return { command: "abrir_site", params: { url: "https://www.youtube.com" }, displayText: "Opened YouTube" };
      }
      if (tLower === "google" || tLower === "o google") {
        return { command: "abrir_site", params: { url: "https://www.google.com" }, displayText: "Opened Google" };
      }
      if (tLower.includes("trading desk") || tLower.includes("mesa de trading") || tLower.includes("cockpit")) { // i18n-exempt: supported pt-BR voice phrase
        return { command: "abrir_site", params: { url: "http://localhost:3800" }, displayText: "Opened Trading Desk (port 3800)" };
      }
      if (tLower.includes("playground") || tLower.includes("alr web")) {
        return { command: "abrir_site", params: { url: "http://localhost:3000" }, displayText: "Opened ALR Playground (port 3000)" };
      }
      if (tLower.includes("mercado livre")) { // i18n-exempt: supported pt-BR voice phrase and brand name
        return { command: "abrir_site", params: { url: "https://www.mercadolivre.com.br" }, displayText: "Opened Mercado Livre" }; // i18n-exempt: official brand name and Brazilian domain
      }
      if (tLower.includes("github")) {
        return { command: "abrir_site", params: { url: "https://github.com" }, displayText: "Opened GitHub" };
      }
      if (tLower.includes("binance")) {
        return { command: "abrir_site", params: { url: "https://www.binance.com" }, displayText: "Opened Binance" };
      }
      if (tLower.includes("wikipedia") || tLower.includes("wikipédia")) { // i18n-exempt: supported localized voice phrase
        return { command: "abrir_site", params: { url: "https://pt.wikipedia.org" }, displayText: "Opened Wikipedia" };
      }
      if (tLower.includes("g1") || tLower.includes("globo")) {
        return { command: "abrir_site", params: { url: "https://g1.globo.com" }, displayText: "Opened G1 News" };
      }
      if (tLower.includes("netflix")) {
        return { command: "abrir_site", params: { url: "https://www.netflix.com" }, displayText: "Opened Netflix" };
      }
      if (tLower.includes("chatgpt") || tLower.includes("openai")) {
        return { command: "abrir_site", params: { url: "https://chatgpt.com" }, displayText: "Opened ChatGPT" };
      }
      if (tLower.includes("banco central") || tLower.includes("bcb")) { // i18n-exempt: supported pt-BR voice phrase
        return { command: "abrir_site", params: { url: "https://www.bcb.gov.br" }, displayText: "Opened the Central Bank of Brazil" };
      }

      // If the target is a domain with a valid TLD
      if (target.includes(".") && !target.endsWith(".") && !target.includes(" ")) {
        const url = target.startsWith("http") ? target : `https://${target}`;
        return { command: "abrir_site", params: { url }, displayText: `Opened ${target}` };
      }

      // For other site or service names without a domain, search Google instead of inventing a .com.br URL.
      return {
        command: "pesquisar",
        params: { query: target, platform: "google" },
        displayText: `Searched Google for "${target}"`,
      };
    }

    case "clicar_elemento": {
      const ordinalsMap = {
        "primeiro": 0, "1º": 0, "1o": 0, "primeira": 0, // i18n-exempt: supported pt-BR ordinal inputs
        "segundo": 1, "2º": 1, "2o": 1, "segunda": 1, // i18n-exempt: supported pt-BR ordinal inputs
        "terceiro": 2, "3º": 2, "3o": 2, "terceira": 2, // i18n-exempt: supported pt-BR ordinal inputs
        "quarto": 3, "4º": 3, "4o": 3, "quarta": 3, // i18n-exempt: supported pt-BR ordinal inputs
        "quinto": 4, "5º": 4, "5o": 4, "quinta": 4, // i18n-exempt: supported pt-BR ordinal inputs
        "sexto": 5, "6º": 5, "6o": 5, // i18n-exempt: supported pt-BR ordinal inputs
        "setimo": 6, "sétimo": 6, "7º": 6, // i18n-exempt: supported pt-BR ordinal inputs
        "oitavo": 7, "8º": 7, // i18n-exempt: supported pt-BR ordinal inputs
        "nono": 8, "9º": 8, // i18n-exempt: supported pt-BR ordinal inputs
        "decimo": 9, "décimo": 9, "10º": 9, // i18n-exempt: supported pt-BR ordinal inputs
        "ultimo": 999, "último": 999, // i18n-exempt: supported pt-BR ordinal inputs
      };

      let matchedOrdinal = null;
      let ordinalIndex = 0;

      for (const [ordWord, idx] of Object.entries(ordinalsMap)) {
        const reg = new RegExp(`\\b${ordWord}\\b`, "i");
        if (reg.test(lower)) {
          matchedOrdinal = ordWord;
          ordinalIndex = idx;
          break;
        }
      }

      if (matchedOrdinal !== null) {
        let targetType = "link";
        if (lower.includes("video") || lower.includes("vídeo")) targetType = "video"; // i18n-exempt: supported localized voice terms
        else if (lower.includes("botao") || lower.includes("botão")) targetType = "button"; // i18n-exempt: supported pt-BR voice terms

        return {
          command: "clicar_elemento",
          params: { mode: "ordinal", index: ordinalIndex, targetType },
          displayText: matchedOrdinal === "ultimo" || matchedOrdinal === "último" // i18n-exempt: supported pt-BR voice input
            ? `Clicked the last ${targetType}`
            : `Clicked item ${ordinalIndex + 1} (${targetType})`,
        };
      }

      let cleanTarget = text.replace(/^(por favor\s+)?(clica no botão|clica no|clica na|clica em|clicar no|clicar na|clicar em|clique no|clique na|clique em|clica|clicar|clique|seleciona|selecionar)\s+/gi, "").trim(); // i18n-exempt: supported pt-BR click-command prefixes
      cleanTarget = cleanTarget.replace(/(\s+para mim|\s+por favor)$/gi, "").trim(); // i18n-exempt: supported pt-BR command suffixes

      if (cleanTarget.length >= 2) {
        return {
          command: "clicar_elemento",
          params: { mode: "text", text: cleanTarget },
          displayText: `Clicked "${cleanTarget}"`,
        };
      }

      return { command: "none", params: {}, displayText: "Waiting for an element to click" };
    }

    case "analisar_tela": {
      return {
        command: "analisar_tela",
        params: { backendUrl: state.backendUrl },
        displayText: "Analyzed the screen with ALR Vision",
      };
    }

    case "pesquisar": {
      // Extract a free-form search term by removing Portuguese command prefixes
      let query = text.replace(/agora pesquisa|pesquisa por|pesquisar por|pesquisa|pesquisar|busca por|buscar por|busca|buscar|procura por|procurar por|procura|procurar/gi, "").trim(); // i18n-exempt: supported pt-BR search commands
      query = query.replace(/para mim|por favor/gi, "").trim(); // i18n-exempt: supported pt-BR command suffixes

      let platform = "web";
      if (lower.includes("no youtube") || lower.includes("pelo youtube")) { // i18n-exempt: supported pt-BR search phrases
        query = query.replace(/no youtube|pelo youtube/gi, "").trim(); // i18n-exempt: supported pt-BR search phrases
        platform = "youtube";
      } else if (lower.includes("no mercado livre") || lower.includes("pelo mercado livre")) { // i18n-exempt: supported pt-BR search phrases
        query = query.replace(/no mercado livre|pelo mercado livre/gi, "").trim(); // i18n-exempt: supported pt-BR search phrases
        platform = "mercadolivre";
      }

      const cleanQuery = query.replace(/^por\s+/i, "").trim(); // i18n-exempt: supported pt-BR command prefix
      let display = `Searched for "${cleanQuery}"`;
      if (platform === "youtube") display = `Searched YouTube for "${cleanQuery}"`;
      if (platform === "mercadolivre") display = `Searched Mercado Livre for "${cleanQuery}"`; // i18n-exempt: official brand name

      return {
        command: "pesquisar",
        params: { query: cleanQuery, platform },
        displayText: display,
      };
    }

    case "trocar_aba": {
      const dir = (lower.includes("anterior") || lower.includes("voltar aba")) ? "anterior" : "proxima"; // i18n-exempt: stable pt-BR direction values
      return { command: "trocar_aba", params: { direction: dir }, displayText: "Switched tabs" };
    }

    case "fechar_aba": {
      return { command: "fechar_aba", params: {}, displayText: "Closed the active tab" };
    }

    case "nova_aba": {
      return { command: "nova_aba", params: {}, displayText: "Opened a new tab" };
    }

    case "voltar": {
      return { command: "voltar", params: {}, displayText: "Went back one page" };
    }

    case "avancar": {
      return { command: "avancar", params: {}, displayText: "Went forward one page" };
    }

    case "recarregar": {
      return { command: "recarregar", params: {}, displayText: "Reloaded the page" };
    }

    case "rolar_pagina": {
      const dir = (lower.includes("cima") || lower.includes("sobe")) ? "cima" : "baixo"; // i18n-exempt: stable pt-BR direction values
      return { command: "rolar_pagina", params: { direction: dir }, displayText: `Scrolled ${dir === "cima" ? "up" : "down"}` };
    }

    default:
      return { command: "none", params: {}, displayText: "Waiting for a command" };
  }
}

function translateVisionColor(name) {
  const value = String(name || "").trim();
  if (!value) return "not available";
  const normalized = value.toLocaleLowerCase("pt-BR");
  const englishNames = new Set(["red", "orange", "yellow", "green", "blue", "purple", "pink", "brown", "black", "white", "gray", "grey", "cyan", "turquoise", "magenta", "beige"]);
  if (englishNames.has(normalized)) return value;

  // i18n-exempt:start - Portuguese labels returned by the vision endpoint
  const localizedNames = {
    vermelho: "red", vermelha: "red", laranja: "orange", amarelo: "yellow", amarela: "yellow",
    verde: "green", azul: "blue", roxo: "purple", roxa: "purple", rosa: "pink", marrom: "brown",
    preto: "black", preta: "black", branco: "white", branca: "white", cinza: "gray", cinzento: "gray",
    ciano: "cyan", turquesa: "turquoise", magenta: "magenta", bege: "beige",
  };
  // i18n-exempt:end

  return localizedNames[normalized] || "detected";
}

// Execute the command through the background worker and update the interface
async function executeAndRenderDecision(dec, spokenText, elapsedMs) {
  try {
    const isLegitimateAction = dec.action !== "nenhum" && dec.browserCommand !== "none" && dec.confidence >= state.confidenceThreshold;

    if (isLegitimateAction) {
      state.totalActions += 1;

      if (dec.action === "analisar_tela") {
        chrome.runtime.sendMessage({
          type: "CAPTURE_AND_ANALYZE_SCREEN",
          backendUrl: state.backendUrl,
        }, (response) => {
          if (response && response.success && response.report) {
            const rep = response.report;
            const colorInfo = translateVisionColor(rep.colors?.dominant_color_name_en || rep.colors?.dominant_color_name_pt);
            const displayReport = `✓ Screen analyzed. Dominant color: ${colorInfo}.`;
            els.decisionActionDesc.textContent = displayReport;

            addLogEntry({
              heard: spokenText,
              executed: displayReport,
              actionType: "analisar_tela",
              latencyMs: elapsedMs,
              timestamp: formatCurrentTime(),
            });
          }
        });
      } else {
        chrome.runtime.sendMessage({
          type: "EXECUTE_BROWSER_ACTION",
          action: dec.browserCommand,
          params: dec.params,
        });

        addLogEntry({
          heard: spokenText,
          executed: dec.displayAction,
          actionType: dec.action,
          latencyMs: elapsedMs,
          timestamp: formatCurrentTime(),
        });
      }
      archiveCurrentSpeechBubble(spokenText);

      els.decisionCard.className = "decision-card state-acted";
      els.decisionTimeBadge.textContent = `decided in ${Math.round(elapsedMs)} ms`;
      els.decisionStatusTitle.textContent = "ACTED";
      els.decisionActionDesc.textContent = dec.displayAction;
    } else {
      els.decisionCard.className = "decision-card state-waiting";
      els.decisionTimeBadge.textContent = `${Math.round(elapsedMs)} ms`;
      els.decisionStatusTitle.textContent = "WAITING";
      els.decisionActionDesc.textContent = "Command not executed (confidence too low or no clear action).";
    }

    els.decisionSpeechQuote.style.display = "block";
    els.decisionSpeechQuote.textContent = `"${spokenText}"`;

    renderIntentionBars(dec.probabilities, dec.action);
    updateMetricsUI();
  } finally {
    state.isActionExecuting = false;
  }
}

// Render horizontal probability bars on the card
function renderIntentionBars(probabilities, winningAction) {
  els.intentionBarsSection.style.display = "flex";
  els.intentionBarsList.innerHTML = "";

  const entries = Object.entries(probabilities || {});
  entries.sort((a, b) => b[1] - a[1]);

  const topItems = entries.slice(0, 3);
  if (topItems.length === 0) {
    topItems.push([winningAction, 1.0]);
  }

  topItems.forEach(([actionName, probVal]) => {
    const isWinner = actionName === winningAction;
    const formattedLabel = formatIntentionLabel(actionName);
    const formattedProb = probVal.toFixed(2);

    const row = document.createElement("div");
    row.className = `intention-bar-row ${isWinner ? "winner" : ""}`;
    row.innerHTML = `
      <span class="intention-label">${formattedLabel}</span>
      <span class="intention-prob-val">${formattedProb}</span>
    `;
    els.intentionBarsList.appendChild(row);
  });
}

function formatIntentionLabel(raw) {
  const map = {
    abrir_site: "open site",
    pesquisar: "search",
    trocar_aba: "switch tab",
    fechar_aba: "close tab",
    nova_aba: "new tab",
    voltar: "back",
    avancar: "forward",
    rolar_pagina: "scroll page",
    nenhum: "none"
  };
  return map[raw] || raw.replace("_", " ");
}

// Archive the previous speech bubble
function archiveCurrentSpeechBubble(text) {
  const existing = document.getElementById("current-live-bubble");
  if (existing) {
    existing.id = "";
    existing.className = "transcript-bubble";
    existing.textContent = text;
  }
}

// Add an item to the executed-action log
function addLogEntry(entry) {
  state.actionsLog.unshift(entry);
  if (state.actionsLog.length > 50) {
    state.actionsLog.pop();
  }

  if (chrome.storage && chrome.storage.local) {
    chrome.storage.local.set({ actionsLog: state.actionsLog }).catch(() => {});
  }

  renderActionsLog();
}

// Render the visible action history
function renderActionsLog() {
  if (!els.actionsLogList) return;

  els.logCountChip.textContent = state.actionsLog.length;

  if (state.actionsLog.length === 0) {
    els.actionsLogList.innerHTML = `<div class="log-empty-msg">No actions in this session yet. Say a command to get started.</div>`;
    return;
  }

  let html = "";
  state.actionsLog.forEach((item) => {
    const badgeLabel = formatIntentionLabel(item.actionType).toUpperCase();
    const latText = item.latencyMs < 1 ? `${Math.round(item.latencyMs * 1000)} µs` : `${Math.round(item.latencyMs)} ms`;

    html += `
      <div class="log-card-item">
        <div class="log-card-top">
          <span class="log-action-badge">${badgeLabel}</span>
          <span class="log-time-stamp">${item.timestamp}</span>
        </div>
        <div class="log-card-heard">"${item.heard}"</div>
        <div class="log-card-executed">✓ ${item.executed}</div>
        <div class="log-card-meta">
          <span>Latency: ${latText}</span>
          <span style="color: var(--accent-green);">Cost: $0.00</span>
        </div>
      </div>
    `;
  });

  els.actionsLogList.innerHTML = html;
}

function formatCurrentTime() {
  const now = new Date();
  const pad = (n) => String(n).padStart(2, "0");
  return `${pad(now.getHours())}:${pad(now.getMinutes())}:${pad(now.getSeconds())}`;
}

// Update the dashboard metrics
function updateMetricsTelemetry(lastMs) {
  els.valLastDecision.textContent = lastMs < 1 ? `${Math.round(lastMs * 1000)} µs` : `${Math.round(lastMs)} ms`;

  if (state.latencies.length > 0) {
    const sorted = [...state.latencies].sort((a, b) => a - b);
    const mid = sorted[Math.floor(sorted.length / 2)];
    els.valP50.textContent = mid < 1 ? `${Math.round(mid * 1000)} µs` : `${Math.round(mid)} ms`;
  }

  updateMetricsUI();
}

function updateMetricsUI() {
  els.valCallsCount.textContent = state.totalCalls;
  els.valActionsCount.textContent = state.totalActions;
}
