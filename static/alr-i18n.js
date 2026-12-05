/*
 * ALR Playground i18n (EN <-> PT-BR).
 *
 * The server renders Portuguese as the source language. This layer translates
 * text nodes and a small set of attributes in place, keeps the original values
 * so the user can switch back, and observes dynamically inserted content.
 *
 * English is the default language. Portuguese is opt-in, either through the
 * PT | EN switcher, the `?lang=pt` query parameter or the stored preference.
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
  var current = 'en';
  var applying = false;
  var textOriginals = new WeakMap();
  var attrOriginals = new WeakMap();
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

    if (!textOriginals.has(node)) textOriginals.set(node, value);
    var leading = (value.match(/^\s*/) || [''])[0];
    var trailing = (value.match(/\s*$/) || [''])[0];
    var next = leading + translated + trailing;
    lastTranslated.set(node, next);
    node.nodeValue = next;
  }

  function translateAttributes(element) {
    if (!element || element.nodeType !== 1 || isSkipped(element)) return;
    var stored = attrOriginals.get(element);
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
      if (!stored) {
        stored = {};
        attrOriginals.set(element, stored);
      }
      if (!Object.prototype.hasOwnProperty.call(stored, name)) stored[name] = original;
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

  function restoreText(node) {
    if (!node || node.nodeType !== 3) return;
    if (textOriginals.has(node)) {
      node.nodeValue = textOriginals.get(node);
      lastTranslated.delete(node);
    }
  }

  function restore(root) {
    if (!root) return;
    if (root.nodeType === 3) {
      restoreText(root);
      return;
    }
    if (root.nodeType !== 1 && root.nodeType !== 9) return;
    if (root.nodeType === 1) restoreAttributes(root);

    var walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, null);
    var node = walker.nextNode();
    while (node) {
      restoreText(node);
      node = walker.nextNode();
    }
    if (root.querySelectorAll) {
      var elements = root.querySelectorAll('[placeholder],[title],[aria-label],[alt]');
      for (var i = 0; i < elements.length; i += 1) restoreAttributes(elements[i]);
    }
  }

  function restoreAttributes(element) {
    var stored = attrOriginals.get(element);
    if (!stored) return;
    for (var name in stored) {
      if (Object.prototype.hasOwnProperty.call(stored, name)) {
        element.setAttribute(name, stored[name]);
      }
    }
    attrOriginals.delete(element);
  }

  function updateSwitcher() {
    var buttons = document.querySelectorAll('#alr-lang-switch [data-lang]');
    for (var i = 0; i < buttons.length; i += 1) {
      var active = buttons[i].getAttribute('data-lang') === current;
      buttons[i].classList.toggle('active', active);
      buttons[i].setAttribute('aria-pressed', active ? 'true' : 'false');
    }
  }

  function setLanguage(lang, persist) {
    current = lang === 'pt' ? 'pt' : 'en';
    if (persist !== false) {
      try {
        localStorage.setItem('alr_lang', current);
      } catch (_) {}
    }
    document.documentElement.lang = current === 'en' ? 'en' : 'pt-BR';
    document.title = current === 'en' ? translateValue(titleOriginal) || titleOriginal : titleOriginal;

    applying = true;
    if (current === 'en') walk(document.body);
    else restore(document.body);
    applying = false;

    updateSwitcher();
    window.dispatchEvent(new CustomEvent('alr:language', { detail: { lang: current } }));
  }

  function buildSwitcher() {
    if (document.getElementById('alr-lang-switch')) return;
    var wrap = document.createElement('div');
    wrap.id = 'alr-lang-switch';
    wrap.setAttribute('data-i18n-skip', '');
    wrap.setAttribute('role', 'group');
    wrap.setAttribute('aria-label', 'Language');
    wrap.className = 'alr-lang-switch';
    wrap.innerHTML =
      '<button type="button" data-lang="en" title="English">EN</button>' +
      '<span aria-hidden="true">|</span>' +
      '<button type="button" data-lang="pt" title="Português">PT</button>';

    var host = document.querySelector('.topbar-actions-group');
    if (host) {
      host.insertBefore(wrap, host.firstChild);
    } else {
      wrap.classList.add('alr-lang-floating');
      document.body.appendChild(wrap);
    }

    wrap.addEventListener('click', function (event) {
      var button = event.target.closest('button[data-lang]');
      if (!button) return;
      setLanguage(button.getAttribute('data-lang'));
    });
    updateSwitcher();
  }

  function installStyles() {
    if (document.getElementById('alr-i18n-style')) return;
    var style = document.createElement('style');
    style.id = 'alr-i18n-style';
    style.textContent =
      '.alr-lang-switch{display:inline-flex;align-items:center;gap:4px;padding:3px 7px;border:1px solid var(--border-active,#2b3644);border-radius:7px;background:var(--bg-card,#0f141a);font:600 10px/1.2 var(--font-mono,monospace);color:var(--text-muted,#8b9bb4)}' +
      '.alr-lang-switch button{background:none;border:0;color:inherit;font:inherit;padding:3px 5px;cursor:pointer;border-radius:4px}' +
      '.alr-lang-switch button.active{background:var(--accent-lime,#bbfb00);color:#05080a}' +
      '.alr-lang-switch button:hover{color:var(--text-main,#f1f5f9)}' +
      '.alr-lang-switch span{opacity:.35}' +
      '.alr-lang-floating{position:fixed;top:12px;right:14px;z-index:2147483000;box-shadow:0 4px 18px rgba(0,0,0,.45)}' +
      '@media(max-width:700px){.alr-lang-switch{font-size:9px;padding:2px 5px}}';
    document.head.appendChild(style);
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
      if (applying || current !== 'en') return;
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
    installStyles();
    buildSwitcher();
    observe();
    // English is the default. Only an explicit choice switches to Portuguese.
    var saved = 'en';
    var urlLang = null;
    try {
      urlLang = new URLSearchParams(window.location.search).get('lang');
    } catch (_) {}
    try {
      var stored = localStorage.getItem('alr_lang');
      saved = urlLang === 'en' || urlLang === 'pt' ? urlLang : stored === 'pt' ? 'pt' : 'en';
    } catch (_) {
      saved = urlLang === 'pt' ? 'pt' : 'en';
    }
    fetch('/static/alr-i18n-en.json', { cache: 'no-cache' })
      .then(function (response) { return response.ok ? response.json() : {}; })
      .then(function (data) {
        dictionary = data || {};
        setLanguage(saved, urlLang === 'en' || urlLang === 'pt');
        markReady();
      })
      .catch(function () {
        dictionary = {};
        setLanguage('en', false);
        markReady();
      });
  }

  window.AlrI18n = {
    setLanguage: setLanguage,
    getLanguage: function () { return current; },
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
