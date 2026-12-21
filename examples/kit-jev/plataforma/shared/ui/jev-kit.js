/* JevKit — interface utilities shared by the Jev apps.
   Include:  <link rel="stylesheet" href="/_jev/jev.css">  and  <script src="/_jev/jev-kit.js"></script>
   Then:  JevKit.mountTopbar({ title, tagline });
   Calls: const data = await JevKit.api('/api/route', { ... });   // automatically records data._jev in the inspector
*/
(function () {
  'use strict';
  // the hub lives at jev.<domain>; each large app at jev-<app>.<domain>
  // inside the local library the host carries a port: using location.host preserves 127.0.0.1:5273
  const HUB = (() => { const h = location.hostname; const m = h.match(/^jev-[a-z0-9-]+\.(.+)$/); return location.protocol + '//' + (m ? 'jev.' + m[1] : location.host); })();
  const nf = (d) => new Intl.NumberFormat('en-US', { maximumFractionDigits: d, minimumFractionDigits: d });

  const fmt = {
    ms: (v) => (v == null || isNaN(v) ? '—' : v >= 10000 ? (v / 1000).toFixed(1) + ' s' : Math.round(v) + ' ms'),
    usd: (v) => {
      if (v == null || isNaN(v)) return '—';
      if (v === 0) return 'US$ 0';
      if (v < 0.01) return 'US$ ' + v.toFixed(6).replace(/0+$/, '').replace(/\.$/, '.0');
      return 'US$ ' + nf(v < 1 ? 4 : 2).format(v);
    },
    brl: (v) => new Intl.NumberFormat('pt-BR', { style: 'currency', currency: 'BRL' }).format(v || 0),
    pct: (p, d = 0) => (p == null || isNaN(p) ? '—' : nf(d).format(p * 100) + '%'),
    int: (v) => new Intl.NumberFormat('pt-BR').format(Math.round(v || 0)),
    num: (v, d = 1) => nf(d).format(v || 0),
  };

  function escapeHtml(s) {
    return String(s == null ? '' : s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  }

  function el(tag, attrs, children) {
    const n = document.createElement(tag);
    if (attrs) for (const [k, v] of Object.entries(attrs)) {
      if (v == null || v === false) continue;
      if (k === 'class') n.className = v;
      else if (k === 'html') n.innerHTML = v;
      else if (k === 'text') n.textContent = v;
      else if (k.startsWith('on') && typeof v === 'function') n.addEventListener(k.slice(2), v);
      else if (k === 'style' && typeof v === 'object') Object.assign(n.style, v);
      else n.setAttribute(k, v === true ? '' : v);
    }
    for (const c of [].concat(children || [])) if (c != null) n.append(c.nodeType ? c : document.createTextNode(c));
    return n;
  }

  function debounce(fn, ms) {
    let t; return function (...a) { clearTimeout(t); t = setTimeout(() => fn.apply(this, a), ms); };
  }

  // ---------------- metrics + topbar ----------------
  const metrics = { calls: 0, decisions: 0, cost: 0, custoProfessor: 0, motor: null, last: null, lat: [] };
  let topbarEls = null;

  function latClass(ms) { return ms == null ? '' : ms < 450 ? 'lat-good' : ms < 900 ? 'lat-mid' : 'lat-bad'; }

  function renderMetrics(flash) {
    if (!topbarEls) return;
    const { lat, dec, cost } = topbarEls;
    lat.className = 'jev-metric lat ' + latClass(metrics.last);
    lat.querySelector('b').textContent = metrics.last == null ? '—' : fmt.ms(metrics.last);
    dec.querySelector('b').textContent = fmt.int(metrics.decisions);
    // with the ALR engine the decision is local: the session cost is zero (teacher spend,
    // when any, stays in the inspector footer and does not enter the total)
    const isAlr = /^ALR/i.test(metrics.motor || '');
    cost.querySelector('b').textContent = isAlr ? 'free' : fmt.usd(metrics.cost);
    cost.title = isAlr
      ? 'ALR engine (local): no cloud cost' + (metrics.custoProfessor > 0 ? ' · teacher consulted: ' + fmt.usd(metrics.custoProfessor) : '')
      : 'Cost accumulated in this session on OpenRouter';
    if (flash) { lat.classList.remove('flash'); void lat.offsetWidth; lat.classList.add('flash'); }
  }

  const BOLT = '<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M13 2 3 14h7l-1 8 10-12h-7l1-8z"/></svg>';

  function mountTopbar(opts) {
    opts = opts || {};
    let bar = document.querySelector('.jev-topbar');
    if (!bar) { bar = el('header', { class: 'jev-topbar' }); document.body.prepend(bar); }
    bar.innerHTML = '';
    const brand = el('a', { class: 'jev-brand', href: opts.homeHref || '/', title: opts.title || 'Jev' }, [
      el('span', { class: 'jev-logo', html: BOLT + 'JEV' }),
      el('span', { class: 'jev-apptitle' }, [el('b', { text: opts.title || 'Jev Apps' }), el('span', { text: opts.tagline || 'Typed decisions in milliseconds' })]),
    ]);
    brand.style.textDecoration = 'none'; brand.style.color = 'inherit';
    const lat = el('span', { class: 'jev-metric lat', title: 'Latency of the last Jev decision (round trip to the model)' }, ['last decision', el('b', { text: '—' })]);
    const dec = el('span', { class: 'jev-metric opt', title: 'Questions answered by Jev in this session' }, ['decisions', el('b', { text: '0' })]);
    const cost = el('span', { class: 'jev-metric opt', title: 'Cost accumulated in this session on OpenRouter' }, ['cost', el('b', { text: 'US$ 0' })]);
    const insp = el('button', { class: 'jev-btn jev-btn--sm', type: 'button', title: 'See exactly what Jev received and answered', onclick: () => inspector.open() }, ['🔍 ', el('span', { class: 'jev-hide-mobile', text: 'See what Jev sees' })]);
    const arch = el('button', {
      class: 'jev-btn jev-btn--sm jev-arch-btn', type: 'button', 'aria-haspopup': 'dialog',
      title: 'See the architecture diagram: where Jev comes in and what it decides', 'aria-label': 'Architecture: see this app\'s diagram',
      onclick: async (e) => { const id = await currentDiagramId(opts.diagram); showDiagram(id || 'plataforma', { opener: arch, pointer: e.detail > 0 }); },
    }, [el('span', { class: 'jev-ico', html: DIAGRAM_ICON }), el('span', { class: 'lbl', text: 'Architecture' })]);
    const hub = el('a', { class: 'jev-btn jev-btn--sm jev-btn--ghost jev-hide-mobile', href: HUB + '/#/aula/kit-jev/kit-jev-100-apps', title: 'All Jev apps' }, ['All apps']);
    const extra = el('span', { class: 'row', style: { gap: '8px' } }, opts.actions || []);
    bar.append(brand, el('span', { class: 'spacer' }), extra, el('span', { class: 'jev-metrics' }, [lat, dec, cost]), insp, arch, hub);
    topbarEls = { lat, dec, cost };
    currentDiagramId(opts.diagram).then((id) => { if (id) arch.dataset.diagram = id; });
    renderMetrics();
    if (!document.querySelector('.jev-footer') && opts.footer !== false) {
      document.body.append(el('footer', { class: 'jev-footer' }, [
        el('span', { html: 'Made with <b class="jev-text">Jev</b> (TypeSafe) via OpenRouter · typed decisions with probabilities, no text generation' }),
        el('span', { html: `<a href="${HUB}">All your Jev apps</a>` }),
      ]));
    }
    return bar;
  }

  // ---------------- inspector ----------------
  const calls = [];
  let drawer, listEl, backdrop;

  function highlight(json) {
    return escapeHtml(json)
      .replace(/(&quot;(?:[^&]|&(?!quot;))*?&quot;)(\s*:)/g, '<span class="k">$1</span>$2')
      .replace(/(:\s*)(&quot;(?:[^&]|&(?!quot;))*?&quot;)/g, '$1<span class="s">$2</span>')
      .replace(/(:\s*)(-?\d+(?:\.\d+)?(?:e-?\d+)?)/gi, '$1<span class="n">$2</span>')
      .replace(/(:\s*)(true|false|null)/g, '$1<span class="b">$2</span>');
  }

  function ensureDrawer() {
    if (drawer) return;
    drawer = el('aside', { class: 'jev-drawer', role: 'dialog', 'aria-label': 'Jev inspector' });
    backdrop = el('div', { class: 'jev-drawer-backdrop', onclick: () => inspector.close() });
    const head = el('header', {}, [
      el('span', { class: 'jev-logo', html: BOLT + 'JEV' }),
      el('h3', { text: 'What Jev received and answered' }),
      el('span', { class: 'spacer', style: { flex: 1 } }),
      el('button', { class: 'jev-btn jev-btn--sm', type: 'button', onclick: () => inspector.close(), 'aria-label': 'Close' }, ['✕']),
    ]);
    listEl = el('div');
    const body = el('div', { class: 'body' }, [
      el('div', { class: 'explain', html: 'Jev does not write text. It receives a <b>state</b> (the data) and <b>typed questions</b> — <code>choice</code>, <code>score</code> (a rating on a scale) and <code>noul</code> (probability of yes) — and returns <b>probabilities</b> in a single pass. Below are this page’s real calls.' }),
      listEl,
    ]);
    drawer.append(head, body);
    document.body.append(drawer, backdrop);
    document.addEventListener('keydown', (e) => { if (e.key === 'Escape') inspector.close(); });
  }

  function renderCall(c, i) {
    const box = el('div', { class: 'jev-call' });
    const hd = el('div', { class: 'hd', html: `<span>#${c.n}</span><span><b>${c.n_questions}</b> question(s)</span><span>latency <b>${fmt.ms(c.latency_ms)}</b></span><span>cost <b>${fmt.usd(c.cost)}</b></span>${c.cached ? '<span class="jev-badge info">cache</span>' : ''}<span class="dim">${c.at}</span>${c.label ? `<span class="jev-badge violet">${escapeHtml(c.label)}</span>` : ''}` });
    const pre = el('pre');
    const tabs = el('div', { class: 'tabs' });
    const views = { 'Questions': c.request && c.request.questions, 'Answers': c.response && c.response.answers, 'State': c.request && c.request.state };
    let first = true;
    for (const [name, data] of Object.entries(views)) {
      const b = el('button', { type: 'button', class: first ? 'on' : '', text: name });
      b.onclick = () => { tabs.querySelectorAll('button').forEach((x) => x.classList.remove('on')); b.classList.add('on'); pre.innerHTML = highlight(JSON.stringify(data, null, 2)); };
      tabs.append(b);
      if (first) { pre.innerHTML = highlight(JSON.stringify(data, null, 2)); first = false; }
    }
    box.append(hd, tabs, pre);
    return box;
  }

  const inspector = {
    open() { ensureDrawer(); listEl.innerHTML = ''; if (!calls.length) listEl.append(el('div', { class: 'jev-empty', text: 'No calls yet. Use the app and come back here.' })); calls.slice(-25).reverse().forEach((c, i) => listEl.append(renderCall(c, i))); drawer.classList.add('open'); backdrop.classList.add('open'); },
    close() { if (!drawer) return; drawer.classList.remove('open'); backdrop.classList.remove('open'); },
    get calls() { return calls; },
  };

  function record(debug, label) {
    if (!debug) return;
    const list = Array.isArray(debug) ? debug : [debug];
    for (const d of list) {
      if (!d) continue;
      metrics.calls++;
      metrics.decisions += d.n_questions || 0;
      metrics.cost += d.cost || 0;
      metrics.custoProfessor += d.custo_professor || 0;
      if (d.provider) metrics.motor = d.provider;
      if (!d.cached && d.latency_ms != null) { metrics.last = d.latency_ms; metrics.lat.push(d.latency_ms); }
      calls.push({ ...d, n: metrics.calls, at: new Date().toLocaleTimeString('en-US'), label: label || d.label });
      if (calls.length > 60) calls.shift();
    }
    renderMetrics(true);
    if (drawer && drawer.classList.contains('open')) inspector.open();
  }

  // ---------------- architecture diagram (pop-up) ----------------
  // SVGs + index generated by report/build_arquiteturas.py into shared/ui/diagramas/ (served at /_jev/diagramas/).
  const DIAGRAM_ICON = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="3" width="7" height="6" rx="1.5"/><rect x="14" y="3" width="7" height="6" rx="1.5"/><rect x="8.5" y="15" width="7" height="6" rx="1.5"/><path d="M6.5 9v2.5h11V9M12 11.5V15"/></svg>';
  const DIAGRAM_ALIAS = { hub: 'plataforma' };
  const DG_LEGEND = [
    ['core', '⚡ JEV — where the AI decides'], ['#94a3b8', 'browser / person'], ['#60a5fa', 'logic in the browser'], ['#a78bfa', 'app server'],
    ['#34d399', 'local model (text)'], ['#fbbf24', 'external service'], ['#f472b6', 'data / state'], ['#9ca3af', 'infrastructure'],
  ];
  // while the pop-up is open, no keyboard/pointer event reaches the app (games, trackers, shortcuts)
  const DG_BLOCK = ['keydown', 'keyup', 'keypress', 'click', 'dblclick', 'auxclick', 'contextmenu', 'pointerdown', 'pointerup', 'pointermove', 'pointerover', 'pointerout',
    'mousedown', 'mouseup', 'mousemove', 'mouseover', 'mouseout', 'touchstart', 'touchmove', 'touchend', 'wheel', 'copy', 'cut', 'paste'];
  const DG_PASSIVE = new Set(['touchstart', 'touchmove', 'touchend', 'wheel']);
  let appIdP = null, dgIndexP = null, dlg = null, dgEls = null, dgState = null;

  function currentAppId() {
    if (!appIdP) appIdP = (async () => {
      const h = location.hostname;
      const m = h.match(/^jev-([a-z0-9-]+)\./);
      if (m) return m[1];
      if (/^jev\./.test(h)) return 'hub';
      try { const r = await fetch('/_jev/app.json', { cache: 'no-store' }); const j = await r.json(); return (j && j.app) || null; } catch { return null; }
    })();
    return appIdP;
  }
  async function currentDiagramId(explicit) {
    if (explicit) return explicit;
    const id = await currentAppId();
    return id ? DIAGRAM_ALIAS[id] || id : null;
  }
  function diagramIndex() {
    if (!dgIndexP) dgIndexP = fetch('/_jev/diagramas/index.json').then((r) => { if (!r.ok) throw new Error('HTTP ' + r.status); return r.json(); }).catch((e) => { dgIndexP = null; throw e; });
    return dgIndexP;
  }

  function dgGuard(e) {
    if (!dlg || !dlg.open) return;
    if (window.JevChamadas && window.JevChamadas.aberto()) return;
    const t = e.target;
    if (e.type === 'keydown' && e.key === 'Escape') { e.preventDefault(); closeDiagram(); }
    else if (e.type === 'pointerdown' || e.type === 'mousedown') dgState.downOnBackdrop = t === dlg;
    else if (e.type === 'click') {
      const act = t && t.closest && dlg.contains(t) ? t.closest('[data-dg-act]') : null;
      if (act && act.dataset.dgAct === 'close') closeDiagram();
      else if (act && act.dataset.dgAct === 'zoom') toggleZoom();
      else if (act && act.dataset.dgAct === 'tab') setDiagramTab(act.dataset.tab);
      else if (act && act.dataset.dgAct === 'jev-json') abrirChamadas('json');
      else if (act && act.dataset.dgAct === 'jev-cheia') abrirChamadas('tabela');
      else if (t === dlg && dgState.downOnBackdrop) closeDiagram(); // click on the dimmed backdrop
    }
    e.stopPropagation();
  }

  function ensureDialog() {
    if (dlg) return;
    const title = el('h2', { id: 'jev-dg-title' });
    const sub = el('span', { class: 'sub' });
    const svgLink = el('a', { class: 'jev-btn jev-btn--sm jev-btn--ghost jev-hide-mobile', target: '_blank', rel: 'noopener', title: 'Open the diagram alone, at full size, in a new tab' }, ['Full size ↗']);
    const zoom = el('button', { class: 'jev-btn jev-btn--sm', type: 'button', 'data-dg-act': 'zoom', 'aria-pressed': 'false', title: 'Toggle between fit-to-window and full size' }, ['Zoom in']);
    const close = el('button', { class: 'jev-btn jev-btn--sm', type: 'button', 'data-dg-act': 'close', 'aria-label': 'Close the diagram', title: 'Close (Esc)' }, ['✕']);
    const cap = el('p', { class: 'jev-dg-cap', id: 'jev-dg-cap' });
    const tabEx = el('button', { type: 'button', role: 'tab', 'data-dg-act': 'tab', 'data-tab': 'exemplo', id: 'jev-dg-tab-ex', 'aria-controls': 'jev-dg-view' }, ['⚡ How Jev decides']);
    const tabArq = el('button', { type: 'button', role: 'tab', 'data-dg-act': 'tab', 'data-tab': 'arq', id: 'jev-dg-tab-arq', 'aria-controls': 'jev-dg-view' }, ['🧩 Architecture']);
    const tabs = el('div', { class: 'jev-dg-tabs', role: 'tablist', 'aria-label': 'Diagram type' }, [tabEx, tabArq]);
    const img = el('img', { alt: '', decoding: 'async' });
    const hot = el('div', { class: 'jev-dg-hot', 'data-dg-act': 'jev-cheia', title: 'See this example\'s Jev calls: each question, its type and the JSON' }, [
      el('span', { class: 'jev-dg-hot-bts' }, [
        el('button', { type: 'button', class: 'jev-dg-hot-b', 'data-dg-act': 'jev-json', 'aria-label': 'See the JSON of the Jev calls' }, ['{ } JSON']),
        el('button', { type: 'button', class: 'jev-dg-hot-b', 'data-dg-act': 'jev-cheia', 'aria-label': 'See all the Jev calls fullscreen' }, ['⤢ Fullscreen']),
      ]),
    ]);
    const fig = el('div', { class: 'jev-dg-fig' }, [img, hot]);
    const scroll = el('div', { class: 'jev-dg-scroll', id: 'jev-dg-view', tabindex: '0', role: 'tabpanel', 'aria-label': 'Diagram (use the arrow keys to scroll)' }, [fig]);
    const why = el('p', { class: 'jev-dg-why' });
    const legend = el('div', { class: 'jev-dg-legend' }, DG_LEGEND.map(([c, t]) => c === 'core'
      ? el('span', { class: 'core' }, [el('i'), t])
      : el('span', {}, [el('i', { style: { borderColor: c, background: c + '1f' } }), t])));
    const appLink = el('a', { class: 'jev-btn jev-btn--sm jev-btn--primary', target: '_blank', rel: 'noopener' }, ['Open the demo ↗']);
    const allLink = el('a', { class: 'jev-btn jev-btn--sm jev-btn--ghost', target: '_blank', rel: 'noopener' }, ['See all diagrams ↗']);
    dlg = el('dialog', { class: 'jev-dg', 'aria-labelledby': 'jev-dg-title', 'aria-describedby': 'jev-dg-cap' }, [
      el('div', { class: 'jev-dg-panel' }, [
        el('header', { class: 'jev-dg-head' }, [
          el('span', { class: 'jev-logo', html: BOLT + 'JEV' }),
          el('div', { class: 'ttl' }, [title, sub]),
          el('span', { class: 'spacer' }), svgLink, zoom, close,
        ]),
        el('div', { class: 'jev-dg-body' }, [tabs, cap, scroll, el('p', { class: 'jev-dg-hint', text: '↔ Drag the diagram sideways to see everything.' }), why, legend]),
        el('footer', { class: 'jev-dg-foot' }, [el('span', { class: 'dim', text: 'Esc or click outside to close' }), el('span', { class: 'row', style: { gap: '8px' } }, [appLink, allLink])]),
      ]),
    ]);
    dlg.addEventListener('close', () => { if (!dlg.open) cleanupDiagram(); });
    dlg.addEventListener('cancel', () => { /* Android back key etc.: let it close; cleanup runs on the close event */ });
    document.body.append(dlg);
    dgEls = { title, sub, svgLink, zoom, cap, img, scroll, why, appLink, allLink, tabs, tabEx, tabArq, legend, hot, fig };
  }

  function toggleZoom(force) {
    const on = force != null ? force : !dgEls.scroll.classList.contains('zoom');
    dgEls.scroll.classList.toggle('zoom', on);
    dgEls.zoom.setAttribute('aria-pressed', String(on));
    dgEls.zoom.textContent = on ? 'Fit to window' : 'Zoom in';
  }

  async function showDiagram(id, opts) {
    opts = opts || {};
    let idx;
    try { idx = await diagramIndex(); } catch { toast('Could not load the diagram right now. Try again in a moment.', 'err'); return false; }
    if (!idx[id]) { if (id) toast('This app has no diagram of its own yet — showing the overview.'); id = 'plataforma'; }
    const d = idx[id];
    if (!d) return false;
    ensureDialog();
    const E = dgEls;
    E.title.textContent = `${d.emoji} ${d.titulo}`;
    E.cap.textContent = d.legenda;
    E.why.innerHTML = '<b>⚡ Jev\'s role here:</b> ' + escapeHtml(d.jev);
    E.tabs.hidden = !d.exemplo;
    dgCur = { id, d };
    setDiagramTab(opts.tab || (d.exemplo ? 'exemplo' : 'arq'));
    E.allLink.href = `${HUB}/arquiteturas.html#${encodeURIComponent(id)}`;
    const link = String(d.link || '').replace(/exemplo\.com/, location.hostname.replace(/^jev(-[a-z0-9-]+)?\./, ''));
    const own = (() => { try { return new URL(link).hostname === location.hostname; } catch { return true; } })();
    E.appLink.href = link; E.appLink.hidden = own || id === 'plataforma';
    if (!dlg.open) {
      dgState = { opener: opts.opener || document.activeElement, pointer: !!opts.pointer, downOnBackdrop: false, id };
      for (const t of DG_BLOCK) window.addEventListener(t, dgGuard, DG_PASSIVE.has(t) ? { capture: true, passive: true } : true);
      document.documentElement.classList.add('jev-dg-lock');
      dlg.showModal();
      E.scroll.focus({ preventScroll: true });
      document.dispatchEvent(new CustomEvent('jev:diagram', { detail: { open: true, id } }));
    } else dgState.id = id;
    return true;
  }

  // "exemplo" tab: the input → Jev → output diagram with a real example (<id>-exemplo.svg); "arq" tab: the architecture (<id>.svg)
  let dgCur = null;
  function setDiagramTab(tab) {
    if (!dgCur || !dgEls) return;
    const { id, d } = dgCur, E = dgEls;
    const ex = tab === 'exemplo' && d.exemplo;
    const nome = encodeURIComponent(id) + (ex ? '-exemplo' : '');
    E.img.src = `/_jev/diagramas/${nome}.svg`;
    E.img.width = ex ? d.exemplo.w : d.w; E.img.height = ex ? d.exemplo.h : d.h;
    E.img.alt = ex ? `How Jev decides in ${d.titulo}, in a real example. ${d.exemplo.resumo}` : `Architecture diagram of ${d.titulo}. Jev: ${d.chamadas}; decides ${d.decide}.`;
    E.svgLink.href = E.img.src;
    E.sub.textContent = ex ? 'Real example · what goes in, what Jev decides and what comes out'
      : id === 'plataforma' ? 'Platform architecture · the path of every Jev decision' : 'Architecture · where Jev comes in and what it decides';
    E.legend.hidden = !!ex;
    const box = ex ? d.exemplo.jev_box : d.jev_box, W = ex ? d.exemplo.w : d.w, H = ex ? d.exemplo.h : d.h;
    E.hot.hidden = !box || !d.exemplo; // with no captured example there is no JSON to show
    if (box && d.exemplo) Object.assign(E.hot.style, { left: `${(box[0] / W) * 100}%`, top: `${(box[1] / H) * 100}%`, width: `${(box[2] / W) * 100}%`, height: `${(box[3] / H) * 100}%` });
    for (const [b, on] of [[E.tabEx, !!ex], [E.tabArq, !ex]]) { b.setAttribute('aria-selected', String(on)); b.tabIndex = on ? 0 : -1; }
    E.scroll.setAttribute('aria-labelledby', ex ? 'jev-dg-tab-ex' : 'jev-dg-tab-arq');
    toggleZoom(false);
    E.scroll.scrollLeft = 0; E.scroll.scrollTop = 0;
  }

  let chamadasP = null;
  function abrirChamadas(aba) {
    if (!dgCur) return;
    if (!chamadasP) chamadasP = new Promise((ok, falha) => {
      if (window.JevChamadas) return ok();
      const sc = document.createElement('script');
      sc.src = '/_jev/jev-chamadas.js'; sc.onload = () => ok(); sc.onerror = () => { chamadasP = null; falha(new Error('jev-chamadas.js')); };
      document.head.append(sc);
    });
    chamadasP.then(() => window.JevChamadas.abrir(dgCur.id, { aba, base: '/_jev/diagramas' })).catch(() => toast('Could not open the Jev calls right now.', 'err'));
  }

  function cleanupDiagram() {
    if (!dgState) return;
    const st = dgState; dgState = null;
    for (const t of DG_BLOCK) window.removeEventListener(t, dgGuard, true);
    document.documentElement.classList.remove('jev-dg-lock');
    const op = st.opener;
    if (op && op.isConnected && op.focus) {
      // opened by keyboard: focus returns to the button. By mouse: drop focus so Space/Enter go back to the app (e.g. games)
      if (st.pointer) { if (document.activeElement === op) op.blur(); }
      else op.focus({ preventScroll: true });
    }
    document.dispatchEvent(new CustomEvent('jev:diagram', { detail: { open: false, id: st.id } }));
  }

  function closeDiagram() {
    if (!dlg || !dlg.open) return;
    dlg.close();
    cleanupDiagram();
  }

  // ---------------- API ----------------
  // The app can run in three places: on its own host (path "/"), inside the library
  // (/media/anexos/.../apps/<app>/public/) or in the mirror. Absolute calls "/api/…" only work in the
  // first case, so we rewrite them to the app path when the page sits under /apps/<app>/.
  function apiPath(path) {
    if (typeof path !== 'string' || !path.startsWith('/api/')) return path;
    try {
      const m = location.pathname.match(/^(.*\/apps\/[a-z0-9-]+\/)public\//);
      if (m) return m[1] + path.slice(1);   // .../apps/<app>/api/config
    } catch (_) {}
    return path;
  }

  async function api(path, body, opts) {
    opts = opts || {};
    path = apiPath(path);
    const init = { method: opts.method || (body === undefined ? 'GET' : 'POST'), headers: {} };
    if (body !== undefined) { init.headers['Content-Type'] = 'application/json'; init.body = JSON.stringify(body); }
    // The app server starts on first access (and may be restarting): GET retries before giving
    // up, otherwise the screen shows "could not load" because of a transient 404/502.
    const attempts = init.method === 'GET' ? 3 : 1;
    let res, data, lastError = null;
    for (let i = 0; i < attempts; i++) {
      try {
        res = await fetch(path, init);
        data = await res.json().catch(() => ({}));
        lastError = null;
        const transient = !res.ok && [404, 502, 503, 504].includes(res.status);
        if (transient && i < attempts - 1) { res = null; data = null; }
        else break;
      } catch (e) {
        lastError = e;
        if (i === attempts - 1) break;
      }
      await new Promise((r) => setTimeout(r, 350 * (i + 1) * (i + 1)));
    }
    if (lastError) {
      if (!opts.silent) toast('No connection to the server. Try again.', 'err');
      throw lastError;
    }
    if (!res.ok || data.ok === false) {
      const msg = data.error || `Error ${res.status}`;
      if (!opts.silent) toast(msg, 'err');
      const err = new Error(msg); err.status = res.status; err.code = data.code; err.data = data; throw err;
    }
    if (data._jev) record(data._jev, opts.label);
    return data;
  }

  function sse(url, handlers) {
    url = apiPath(url);
    let es, stopped = false, retry = 1000;
    function open() {
      es = new EventSource(url);
      es.onopen = () => { retry = 1000; handlers.open && handlers.open(); };
      es.onerror = () => { es.close(); handlers.error && handlers.error(); if (!stopped) setTimeout(open, retry = Math.min(retry * 2, 10000)); };
      for (const [ev, fn] of Object.entries(handlers)) {
        if (['open', 'error'].includes(ev)) continue;
        es.addEventListener(ev, (m) => { let d; try { d = JSON.parse(m.data); } catch { d = m.data; } if (d && d._jev) record(d._jev); fn(d); });
      }
    }
    open();
    return { close() { stopped = true; es && es.close(); } };
  }

  // ---------------- components ----------------
  function bars(container, probabilities, opts) {
    opts = opts || {};
    const labels = opts.labels || {};
    let entries = Object.entries(probabilities || {});
    if (opts.order !== 'keys') entries.sort((a, b) => b[1] - a[1]);
    else if (opts.keys) entries = opts.keys.map((k) => [k, (probabilities || {})[k] || 0]);
    if (opts.limit) entries = entries.slice(0, opts.limit);
    const topKey = opts.top || (Object.entries(probabilities || {}).sort((a, b) => b[1] - a[1])[0] || [])[0];
    let wrap = container.querySelector(':scope > .jev-bars');
    if (!wrap) { wrap = el('div', { class: 'jev-bars' }); container.innerHTML = ''; container.append(wrap); }
    const existing = new Map([...wrap.children].map((c) => [c.dataset.key, c]));
    const frag = [];
    for (const [k, p] of entries) {
      let row = existing.get(k);
      if (!row) {
        row = el('div', { class: 'jev-bar', 'data-key': k }, [
          el('span', { class: 'lbl', text: labels[k] || k, title: labels[k] || k }),
          el('span', { class: 'trk' }, [el('span', { class: 'fil' })]),
          el('span', { class: 'pct', text: '0%' }),
        ]);
      }
      const tone = (opts.tones && opts.tones[k]) || '';
      row.className = 'jev-bar' + (k === topKey ? ' top' : '') + (tone ? ' ' + tone : '');
      row.querySelector('.pct').textContent = fmt.pct(p);
      requestAnimationFrame(() => { row.querySelector('.fil').style.width = Math.max(0, Math.min(100, p * 100)) + '%'; });
      frag.push(row);
    }
    wrap.replaceChildren(...frag);
    return wrap;
  }

  function gauge(container, p, opts) {
    opts = opts || {};
    const v = Math.max(0, Math.min(1, p || 0));
    const color = opts.color || (opts.invert ? (v > .66 ? '#34d399' : v > .33 ? '#fbbf24' : '#f87171') : (v > .66 ? '#f87171' : v > .33 ? '#fbbf24' : '#34d399'));
    const r = 80, c = Math.PI * r;
    container.classList.add('jev-gauge');
    container.innerHTML = `<svg viewBox="0 0 200 115" role="img" aria-label="${escapeHtml(opts.label || '')} ${Math.round(v * 100)}%">
      <path d="M20 100 A80 80 0 0 1 180 100" fill="none" stroke="rgba(255,255,255,.08)" stroke-width="16" stroke-linecap="round"/>
      <path class="arc" d="M20 100 A80 80 0 0 1 180 100" fill="none" stroke="${color}" stroke-width="16" stroke-linecap="round" stroke-dasharray="${c}" stroke-dashoffset="${c}" style="transition: stroke-dashoffset .6s cubic-bezier(.2,.8,.2,1); filter: drop-shadow(0 0 8px ${color}66)"/>
    </svg><div class="gv" style="color:${color}">${Math.round(v * 100)}%</div>${opts.label ? `<div class="gl">${escapeHtml(opts.label)}</div>` : ''}`;
    requestAnimationFrame(() => requestAnimationFrame(() => { const a = container.querySelector('.arc'); if (a) a.style.strokeDashoffset = String(c * (1 - v)); }));
  }

  function scoreMeter(container, answer, opts) {
    opts = opts || {};
    const levels = opts.levels || Object.values(answer.legend || {});
    const n = levels.length || Object.keys(answer.probabilities || {}).length;
    const probs = answer.probabilities || {};
    container.innerHTML = '';
    const meter = el('div', { class: 'jev-score' });
    for (let i = 0; i < n; i++) {
      const p = probs[String(i)] || 0;
      const seg = el('div', { class: 'seg', title: `${levels[i] || i}: ${fmt.pct(p)}` }, [el('i', opts.colors && opts.colors[i] ? { style: { background: opts.colors[i] } } : null)]);
      meter.append(seg);
      requestAnimationFrame(() => { seg.firstChild.style.opacity = String(Math.min(1, answer.score >= i ? 1 : Math.max(0, 1 - (i - answer.score)))); });
    }
    container.append(meter);
    if (opts.legend !== false && opts.short) container.append(el('div', { class: 'jev-score-legend' }, opts.short.map((s) => el('span', { text: s }))));
  }

  // ---------------- toast ----------------
  let toasts;
  function toast(msg, kind) {
    if (!toasts) { toasts = el('div', { class: 'jev-toasts', 'aria-live': 'polite' }); document.body.append(toasts); }
    const t = el('div', { class: 'jev-toast ' + (kind || ''), text: msg });
    toasts.append(t);
    setTimeout(() => { t.style.transition = 'opacity .3s'; t.style.opacity = '0'; setTimeout(() => t.remove(), 300); }, kind === 'err' ? 5200 : 3200);
  }

  window.JevKit = { fmt, escapeHtml, el, debounce, mountTopbar, inspector, record, api, sse, bars, gauge, scoreMeter, toast, metrics, HUB, showDiagram, closeDiagram, currentDiagramId };
})();
