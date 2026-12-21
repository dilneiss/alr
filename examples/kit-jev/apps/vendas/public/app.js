(function () {
  'use strict';
  const { fmt, el, api, toast } = JevKit;
  JevKit.mountTopbar({ title: 'Sales Copilot', tagline: 'Real-time objection and buying-signal detection' });

  const $ = (id) => document.getElementById(id);
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const mean = (a) => (a.length ? a.reduce((x, y) => x + y, 0) / a.length : null);
  const MAX_CALLS = 300;                  // analysis cap per session (≈ US$ 0.03)
  const SR = window.SpeechRecognition || window.webkitSpeechRecognition;
  const REDUCED_MOTION = !!(window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches);

  // terminal colors (same as style.css; here for the SVG and animations)
  const K = { amber: '#FF9F1C', green: '#00D26A', red: '#FF3B3B', blue: '#3D8BFD', grey: '#8A8A8A', ink: '#EDEDED' };
  // sentiment 0–4: red → gray → green
  const SENT_COLORS = ['#FF3B3B', '#FF7A59', '#9A9A9A', '#6FE3A4', '#00D26A'];
  // each copilot card is an "order" with its function key
  const ORDER = {
    objection: { f: 'F1', name: 'Address', color: K.red, css: 'var(--red)', desc: 'the customer raised an objection' },
    signal: { f: 'F2', name: 'Close', color: K.green, css: 'var(--green)', desc: 'the customer showed buying intent' },
    risk: { f: 'F3', name: 'Recover', color: K.amber, css: 'var(--amber)', desc: 'real risk of losing the sale' },
    suggestion: { f: 'F4', name: 'Guide', color: K.blue, css: 'var(--blue)', desc: 'no objection: the next conversational step' },
  };
  // short objection codes (flags on the quote chart)
  const OBJ_CODES = { price: 'PRC', time_priority: 'TIM', trust_in_result: 'TRU', needs_partner: 'PAR', already_uses_competitor: 'COM', does_not_see_value: 'VAL', bad_timing: 'BAD' };
  const OBJECTION_LABEL = { none: 'No objection', price: 'Price', time_priority: 'Time / priority', trust_in_result: 'Confidence in results', needs_partner: 'Needs partner approval', already_uses_competitor: 'Already uses a competitor', does_not_see_value: 'Does not see the value', bad_timing: 'Bad timing' };
  const STAGE_LABEL = { opening: 'Opening', discovery: 'Discovery', presentation: 'Presentation', negotiation: 'Negotiation', closing: 'Close' };
  const objectionLabel = (id) => OBJECTION_LABEL[id] || CFG.objections[id]?.label || id;
  const stageLabel = (id) => STAGE_LABEL[id] || CFG.stages.find((stage) => stage.id === id)?.label || id;
  const sentimentLabel = (label) => label;
  const ICO = {
    play: '<svg viewBox="0 0 16 16" fill="currentColor"><path d="M4 2.5v11l9.5-5.5z"/></svg>',
    pause: '<svg viewBox="0 0 16 16" fill="currentColor"><path d="M3.5 2.5h3.2v11H3.5zM9.3 2.5h3.2v11H9.3z"/></svg>',
    stop: '<svg viewBox="0 0 16 16" fill="currentColor"><path d="M3 3h10v10H3z"/></svg>',
    reset: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M8.6 3.1a5 5 0 1 1-5.4 3.6"/><path d="M4.6 1.2 8.9 3.2 5.9 6.9" stroke-linejoin="miter"/></svg>',
    mic: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6"><rect x="5.6" y="1.4" width="4.8" height="8.4" rx="2.4" fill="currentColor" stroke="none"/><path d="M3.3 7.6a4.7 4.7 0 0 0 9.4 0M8 12.3v2.4M5.3 14.7h5.4"/></svg>',
    rec: '<svg viewBox="0 0 16 16" fill="currentColor"><circle cx="8" cy="8" r="4.5"/></svg>',
    bolt: '<svg viewBox="0 0 24 24" fill="currentColor"><path d="M13 2 3 14h7l-1 8 10-12h-7l1-8z"/></svg>',
  };
  const ico = (n) => el('span', { class: 'ki', 'aria-hidden': 'true', html: ICO[n] });

  let CFG = null;
  let C = null;                           // current call
  const S = { speed: 1, who: 'customer', calls: 0, gen: 0, script: 'a', capped: false };
  const SIM = { on: false, paused: false, timer: null, R: null, turn: 0, word: 0, words: [], cur: null, partials: 0, lastPartial: 0 };
  const MIC = { on: false, rec: null, cur: null, deb: null, fatal: false, lastPartial: '' };

  const initials = (n) => (String(n || '?').trim().split(/\s+/).map((w) => w[0]).filter(Boolean).slice(0, 2).join('') || '?').toUpperCase();
  const mmss = (ms) => { const s = Math.max(0, Math.floor(ms / 1000)); return `${String(Math.floor(s / 60)).padStart(2, '0')}:${String(s % 60).padStart(2, '0')}`; };
  const excerpt = (s, n = 70) => (s.length > n ? s.slice(0, n - 1).trimEnd() + '…' : s);
  // the "ticker symbol" for each call, taken from the company name (OdontoVida → ODNT)
  function symbolOf(R) {
    const companyName = String((R && R.customer && R.customer.company) || (R && R.short) || '').split('(')[0].trim();
    const words = companyName.split(/\s+/).filter(Boolean);
    const base = (words.length > 1 ? words[words.length - 1] : words[0] || '').normalize('NFD').replace(/[^A-Za-z]/g, '').toUpperCase();
    if (!base) return 'CALL';
    const s = (base[0] + base.slice(1).replace(/[AEIOUY]/g, '')).slice(0, 4);
    return s.length >= 3 ? s : base.slice(0, 4);
  }
  // flash a value when it changes (green = better, red = worse); nothing with reduced motion
  function flash(node, good) {
    if (REDUCED_MOTION || !node || !node.animate) return;
    const c = good ? 'rgba(0,210,106,.34)' : 'rgba(255,59,59,.34)';
    node.animate([{ backgroundColor: c }, { backgroundColor: 'rgba(0,0,0,0)' }], { duration: 900, easing: 'ease-out' });
  }
  // mark a number's direction: up/down, and whether that is good or bad for the sale
  function tick(node, v, before, badWhenUp) {
    if (before == null || Math.abs(v - before) < 0.005) { node.dataset.dir = 'flat'; return; }
    const rising = v > before, good = rising !== !!badWhenUp;
    node.dataset.dir = rising ? 'up' : 'down';
    node.dataset.tone = good ? 'pos' : 'neg';
    flash(node, good);
  }
  const arrow = (v, before) => (before == null || Math.abs(v - before) < 0.005 ? '' : v > before ? '▲' : '▼');

  // ---------------- call ----------------
  function newCall(persona, scriptId) {
    S.gen++;
    C = { gen: S.gen, scriptId: scriptId || null, persona, turns: [], u: 0, finals: [], maxStage: -1, lat: [], cost: 0, calls: 0, pend: 0, startedAt: performance.now(), feed: new Map(), q: null, prev: null };
    $('transcript').innerHTML = '';
    $('feed').replaceChildren(emptyFeed());
    $('feed-count').textContent = '';
    $('p-av').textContent = persona.sym || initials(persona.name); $('p-av').style.setProperty('--ac', persona.color || '#9ca3af'); delete $('p-av').dataset.idle;
    $('p-name').textContent = persona.name; $('p-meta').textContent = persona.meta;
    resetRadar();
    drawChart($('chart'), [], 10);
    ui();
  }
  function emptyTranscript() {
    return el('div', { class: 't-empty' }, [
    el('div', { class: 't-empty-hd' }, ['No call on the timeline', el('i', { class: 'cur', 'aria-hidden': 'true' })]),
    el('div', { html: 'Choose a <b>call</b> from the shortcut bar to simulate with live captions, turn on the <b>microphone</b>, or type a customer line below.' }),
    ]);
  }
  function emptyFeed() {
    return el('div', { class: 'feed-empty' }, [
    el('p', { html: 'Prompts appear here when the customer raises an <b>objection</b> or shows a <b>buying signal</b>, with suggested wording for the salesperson.' }),
      el('ul', { class: 'fe-keys' }, Object.entries(ORDER).map(([k, o]) => el('li', { style: `--c:${o.css}`, 'data-type': k }, [el('kbd', { text: o.f }), el('b', { text: o.name }), el('span', { text: o.desc })]))),
    ]);
  }

  function addTurn(speaker) {
    const t = { id: C.turns.length, speaker, line: '', final: false, seq: 0, applied: 0, u: 0, tEnd: 0 };
    if (speaker === 'customer') t.u = ++C.u;
    const name = speaker === 'customer' ? C.persona.name : C.persona.salesperson;
    t.txtEl = el('div', { class: 'txt' });
    t.tagsEl = speaker === 'customer' ? el('div', { class: 'tags' }) : null;
    t.el = el('div', { class: `b ${speaker} live`, 'data-turn': String(t.id), 'data-u': String(t.u || '') }, [
      el('span', { class: 'ts', text: mmss(performance.now() - C.startedAt) }), el('div', { class: 'who', text: name }), t.txtEl, t.tagsEl]);
    const tr = $('transcript');
    const emptyNode = tr.querySelector('.t-empty'); if (emptyNode) emptyNode.remove();
    tr.append(t.el);
    C.turns.push(t);
    scrollToEnd();
    return t;
  }
  function scrollToEnd() { const tr = $('transcript'); tr.scrollTop = tr.scrollHeight; }
  function setText(t, text) { t.line = text; t.txtEl.textContent = text; scrollToEnd(); }
  function finishTurn(t) { if (t.final) return; t.final = true; t.tEnd = performance.now(); t.el.classList.remove('live'); t.el.dataset.final = '1'; }

  // ---------------- Jev analysis ----------------
  async function analyzeTurn(t, partial) {
    if (!C || t.speaker !== 'customer') return;
    if (S.calls >= MAX_CALLS) return sessionLimit();
    const line = t.line.trim();
    if (line.length < CFG.limits.min_line) return;
    const gen = C.gen;
    const hist = C.turns.filter((x) => x.final && x !== t && x.line.trim()).slice(-CFG.limits.history).map((x) => ({ speaker: x.speaker, line: x.line }));
    const seq = ++t.seq;
    const wordCount = line.split(/\s+/).length;
    S.calls++; C.calls++; C.pend++;
    if (!partial) t.el.dataset.analysis = 'waiting';
    try {
      const r = await api('/api/analyze', { history: hist, line, partial, script: C.scriptId || undefined }, { silent: true, label: partial ? `partial · line ${t.u}` : `customer line ${t.u}` });
      if (!C || C.gen !== gen || seq < t.applied) return;
      t.applied = seq;
      r._line = line;
      applyResult(t, r, partial, wordCount);
    } catch (e) {
      if (!C || C.gen !== gen) return;
      if (!partial) delete t.el.dataset.analysis;
    toast(e instanceof TypeError ? 'No connection to the server. Try again.' : (e.message || 'Could not reach Jev.'), 'err'); // TypeError = fetch network error
      if (e.status === 429 || e.code === 'budget_exhausted' || e.code === 'rate_limited') { stopSimulation(); stopMic(); }
    } finally {
      if (C && C.gen === gen) C.pend--;
    }
  }

  function eventType(r) {
    if (r.objection.detected) return 'objection';
    if (r.buying_signal >= 0.6) return 'signal';
    if (r.risk_of_losing >= 0.7) return 'risk';
    return 'suggestion';
  }

  function applyResult(t, r, partial, wordCount) {
    t.analysis = r;
    if (!r.cached) C.lat.push(r.latency_ms);
    C.cost += r.cost || 0;
    bubbleTags(t, r, partial);
    updateRadar(r, partial);
    if (!partial) {
      C.finals.push({ u: t.u, line: t.line, x: r });
      C.maxStage = Math.max(C.maxStage, r.stage.index);
      $('radar').dataset.stageMax = CFG.stages[C.maxStage].id;
      $('q-n').textContent = String(C.finals.length);
      drawChart($('chart'), C.finals, 10);
    }
    upsertCard(t, r, partial, wordCount);
  $('rnote').innerHTML = `last analysis: <b>${r.cached ? 'cache' : fmt.ms(r.latency_ms)}</b> · ${C.calls} call${C.calls > 1 ? 's' : ''} · ${fmt.usd(C.cost)}`;
    tickerSet('lat', r.cached ? 'cache' : fmt.ms(r.latency_ms));
    tickerSet('cost', fmt.usd(C.cost));
    tickerSet('n', String(C.calls));
  }

  function bubbleTags(t, r, partial) {
    const tags = [];
    if (r.objection.detected) {
      const o = CFG.objections[r.objection.choice];
      tags.push(el('span', { class: 'tag obj' }, [`Objection · ${OBJECTION_LABEL[r.objection.choice] || o.label} `, el('i', { text: fmt.pct(r.objection.probability) })]));
    } else tags.push(el('span', { class: 'tag ok', text: 'no objection' }));
    if (r.buying_signal >= 0.5) tags.push(el('span', { class: 'tag buy' }, ['buying signal ', el('i', { text: fmt.pct(r.buying_signal) })]));
    tags.push(el('span', { class: 'tag lat' }, [ico('bolt'), r.cached ? 'cache' : fmt.ms(r.latency_ms)]));
    if (partial && !t.final) tags.push(el('span', { class: 'tag prov', text: 'mid-sentence…' }));
    t.tagsEl.replaceChildren(...tags);
    Object.assign(t.el.dataset, { analysis: partial ? 'partial' : 'final', objection: r.objection.choice, objectionP: String(r.objection.probability), signal: String(r.buying_signal), stage: r.stage.choice, alert: eventType(r) });
  }

  // ---------------- radar: quote, book, stage ----------------
  function resetRadar() {
    const qs = $('q-sym'); qs.textContent = C ? (C.persona.sym || '—') : '—';
    $('gauge').classList.add('idle');
    const ql = $('q-last'); ql.textContent = '—'; delete ql.dataset.dir;
  const qc = $('q-chg'); qc.textContent = C ? 'waiting for the first turn' : 'no quote'; delete qc.dataset.tone;
    $('q-tag').hidden = true;
    for (const id of ['q-open', 'q-max', 'q-min']) $(id).textContent = '—';
    $('q-n').textContent = '0';
    const st = $('stepper'); st.innerHTML = '';
    st.append(el('span', { class: 'fillbar' }), ...CFG.stages.map((e, i) => el('div', { class: 'st', 'data-i': String(i) }, [el('i'), el('span', { text: STAGE_LABEL[e.id] || e.label }), el('b')])));
    measureRail();
    $('b-signal').style.width = '0'; $('b-risk').style.width = '0';
    for (const id of ['v-signal', 'v-risk', 'v-sent']) { const n = $(id); n.textContent = '—'; delete n.dataset.dir; delete n.dataset.tone; n.removeAttribute('title'); n.classList.remove('hot'); }
    $('sent').replaceChildren(...[0, 1, 2, 3, 4].map(() => el('i')));
  $('rank').replaceChildren(el('li', { class: 'rk-empty', text: `Jev chooses from ${Object.keys(CFG.cards).length} prompts on each turn` }));
  $('rnote').textContent = 'waiting for the customer’s first turn';
    const ob = $('ob-now'); ob.className = 'ob-now'; ob.textContent = '—';
    const rd = $('radar'); delete rd.dataset.stage; delete rd.dataset.stageMax; delete rd.dataset.chance; delete rd.dataset.signal;
    updateLamps();
    tickerReset();
  }
  function updateQuote(r, partial) {
    const v = r.chance_to_close;
    const q = C.q || (C.q = { open: v, hi: v, lo: v, last: null });
    $('gauge').classList.remove('idle');
    q.hi = Math.max(q.hi, v); q.lo = Math.min(q.lo, v);
    const L = $('q-last');
    L.textContent = fmt.pct(v);
    if (q.last != null && Math.abs(v - q.last) >= 0.005) { L.dataset.dir = v > q.last ? 'up' : 'down'; flash(L, v > q.last); }
    else if (q.last == null) L.dataset.dir = 'flat';
    const d = v - q.open, pp = Math.round(Math.abs(d) * 100);
    const qc = $('q-chg');
    qc.textContent = pp === 0 ? '■ 0 p.p.' : `${d > 0 ? '▲ +' : '▼ −'}${pp} p.p.`;
  qc.title = 'Change since the opening quote (the call’s first reading)';
    qc.dataset.tone = pp === 0 ? 'flat' : d > 0 ? 'pos' : 'neg';
    $('q-tag').hidden = !partial;
    $('q-open').textContent = fmt.pct(q.open); $('q-max').textContent = fmt.pct(q.hi); $('q-min').textContent = fmt.pct(q.lo);
    tickerSet('chance', `${fmt.pct(v)} ${arrow(v, q.last)}${q.last != null && Math.abs(v - q.last) >= 0.005 ? (v > q.last ? '+' : '−') + Math.round(Math.abs(v - q.last) * 100) : ''}`, q.last == null || Math.abs(v - q.last) < 0.005 ? '' : v > q.last ? 'pos' : 'neg');
    q.last = v;
  }
  function updateRadar(r, partial) {
    const prev = C.prev || {};
    updateQuote(r, partial);
    const index = r.stage.index, highest = Math.max(index, C ? C.maxStage : 0);
    $('stepper').querySelectorAll('.st').forEach((s, i) => {
      s.classList.toggle('now', i === index); s.classList.toggle('seen', i !== index && i <= highest);
      s.querySelector('b').textContent = i === index ? fmt.pct(r.stage.probability) : '';
    });
    const sts = $('stepper').querySelectorAll('.st');
    if (sts.length > 1) $('stepper').querySelector('.fillbar').style.height = `${sts[highest].offsetTop - sts[0].offsetTop}px`;
    $('b-signal').style.width = `${Math.round(r.buying_signal * 100)}%`; $('v-signal').textContent = fmt.pct(r.buying_signal); tick($('v-signal'), r.buying_signal, prev.signal, false); $('v-signal').classList.toggle('hot', r.buying_signal >= 0.6);
    $('b-risk').style.width = `${Math.round(r.risk_of_losing * 100)}%`; $('v-risk').textContent = fmt.pct(r.risk_of_losing); tick($('v-risk'), r.risk_of_losing, prev.risk, true); $('v-risk').classList.toggle('hot', r.risk_of_losing >= 0.7);
    const ob = $('ob-now');
    if (r.objection.detected) { ob.className = 'ob-now on'; ob.textContent = `${objectionLabel(r.objection.choice)} ${fmt.pct(r.objection.probability)}`; }
    else { ob.className = 'ob-now none'; ob.textContent = `No objection ${fmt.pct(r.objection.probabilities.none ?? r.objection.probability)}`; }
    const n = r.sentiment.level;
    $('sent').querySelectorAll('i').forEach((seg, i) => { seg.style.background = i <= n ? SENT_COLORS[n] : ''; });
    $('v-sent').textContent = fmt.num(r.sentiment.score, 1);
    $('v-sent').title = sentimentLabel(r.sentiment.label);
    tick($('v-sent'), r.sentiment.score / 4, prev.sent, false);
    const pp = r.next_step, rk = (pp.ranking || []).slice(0, 3);
    $('rank').replaceChildren(...rk.map((c, i) => el('li', { class: 'rk' + (c.id === pp.choice ? ' top' : ''), style: `--p:${Math.round(c.probability * 100)}%` }, [
      el('span', { class: 'rk-n', text: String(i + 1) }), el('span', { class: 'rk-t', text: c.title }), el('b', { class: 'rk-p', text: fmt.pct(c.probability) })])));
    Object.assign($('radar').dataset, { stage: r.stage.choice, chance: String(r.chance_to_close), signal: String(r.buying_signal) });
    tickerSet('signal', `${arrow(r.buying_signal, prev.signal)}${fmt.pct(r.buying_signal)}`, prev.signal == null || Math.abs(r.buying_signal - prev.signal) < 0.005 ? '' : r.buying_signal > prev.signal ? 'pos' : 'neg');
    tickerSet('risk', `${arrow(r.risk_of_losing, prev.risk)}${fmt.pct(r.risk_of_losing)}`, prev.risk == null || Math.abs(r.risk_of_losing - prev.risk) < 0.005 ? '' : r.risk_of_losing > prev.risk ? 'neg' : 'pos');
    tickerSet('sent', `${fmt.num(r.sentiment.score, 1)} ${sentimentLabel(r.sentiment.label).toLowerCase()}`, n >= 3 ? 'pos' : n <= 1 ? 'neg' : '');
    tickerSet('stage', stageLabel(r.stage.choice));
    tickerSet('obj', r.objection.detected ? `${objectionLabel(r.objection.choice)} ${fmt.pct(r.objection.probability)}` : 'No objection', r.objection.detected ? 'neg' : 'pos');
    C.prev = { signal: r.buying_signal, risk: r.risk_of_losing, sent: r.sentiment.score / 4 };
  }

  function measureRail() {
    const st = $('stepper'), sts = st.querySelectorAll('.st');
    if (sts.length < 2) return;
    const a = sts[0].offsetTop + sts[0].offsetHeight / 2, z = sts[sts.length - 1].offsetTop + sts[sts.length - 1].offsetHeight / 2;
    st.style.setProperty('--rail-top', `${Math.round(a)}px`); st.style.setProperty('--rail-h', `${Math.round(z - a)}px`);
    const highest = C ? Math.max(0, C.maxStage) : 0, fb = st.querySelector('.fillbar');
    if (fb && C && C.maxStage >= 0) fb.style.height = `${sts[highest].offsetTop - sts[0].offsetTop}px`;
  }

  // ---------------- function keys (lamps by order type) ----------------
  function updateLamps() {
    const counts = { objection: 0, signal: 0, risk: 0, suggestion: 0 };
    if (C) for (const x of C.feed.values()) counts[x.type] = (counts[x.type] || 0) + 1;
    document.querySelectorAll('.fk').forEach((k) => { const n = counts[k.dataset.type] || 0; k.querySelector('.fk-c').textContent = String(n); k.classList.toggle('on', n > 0); });
  }
  function flashLamp(type) {
    const k = document.querySelector(`.fk[data-type="${type}"]`);
    if (!k || REDUCED_MOTION || !k.animate) return;
    const c = ORDER[type].color;
    k.animate([{ backgroundColor: c, color: '#000' }, { backgroundColor: c, color: '#000', offset: 0.35 }, { backgroundColor: 'rgba(0,0,0,0)', color: c }], { duration: 1300, easing: 'ease-out' });
  }

  // ---------------- cards (orders) ----------------
  function upsertCard(t, r, partial, wordCount) {
    const type = eventType(r);
    const prev = C.feed.get(t.u);
    if (!prev && partial && type === 'suggestion') return; // a partial with no novelty does not pollute the feed
    const now = performance.now();
    const early = prev ? prev.early : (partial && !t.final && type !== 'suggestion');
    const info = { type, early, tShown: prev && prev.type !== 'suggestion' ? prev.tShown : now, wordCount: prev && prev.early ? prev.wordCount : wordCount };
    const node = type === 'suggestion' ? suggestionRow(t, r) : eventCard(t, r, partial, info);
    const feed = $('feed');
    const emptyNode = feed.querySelector('.feed-empty'); if (emptyNode) emptyNode.remove();
    if (prev && prev.node.isConnected) {
      prev.node.replaceWith(node);
      node.classList.add(prev.type === type ? 'pulse' : 'new');
    } else { feed.prepend(node); node.classList.add('new'); feed.scrollTop = 0; }
    C.feed.set(t.u, { ...info, node });
    if (!prev || prev.type !== type) flashLamp(type);
    updateLamps();
    const ev = [...C.feed.values()].filter((x) => x.type !== 'suggestion').length;
    $('feed-count').textContent = `${ev} alert${ev === 1 ? '' : 's'} · ${C.feed.size} line${C.feed.size === 1 ? '' : 's'} analyzed`;
    tickerSet('order', `${ORDER[type].f} ${ORDER[type].name} · ${r.next_step.title}`, type === 'objection' || type === 'risk' ? 'neg' : type === 'signal' ? 'pos' : '');
  }

  function keyBadge(type, compact) {
    const O = ORDER[type];
    return el('span', { class: 'c-key', title: `${O.f} · ${O.name}: ${O.desc}` }, [el('kbd', { text: O.f }), compact ? null : el('span', { text: O.name })]);
  }

  function eventCard(t, r, partial, info) {
    let trig;
    if (info.type === 'objection') { const o = CFG.objections[r.objection.choice]; trig = [`Objection · ${OBJECTION_LABEL[r.objection.choice] || o.label} `, el('i', { text: fmt.pct(r.objection.probability) })]; }
    else if (info.type === 'signal') trig = ['Buying signal ', el('i', { text: fmt.pct(r.buying_signal) })];
    else trig = ['Risk of losing the sale ', el('i', { text: fmt.pct(r.risk_of_losing) })];
    let badge;
    if (info.early) {
      const before = t.final && t.tEnd > info.tShown ? (t.tEnd - info.tShown) / 1000 : null;
    badge = el('span', { class: 'c-fast', title: 'The prompt appeared while the customer was still speaking' }, [ico('bolt'), before != null ? `${fmt.num(before, 1)} s before the sentence ended` : 'before the sentence ended']);
    } else {
      const after = t.final ? performance.now() - t.tEnd : null;
    badge = el('span', { class: 'c-lat' }, [ico('bolt'), after != null ? `on screen ${fmt.ms(after)} after the turn` : fmt.ms(r.latency_ms)]);
    }
    const pp = r.next_step;
    const total = t.line.split(/\s+/).length;
    const when = info.early ? ` · detected in ${info.wordCount} of ${t.final ? total : '…'} words` : '';
    return el('article', { class: 'card', style: `--c:${ORDER[info.type].css}`, 'data-u': String(t.u), 'data-type': info.type, 'data-objection': r.objection.choice, 'data-early': info.early ? '1' : '', 'data-final': partial ? '' : '1', 'data-card': pp.choice }, [
      el('div', { class: 'c-top' }, [keyBadge(info.type), el('span', { class: 'c-trig' }, trig), badge]),
      el('div', { class: 'c-title', text: pp.title }),
      el('div', { class: 'c-say' }, [el('b', { text: 'Say: ' }), `“${pp.phrase}”`]),
      el('div', { class: 'c-tip' }, [el('b', { text: 'Tip ' }), pp.tip]),
    el('div', { class: 'c-meta', text: `turn ${t.u}: “${excerpt(r._line || t.line, 64)}”${when} · ${r.cached ? 'cache' : fmt.ms(r.latency_ms) + ' from Jev'} · prompt selected with ${fmt.pct(pp.confidence)} confidence` }),
    ]);
  }
  function suggestionRow(t, r) {
    const pp = r.next_step;
    const row = el('div', { class: 'frow', style: `--c:${ORDER.suggestion.css}`, 'data-u': String(t.u), 'data-type': 'suggestion', 'data-objection': r.objection.choice, title: `Say: “${pp.phrase}”`, tabindex: '0', role: 'button', 'aria-expanded': 'false' },
    [keyBadge('suggestion', true), el('b', { text: pp.title }), el('span', { class: 'rp', text: `turn ${t.u} · no objection · ${fmt.pct(pp.confidence)}` })]);
    const open = () => {
      if (row.nextSibling && row.nextSibling.classList && row.nextSibling.classList.contains('frow-say')) { row.nextSibling.remove(); row.setAttribute('aria-expanded', 'false'); return; }
      row.after(el('div', { class: 'frow-say c-say', style: `--c:${ORDER.suggestion.css}` }, [el('b', { text: 'Say: ' }), `“${pp.phrase}”`]));
      row.setAttribute('aria-expanded', 'true');
    };
    row.addEventListener('click', open);
    row.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); open(); } });
    return row;
  }

  // ---------------- quote chart ----------------
  // chance to close as a quote: each segment rises in green and falls in red; objections become flags,
  // buying signals become triangles and sentiment is the "volume" underneath.
  const SIZES = {};                        // chart size measured by ResizeObserver (avoids forcing layout on every decision)
  function drawChart(svg, finals, minN) {
    const t = SIZES[svg.id];
    const W = Math.max(260, Math.round(t ? t.w : svg.clientWidth) || 600), H = Math.max(120, Math.round(t ? t.h : svg.clientHeight) || 200);
    const padL = 6, padR = 48, padT = 22, padB = 17;
    const studyH = Math.max(18, Math.round((H - padT - padB) * 0.2));
    const pTop = padT, pBot = H - padB - studyH - 9, sTop = pBot + 9, sBot = H - padB;
    const n = Math.max(finals.length, minN || 10);
    const cw = W - padL - padR - 20;
    const x = (i) => padL + 10 + (n <= 1 ? cw / 2 : (i * cw) / (n - 1));
    const y = (v) => pTop + (1 - Math.max(0, Math.min(1, v))) * (pBot - pTop);
    const f = (v) => v.toFixed(1);
    const uid = (svg.id || 'g') + '-area';
    let s = `<defs><linearGradient id="${uid}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${K.amber}" stop-opacity=".2"/><stop offset="1" stop-color="${K.amber}" stop-opacity="0"/></linearGradient></defs>`;
    for (const v of [0, 0.25, 0.5, 0.75, 1]) {
      s += `<line class="g-gr${v === 0.5 ? ' g-mid' : ''}" x1="${padL}" x2="${W - padR}" y1="${f(y(v))}" y2="${f(y(v))}"/>`;
      s += `<text class="g-ax" x="${W - padR + 7}" y="${f(y(v) + 3.5)}">${v * 100}%</text>`;
    }
    s += `<line class="g-axl" x1="${W - padR}" x2="${W - padR}" y1="${pTop - 8}" y2="${sBot}"/><line class="g-gr" x1="${padL}" x2="${W - padR}" y1="${sBot}" y2="${sBot}"/>`;
    s += `<text class="g-ax g-stl" x="${W - padR + 7}" y="${f(sTop + 9)}">SENT</text>`;
    if (!finals.length) {
      const cx = f((padL + W - padR) / 2), narrow = W - padL - padR < 400;
  s += narrow ? `<text class="g-empty" x="${cx}" y="${f(y(0.69))}" text-anchor="middle">timeline appears</text><text class="g-empty" x="${cx}" y="${f(y(0.69) + 16)}" text-anchor="middle">with each customer turn</text>`
    : `<text class="g-empty" x="${cx}" y="${f(y(0.625) + 4)}" text-anchor="middle">timeline appears with each customer turn</text>`;
    } else {
      const slot = n <= 1 ? cw : cw / (n - 1);
      const bw = Math.max(3, Math.min(18, slot * 0.46));
      finals.forEach((q, i) => {
        const h = Math.max(2, (q.x.sentiment.score / 4) * (sBot - sTop));
        s += `<rect x="${f(x(i) - bw / 2)}" y="${f(sBot - h)}" width="${f(bw)}" height="${f(h)}" fill="${SENT_COLORS[q.x.sentiment.level] || K.grey}" opacity=".8"/>`;
      });
      const pts = finals.map((q, i) => [x(i), y(q.x.chance_to_close)]);
      if (pts.length > 1) s += `<path d="M${f(pts[0][0])} ${f(pBot)} ${pts.map((p) => `L${f(p[0])} ${f(p[1])}`).join(' ')} L${f(pts[pts.length - 1][0])} ${f(pBot)} Z" fill="url(#${uid})"/>`;
      finals.forEach((q, i) => {
        if (q.x.objection.detected) {
          const cx = x(i), lx = Math.max(padL + 15, Math.min(W - padR - 15, cx));
          const cod = OBJ_CODES[q.x.objection.choice] || String(q.x.objection.choice).slice(0, 3).toUpperCase();
          s += `<line class="g-evob" x1="${f(cx)}" x2="${f(cx)}" y1="${pTop - 4}" y2="${f(pBot)}"/>`;
          s += `<rect class="g-flob" x="${f(lx - 15)}" y="${pTop - 19}" width="30" height="14"/><text class="g-flt" x="${f(lx)}" y="${pTop - 8.5}" text-anchor="middle">${cod}</text>`;
        }
        if (q.x.buying_signal >= 0.6) { const cx = x(i), cy = pBot - 3; s += `<path class="g-evbu" d="M${f(cx)} ${f(cy - 8)} L${f(cx + 5.5)} ${f(cy)} L${f(cx - 5.5)} ${f(cy)} Z"/>`; }
      });
      const colorFor = (i) => { if (!i) return K.amber; const d = finals[i].x.chance_to_close - finals[i - 1].x.chance_to_close; return d > 0.02 ? K.green : d < -0.02 ? K.red : K.grey; };
      for (let i = 1; i < pts.length; i++) s += `<line class="g-seg" x1="${f(pts[i - 1][0])}" y1="${f(pts[i - 1][1])}" x2="${f(pts[i][0])}" y2="${f(pts[i][1])}" stroke="${colorFor(i)}"/>`;
      pts.forEach((p, i) => { s += `<rect x="${f(p[0] - 2.5)}" y="${f(p[1] - 2.5)}" width="5" height="5" fill="${colorFor(i)}"/>`; });
      const li = pts.length - 1, color = li ? colorFor(li) : K.amber, ly = pts[li][1];
      s += `<line class="g-px" x1="${f(pts[li][0] + 4)}" x2="${W - padR}" y1="${f(ly)}" y2="${f(ly)}" stroke="${color}"/>`;
      s += `<rect x="${W - padR + 1}" y="${f(ly - 9)}" width="${padR - 2}" height="18" fill="${color}"/><text class="g-tag" x="${W - padR + padR / 2}" y="${f(ly + 4)}" text-anchor="middle">${Math.round(finals[li].x.chance_to_close * 100)}%</text>`;
      finals.forEach((q, i) => { s += `<text class="g-ax" x="${f(x(i))}" y="${H - 4}" text-anchor="middle">${q.u}</text>`; });
    }
    svg.setAttribute('viewBox', `0 0 ${W} ${H}`);
    svg.innerHTML = s;
  }

  // ---------------- ticker tape (footer) ----------------
  // fixed-width fields (in ch), so the tape scrolls without jumps when values change
  const TICKER_FIELDS = [['sym', '', 5], ['name', '', 17], ['chance', 'Chance', 10], ['signal', 'Signal', 6], ['risk', 'Risk', 6], ['sent', 'Sentiment', 18],
    ['stage', 'Stage', 12], ['obj', 'Objection', 29], ['order', 'Latest prompt', 40], ['lat', 'Latency', 7], ['cost', 'Cost', 12], ['n', 'Calls', 3]];
  const TICKER = { slots: {}, ready: false };
  function mountTicker() {
    const track = $('tape-track');
    const half = () => {
      const h = el('div', { class: 'tape-half' });
      for (const [k, label, w] of TICKER_FIELDS) {
        const v = el('span', { class: 'tk-v', style: `width:${w}ch` });
        h.append(el('span', { class: `tk tk-${k}` }, [label ? el('span', { class: 'tk-l', text: label }) : null, v]));
        (TICKER.slots[k] = TICKER.slots[k] || []).push(v);
      }
      h.append(el('span', { class: 'tk tk-wl' }, [el('span', { class: 'tk-l', text: 'Scripts' }),
        ...CFG.scripts.map((R) => el('span', { class: 'tk-r' }, [el('b', { text: symbolOf(R) }), ` ${R.short} · ${R.hook}`]))]));
  h.append(el('span', { class: 'tk tk-jev' }, [el('span', { class: 'tk-l', text: 'Jev' }), el('span', { class: 'tk-v', text: `${CFG.question_count} prompts per turn, in one call` })]));
      return h;
    };
    track.replaceChildren(half(), half());
    TICKER.ready = true;
    tickerReset();
    measureTicker();
  }
  function measureTicker() {
    const h = document.querySelector('.tape-half');
    if (h) $('tape-track').style.setProperty('--tape-dur', `${Math.max(30, Math.round(h.offsetWidth / 42))}s`);
  }
  function tickerSet(k, txt, tone) {
    if (!TICKER.ready || !TICKER.slots[k]) return;
    for (const v of TICKER.slots[k]) {
      if (v.textContent === txt && (v.dataset.tone || '') === (tone || '')) continue;
      v.textContent = txt;
      if (tone) v.dataset.tone = tone; else delete v.dataset.tone;
      if (tone === 'pos' || tone === 'neg') flash(v, tone === 'pos');
    }
  }
  function tickerReset() {
    tickerSet('sym', C ? (C.persona.sym || '—') : 'JEV');
  tickerSet('name', C ? C.persona.name : 'no call');
    for (const k of ['chance', 'signal', 'risk', 'sent', 'stage', 'obj', 'lat']) tickerSet(k, '—');
  tickerSet('order', C ? 'waiting for the customer’s first turn' : 'choose a call');
    tickerSet('cost', C ? fmt.usd(C.cost) : 'US$ 0');
    tickerSet('n', C ? String(C.calls) : '0');
  }

  // ---------------- simulation ----------------
  function scriptById(id) { return CFG.scripts.find((r) => r.id === id) || CFG.scripts[0]; }
  function startSimulation(id) {
    const R = scriptById(id || S.script);
    stopMic(true); stopSimulation();
    closeSummary();
    S.script = R.id; markScript();
  newCall({ name: R.customer.name, meta: `${R.customer.role} · ${R.customer.company}`, salesperson: `${R.salesperson} (sales)`, color: R.color, sym: symbolOf(R) }, R.id);
    Object.assign(SIM, { on: true, paused: false, R, turn: 0, word: 0, words: [], cur: null, partials: 0, lastPartial: 0 });
    ui();
    schedule(450);
  }
  function schedule(ms) { clearTimeout(SIM.timer); SIM.timer = setTimeout(step, ms / S.speed); }
  function step() {
    if (!SIM.on || SIM.paused || document.hidden || !C) return;
    const f = SIM.R.turns[SIM.turn];
    if (!f) return endSimulation();
    if (!SIM.cur) { SIM.cur = addTurn(f.speaker); SIM.words = f.line.split(/\s+/); SIM.word = 0; SIM.partials = 0; SIM.lastPartial = 0; }
    SIM.word++;
    const t = SIM.cur, n = SIM.words.length, w = SIM.words[SIM.word - 1];
    setText(t, SIM.words.slice(0, SIM.word).join(' '));
    // like real speech recognition: at natural pauses (punctuation) the partial line already goes to Jev
    if (t.speaker === 'customer' && SIM.word >= 6 && SIM.word <= n - 4 && /[,.?!…:;]$/.test(w) && SIM.partials < 2 && SIM.word - SIM.lastPartial >= 6) {
      SIM.partials++; SIM.lastPartial = SIM.word;
      analyzeTurn(t, true);
    }
    if (SIM.word >= n) {
      finishTurn(t); SIM.cur = null; SIM.turn++;
      if (t.speaker === 'customer') analyzeTurn(t, false);
      return schedule(650);
    }
    schedule(310 + (/[.?!…]$/.test(w) ? 300 : /[,;:]$/.test(w) ? 160 : 0));
  }
  async function endSimulation() {
    SIM.on = false; clearTimeout(SIM.timer); ui();
    if (C) C.endedAt = performance.now();
    const gen = C && C.gen;
    for (let i = 0; i < 40 && C && C.gen === gen && C.pend > 0; i++) await wait(100);
    if (C && C.gen === gen && C.finals.length) { await wait(900); if (C && C.gen === gen && !SIM.on) openSummary(); }
  }
  function stopSimulation() {
    if (!SIM.on) return;
    SIM.on = false; SIM.paused = false; clearTimeout(SIM.timer);
    if (SIM.cur) { finishTurn(SIM.cur); SIM.cur = null; }
    ui();
  }
  function toggleSimulation() {
    if (!SIM.on) return startSimulation(S.script);
    SIM.paused = !SIM.paused;
    if (SIM.paused) clearTimeout(SIM.timer); else schedule(250);
    ui();
  }

  // ---------------- microphone (Web Speech API) ----------------
  function micMessage(err) {
    return ({
    'not-allowed': 'Your browser blocked the microphone. Allow access (lock icon in the address bar) and try again.',
    'service-not-allowed': 'Speech recognition is unavailable in this browser. Use Chrome or click “Simulate call”.',
    'audio-capture': 'No microphone found. Connect one or use the simulation.',
    network: 'Browser speech recognition needs an internet connection and failed. Try again or use the simulation.',
    'language-not-supported': 'Portuguese speech recognition is unavailable in this browser.',
  })[err] || `The microphone stopped (${err}). Try again or use the simulation.`;
  }
  function startMic() {
    if (MIC.on) return stopMic();
  if (!SR) { toast('This browser does not support speech recognition. Use Chrome on a computer or Android, or click “Simulate call”.', 'err'); return; }
  if (!window.isSecureContext) { toast('The microphone only works over a secure connection (https).', 'err'); return; }
    stopSimulation(); closeSummary();
  if (!C || C.scriptId) newCall({ name: 'Live customer', meta: 'speak as the customer or switch “who is speaking”', salesperson: 'You (sales)', color: '#34d399', sym: 'VOICE' }, null);
    let rec;
  try { rec = new SR(); } catch { toast('Could not start speech recognition in this browser.', 'err'); return; }
    rec.lang = 'pt-BR'; rec.continuous = true; rec.interimResults = true; rec.maxAlternatives = 1;
    let notified = false;
  rec.onstart = () => { if (!notified && MIC.rec === rec) { notified = true; toast('Listening for Portuguese. Speak as the customer (or switch “who is speaking”).'); } };
    rec.onresult = (e) => {
      let interim = '';
      for (let i = e.resultIndex; i < e.results.length; i++) {
        const res = e.results[i];
        if (res.isFinal) finalMic(res[0].transcript); else interim += res[0].transcript;
      }
      if (interim.trim()) interimMic(interim.trim());
    };
    rec.onerror = (e) => {
      if (e.error === 'no-speech' || e.error === 'aborted') return;
      MIC.fatal = true;
      toast(micMessage(e.error), 'err');
      stopMic(true);
    };
    rec.onend = () => { if (MIC.on && !MIC.fatal && MIC.rec === rec) { try { rec.start(); } catch { stopMic(true); } } };
    Object.assign(MIC, { on: true, rec, fatal: false, cur: null, lastPartial: '' });
    ui();
    try { rec.start(); }
  catch { MIC.fatal = true; toast('Could not activate the microphone in this browser.', 'err'); stopMic(true); }
  }
  function interimMic(txt) {
    if (!C) return;
    if (!MIC.cur) MIC.cur = addTurn(S.who);
    setText(MIC.cur, txt);
    if (MIC.cur.speaker !== 'customer') return;
    clearTimeout(MIC.deb);
    MIC.deb = setTimeout(() => {
      const t = MIC.cur;
      if (t && !t.final && t.line.split(/\s+/).length >= 4 && t.line !== MIC.lastPartial) { MIC.lastPartial = t.line; analyzeTurn(t, true); }
    }, 550);
  }
  function finalMic(txt) {
    if (!C) return;
    clearTimeout(MIC.deb);
    const t = MIC.cur || addTurn(S.who);
    MIC.cur = null;
    const cleaned = String(txt || '').trim();
    if (!cleaned) { t.el.remove(); C.turns.splice(C.turns.indexOf(t), 1); return; }
    setText(t, cleaned.charAt(0).toUpperCase() + cleaned.slice(1));
    finishTurn(t);
    if (t.speaker === 'customer') analyzeTurn(t, false);
  }
  function stopMic(silent) {
    if (!MIC.on && !MIC.rec) return;
    const rec = MIC.rec;
    MIC.on = false; MIC.rec = null; clearTimeout(MIC.deb);
    if (MIC.cur) { finishTurn(MIC.cur); if (MIC.cur.speaker === 'customer' && MIC.cur.line.trim()) analyzeTurn(MIC.cur, false); MIC.cur = null; }
    try { rec && rec.abort(); } catch { /* already stopped */ }
    ui();
    if (!silent) toast('Microphone off.');
  }

  // ---------------- summary ----------------
  function openSummary() {
    if (!C || !C.finals.length) return;
    const F = C.finals, first = F[0].x, last = F[F.length - 1].x;
    const dur = mmss((C.endedAt || performance.now()) - C.startedAt);
    const lat = mean(C.lat);
    $('s-title').textContent = `Call summary — ${C.persona.name}`;
    $('s-kpis').replaceChildren(...[
    ['Duration', dur], ['Customer turns', String(F.length)], ['Jev calls', String(C.calls)],
    ['Average latency', lat == null ? 'cache' : fmt.ms(lat)], ['Total cost', fmt.usd(C.cost)],
    ].map(([k, v]) => el('div', { class: 's-kpi' }, [el('div', { class: 'k', text: k }), el('div', { class: 'v', text: v })])));
    const counts = {};
    F.forEach((f) => { if (f.x.objection.detected) counts[f.x.objection.choice] = (counts[f.x.objection.choice] || 0) + 1; });
    const maxCount = Math.max(1, ...Object.values(counts));
    const byObjection = Object.entries(counts).sort((a, b) => b[1] - a[1]);
    $('s-obj').replaceChildren(...(byObjection.length ? byObjection.map(([k, n]) => { return el('div', { class: 'ob-row', 'data-objection': k }, [el('span', { text: objectionLabel(k) }), el('span', { class: 'trk' }, [el('i', { style: { width: `${(n / maxCount) * 100}%` } })]), el('b', { text: String(n) })]); })
    : [el('div', { class: 'dim', text: 'No objections detected in this call.' })]));
    const worst = F.reduce((a, b) => (b.x.risk_of_losing > a.x.risk_of_losing ? b : a));
    const po = worst.x.objection;
    $('s-risk').replaceChildren(
      el('div', { class: 'quote', text: `“${worst.line}”` }),
      el('div', { class: 'quote-meta', html: `Turn ${worst.u} · risk of losing the sale <b>${fmt.pct(worst.x.risk_of_losing)}</b>${po.detected ? ` · objection <b>${objectionLabel(po.choice)}</b>` : ''}<br>The copilot suggested: <b>${worst.x.next_step.title}</b>` }),
    );
    const arrowHtml = (a, b) => (b > a + 0.02 ? '<span class="up">▲</span>' : b < a - 0.02 ? '<span class="down">▼</span>' : '＝');
  $('s-evo').innerHTML = `<span>Chance to close: <b>${fmt.pct(first.chance_to_close)}</b> → <b>${fmt.pct(last.chance_to_close)}</b> ${arrowHtml(first.chance_to_close, last.chance_to_close)}</span>` +
      `<span>Sentiment: <b>${sentimentLabel(first.sentiment.label).toLowerCase()}</b> → <b>${sentimentLabel(last.sentiment.label).toLowerCase()}</b> ${arrowHtml(first.sentiment.score / 4, last.sentiment.score / 4)}</span>` +
    `<span>Buying signal at the end: <b>${fmt.pct(last.buying_signal)}</b></span>` +
    `<span>Final stage: <b>${stageLabel(last.stage.choice)}</b> (maximum: ${stageLabel(CFG.stages[Math.max(0, C.maxStage)].id)})</span>`;
    Object.assign($('summary').dataset, {
      objections: JSON.stringify(counts), stageFinal: last.stage.choice, stageMax: CFG.stages[Math.max(0, C.maxStage)].id,
      initialChance: String(first.chance_to_close), finalChance: String(last.chance_to_close), finalSignal: String(last.buying_signal),
      maxSignal: String(Math.max(...F.map((f) => f.x.buying_signal))),
    });
  $('s-note').textContent = C.scriptId ? `Simulated script: ${scriptById(C.scriptId).title}` : 'Live call (microphone or typed turns)';
    const next = CFG.scripts[(CFG.scripts.findIndex((r) => r.id === (C.scriptId || S.script)) + 1) % CFG.scripts.length];
  $('s-next').replaceChildren(el('span', { text: `Next script: ${next.short}` }), ico('play')); $('s-next').dataset.id = next.id;
    $('summary').hidden = false;
    requestAnimationFrame(() => drawChart($('s-chart'), F, F.length));
    $('s-close').focus({ preventScroll: true });
  }
  function closeSummary() { $('summary').hidden = true; }

  // ---------------- button state ----------------
  function markScript() { $('scen').querySelectorAll('button').forEach((b) => b.setAttribute('aria-checked', String(b.dataset.id === S.script))); }
  function ui() {
    const sim = $('sim');
    sim.classList.toggle('running', SIM.on && !SIM.paused);
    const R = scriptById(S.script);
    sim.replaceChildren(...[ico(SIM.on && !SIM.paused ? 'pause' : 'play'), el('span', { text: SIM.on ? (SIM.paused ? 'Resume' : 'Pause') : 'Simulate' }), SIM.on ? null : el('span', { class: 'nm', text: R.short })].filter(Boolean));
    const active = SIM.on || MIC.on;
    const end = $('end');
    end.replaceChildren(ico(active ? 'stop' : 'reset'), el('span', { text: active ? 'End' : 'Clear' }));
    end.disabled = !active && !(C && C.turns.length);
    const mic = $('mic');
    mic.setAttribute('aria-pressed', String(MIC.on));
  mic.replaceChildren(ico(MIC.on ? 'rec' : 'mic'), el('span', { text: MIC.on ? 'Listening… stop' : 'Microphone' }));
    mic.classList.toggle('unsupported', !SR);
    $('rec').classList.toggle('on', (SIM.on && !SIM.paused) || MIC.on);
  $('line').placeholder = S.who === 'customer' ? 'Customer line example: “that is too expensive for me right now”' : 'Salesperson line (added to the transcript)';
  $('prompt').textContent = S.who === 'customer' ? 'Customer' : 'Salesperson';
  $('send').textContent = S.who === 'customer' ? 'Analyze' : 'Add';
  }
  function sessionLimit() {
    if (S.capped) return;
    S.capped = true; stopSimulation(); stopMic(true);
  toast(`Session limit reached (${MAX_CALLS} analyses). Reload the page to continue.`, 'err');
  }

  // ---------------- eventos ----------------
  function wire() {
    const scen = $('scen');
    CFG.scripts.forEach((R) => scen.append(el('button', { type: 'button', role: 'radio', 'aria-checked': 'false', 'data-id': R.id, title: `${R.title} — ${R.summary}`, onclick: () => startSimulation(R.id) },
      [el('b', { class: 'sym', 'aria-hidden': 'true', text: symbolOf(R) }), el('span', { class: 'nm', text: R.short }), el('small', { text: R.hook })])));
    markScript();
    $('sim').addEventListener('click', toggleSimulation);
    $('speed').querySelectorAll('button').forEach((b) => b.addEventListener('click', () => {
      S.speed = +b.dataset.v; $('speed').querySelectorAll('button').forEach((x) => x.setAttribute('aria-checked', String(x === b)));
      if (SIM.on && !SIM.paused) schedule(200);
    }));
    $('who').querySelectorAll('button').forEach((b) => b.addEventListener('click', () => {
      S.who = b.dataset.v; $('who').querySelectorAll('button').forEach((x) => x.setAttribute('aria-checked', String(x === b)));
      if (MIC.cur && !MIC.cur.final && MIC.cur.speaker !== S.who) { const t = MIC.cur; MIC.cur = null; clearTimeout(MIC.deb); finishTurn(t); if (t.speaker === 'customer' && t.line.trim()) analyzeTurn(t, false); }
      ui();
    }));
    $('end').addEventListener('click', () => {
      if (SIM.on || MIC.on) {
        stopSimulation(); stopMic(true);
        if (C) C.endedAt = performance.now();
        if (C && C.finals.length) setTimeout(openSummary, C.pend ? 900 : 150);
  } else if (C) { S.gen++; C = null; $('transcript').replaceChildren(emptyTranscript()); $('feed').replaceChildren(emptyFeed()); $('feed-count').textContent = ''; resetRadar(); drawChart($('chart'), [], 10); $('p-name').textContent = 'No call yet'; $('p-meta').textContent = 'Choose a script, turn on the microphone, or type a line'; $('p-av').textContent = '—'; $('p-av').dataset.idle = '1'; }
      ui();
    });
    $('mic').addEventListener('click', startMic);
    $('typer').addEventListener('submit', (e) => {
      e.preventDefault();
      const txt = $('line').value.replace(/\s+/g, ' ').trim();
  if (txt.length < CFG.limits.min_line) { toast('Type a line before analyzing.'); $('line').focus(); return; }
  if (!C) newCall({ name: 'Customer', meta: 'typed turns', salesperson: 'You (sales)', color: '#9ca3af', sym: 'TXT' }, null);
      const t = addTurn(S.who);
      setText(t, txt.slice(0, CFG.limits.line)); finishTurn(t);
      $('line').value = '';
  if (t.speaker === 'customer') analyzeTurn(t, false); else toast('Salesperson line added to the transcript. Jev analyzes customer turns.');
      ui();
    });
    $('s-close').addEventListener('click', closeSummary);
    $('s-again').addEventListener('click', () => startSimulation(C && C.scriptId ? C.scriptId : S.script));
    $('s-next').addEventListener('click', (e) => startSimulation(e.currentTarget.dataset.id));
    $('summary').addEventListener('mousedown', (e) => { if (e.target.id === 'summary') closeSummary(); });
    document.addEventListener('keydown', (e) => { if (e.key === 'Escape' && !$('summary').hidden) closeSummary(); });
    document.addEventListener('visibilitychange', () => {
  if (document.hidden) { clearTimeout(SIM.timer); if (MIC.on) { stopMic(true); toast('Microphone turned off while the tab was in the background.'); } }
      else if (SIM.on && !SIM.paused) schedule(300);
    });
    const redraw = () => { drawChart($('chart'), C ? C.finals : [], 10); if (!$('summary').hidden && C) drawChart($('s-chart'), C.finals, C.finals.length); };
    let rs; window.addEventListener('resize', () => { measureTop(); clearTimeout(rs); rs = setTimeout(redraw, 150); });
    // the chart follows the panel size (fonts loading, key bar wrapping…)
    if ('ResizeObserver' in window) {
      let ro;
      new ResizeObserver((ents) => { for (const e of ents) SIZES[e.target.id] = { w: e.contentRect.width, h: e.contentRect.height }; clearTimeout(ro); ro = setTimeout(redraw, 120); }).observe($('chart'));
      new ResizeObserver(() => requestAnimationFrame(measureRail)).observe($('stepper'));
    }
    setInterval(() => { if (C && (SIM.on || MIC.on)) $('clock').textContent = mmss(performance.now() - C.startedAt); }, 250);
  }

  function measureTop() {
    const m = document.querySelector('.main');
    if (m) document.documentElement.style.setProperty('--main-top', `${Math.round(m.getBoundingClientRect().top + window.scrollY)}px`);
  }

  async function init() {
    try { CFG = await api('/api/config', undefined, { silent: true }); }
  catch { $('transcript').replaceChildren(el('div', { class: 't-empty', text: 'Could not load the copilot. Reload the page in a few seconds.' })); $('feed').replaceChildren(); return; }
    wire();
    measureTop();
    mountTicker();
    $('transcript').replaceChildren(emptyTranscript());
    $('feed').replaceChildren(emptyFeed());
    resetRadar(); drawChart($('chart'), [], 10);
    ui();
    if (document.fonts && document.fonts.ready) document.fonts.ready.then(() => { measureTop(); measureTicker(); });
    const qs = new URLSearchParams(location.search);
    if (qs.get('script')) { S.script = scriptById(qs.get('script')).id; markScript(); ui(); }
    if (qs.get('line')) { $('line').value = qs.get('line').slice(0, CFG.limits.line); $('typer').requestSubmit(); }
    else if (qs.get('auto') === '1') startSimulation(S.script);
  }
  init();
})();
