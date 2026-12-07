/*
 * ALR Playground English compatibility layer.
 *
 * The server renders Portuguese as the source language. This layer translates
 * legacy text and attributes in place and observes dynamically inserted content.
 *
 * English is the only interface language. User data and semantic inputs retain their original language.
 *
 * Technical content (script/style/pre/code/textarea and .cli-code-block) is
 * never translated.
 */
(function () {
  'use strict';

  var SKIP_SELECTOR =
    'script,style,pre,code,kbd,samp,textarea,[data-i18n-skip],.cli-code-block,.code-block,.json-view,.mono';
  var ATTRS = ['placeholder', 'title', 'aria-label', 'alt'];
  var dictionary = {};
  var applying = false;
  var lastTranslated = new WeakMap();
  var titleOriginal = document.title;
  var observer = null;
  var ready = false;
  var readyCallbacks = [];

  var RULES = [
    [/^(\d+)\s+resultados?$/i, '$1 results'],
    [/^(\d+)\s+itens$/i, '$1 items'],
    [/^(\d+)\s+linhas?$/i, '$1 rows'],
    [/^Erro:\s*/i, 'Error: '],
    [/^Falha ao\s+/i, 'Failed to '],
    [/^Concluído$/i, 'Completed'],
    [/^Carregando\.\.\.$/i, 'Loading...'],
    [/^Processando\.\.\.$/i, 'Processing...'],
    [/^(\d+)\s+decisões$/i, '$1 decisions'],
    [/^(\d+)\s+lotes? de exemplo$/i, '$1 example batches'],
    [/^(\d+)\s+apps de decisão tipada$/i, '$1 typed-decision apps'],
    [/^(\d+)\s+apps completos do kit$/i, '$1 complete apps from the kit'],
    [/^(\d+)\s+de\s+(\d+)$/i, '$1 of $2'],
    [/^Gerado em (.+)$/i, 'Generated on $1'],
    [/^Não foi possível carregar o catálogo: (.+)$/i, 'Could not load the catalog: $1'],
    [/^Falha no teste dos modelos: (.+)$/i, 'Model test failed: $1'],
    [/^erro: (.+)$/i, 'error: $1'],
    [/^ALR ok · (\d+) perguntas em (.+)$/i, 'ALR ok · $1 questions in $2'],
    // Decision view: sentences composed around values, previews and counters.
    [/^RESPOSTA DA DECISÃO$/i, 'DECISION RESPONSE'],
    [/^NÍVEL (\d+)$/i, 'Level $1'],
    [/^Nível (\d+)$/i, 'Level $1'],
    [/^Nível (\d+) \((.+)\)$/i, 'Level $1 ($2)'],
    [/^Confiança de (.+)$/i, 'Confidence of $1'],
    [/^Confiança: (.*)\(limiar: (.+)\)$/i, 'Confidence: $1(threshold: $2)'],
    [/^Pontuação (.+)$/i, 'Score $1'],
    [/^Escolheu (.+)$/i, 'Chose $1'],
    [/^Despachar para (.+)$/i, 'Dispatch to $1'],
    [/^Sim com probabilidade de$/i, 'Yes with probability of'],
    [/^Escolha mais provável '(.+)' \((.+)\) com (.+) de confiança$/i, "Most likely choice '$1' ($2) with $3 confidence"],
    [/^Probabilidade Sim \((.+)\) está abaixo do limiar exigido \((.+)\)$/i, 'Yes probability ($1) is below the required threshold ($2)'],
    [/^(\d+)\s+Presets Calibrados$/i, '$1 Calibrated Presets'],
    [/^(\d+)\s+Presets$/i, '$1 Presets'],
    [/^(\d+)\s+dispositivos$/i, '$1 devices'],
    [/^(\d+)\s+licenças$/i, '$1 licenses'],
    [/^([\d.,]+k?)\s+linhas$/i, '$1 rows'],
    [/^(\d+)\s+Perguntas em Paralelo$/i, '$1 Questions in Parallel'],
    [/^(\d+)\s+Ramos? \/ (.+)$/i, '$1 Branches / $2'],
    [/^(.+?)% Seguro$/i, '$1% Safe'],
    [/^Executando\.\.\.$/i, 'Running...'],
    // Generated example payload lines.
    [/^Linha #(\d+): Auditoria de pacote transacional \[hash: 0x(.+)\] status: OK latency: (\d+)us$/i, 'Line #$1: Transactional packet audit [hash: 0x$2] status: OK latency: $3us']
  ];

  function normalize(value) {
    return (value || '').replace(/\s+/g, ' ').trim();
  }

  function isSkipped(node) {
    var element = node.nodeType === 1 ? node : node.parentElement;
    return !!(element && element.closest && element.closest(SKIP_SELECTOR));
  }

  function translateValue(raw) {
    var normalized = normalize(raw);
    if (!normalized) return null;
    if (Object.prototype.hasOwnProperty.call(dictionary, normalized)) {
      return dictionary[normalized];
    }
    for (var i = 0; i < RULES.length; i += 1) {
      if (RULES[i][0].test(normalized)) {
        return normalized.replace(RULES[i][0], RULES[i][1]);
      }
    }
    return null;
  }

  function translateText(node) {
    if (!node || node.nodeType !== 3 || isSkipped(node)) return;
    var value = node.nodeValue;
    if (!value || !/[A-Za-zÀ-ÿ]/.test(value)) return;
    if (lastTranslated.get(node) === value) return;
    var translated = translateValue(value);
    if (translated === null || translated === normalize(value)) return;

    var leading = (value.match(/^\s*/) || [''])[0];
    var trailing = (value.match(/\s*$/) || [''])[0];
    var next = leading + translated + trailing;
    lastTranslated.set(node, next);
    node.nodeValue = next;
  }

  function translateAttributes(element) {
    if (!element || element.nodeType !== 1 || isSkipped(element)) return;
    for (var i = 0; i < ATTRS.length; i += 1) {
      var name = ATTRS[i];
      var original = element.getAttribute(name);
      if (!original) continue;
      var translated = translateValue(original);
      // Never write a value that is already in place: the mutation it would
      // trigger re-enters this function and loops forever whenever the
      // dictionary maps a string to itself (for example
      // "System 1 Online (< 20 µs)").
      if (translated === null || translated === normalize(original)) continue;
      if (element.getAttribute(name) === translated) continue;
      element.setAttribute(name, translated);
    }
  }

  function walk(root) {
    if (!root) return;
    if (root.nodeType === 3) {
      translateText(root);
      return;
    }
    if (root.nodeType !== 1 && root.nodeType !== 9) return;
    if (root.nodeType === 1) translateAttributes(root);

    var walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, null);
    var node = walker.nextNode();
    while (node) {
      translateText(node);
      node = walker.nextNode();
    }
    if (root.querySelectorAll) {
      var elements = root.querySelectorAll('[placeholder],[title],[aria-label],[alt]');
      for (var i = 0; i < elements.length; i += 1) translateAttributes(elements[i]);
    }
  }

  function setLanguage() {
    try { localStorage.removeItem('alr_lang'); } catch (_) {}
    document.documentElement.lang = 'en';
    document.title = translateValue(titleOriginal) || titleOriginal;
    applying = true;
    try { walk(document.body); } finally { applying = false; }
    window.dispatchEvent(new CustomEvent('alr:language', { detail: { lang: 'en' } }));
  }

  function startObserving() {
    if (!observer || !document.body) return;
    observer.observe(document.body, {
      childList: true,
      subtree: true,
      characterData: true,
      attributes: true,
      attributeFilter: ATTRS
    });
  }

  function observe() {
    if (observer || !document.body) return;
    observer = new MutationObserver(function (mutations) {
      if (applying) return;
      // Our own DOM writes queue new records; pausing the observer around the
      // pass keeps a translation that maps a value to itself from feeding
      // back into an endless loop that freezes the page.
      observer.disconnect();
      try {
        for (var i = 0; i < mutations.length; i += 1) {
          var mutation = mutations[i];
          if (mutation.type === 'childList') {
            for (var j = 0; j < mutation.addedNodes.length; j += 1) {
              var added = mutation.addedNodes[j];
              if (added.nodeType === 1 || added.nodeType === 3) walk(added);
            }
          } else if (mutation.type === 'characterData') {
            translateText(mutation.target);
          } else if (mutation.type === 'attributes') {
            translateAttributes(mutation.target);
          }
        }
      } finally {
        startObserving();
      }
    });
    startObserving();
  }

  function onReady(callback) {
    if (typeof callback !== 'function') return;
    if (ready) callback();
    else readyCallbacks.push(callback);
  }

  function markReady() {
    ready = true;
    var pending = readyCallbacks.splice(0);
    for (var i = 0; i < pending.length; i += 1) pending[i]();
  }

  function init() {
    document.documentElement.lang = 'en';
    observe();
    fetch('/static/alr-i18n-en.json', { cache: 'no-cache' })
      .then(function (response) { return response.ok ? response.json() : {}; })
      .then(function (data) {
        dictionary = data || {};
        setLanguage();
        markReady();
      })
      .catch(function () {
        dictionary = {};
        setLanguage();
        markReady();
      });
  }

  window.AlrI18n = {
    setLanguage: setLanguage,
    getLanguage: function () { return 'en'; },
    translate: function (text) { return translateValue(text) || text; },
    isReady: function () { return ready; },
    onReady: onReady
  };

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();
