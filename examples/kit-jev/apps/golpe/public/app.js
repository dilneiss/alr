(function () {
  const { fmt, el, bars, api, debounce, escapeHtml } = JevKit;
  JevKit.mountTopbar({ title: 'Scam Detector', tagline: 'Is it a scam? Jev answers in milliseconds' });

  const $ = (id) => document.getElementById(id);
  const msg = $('msg'), live = $('live');
  let seq = 0, lastText = '';

  // ---- case-file paperwork: date, evidence number and report number ----
  const MONTHS = ['JAN', 'FEB', 'MAR', 'APR', 'MAY', 'JUN', 'JUL', 'AUG', 'SEP', 'OCT', 'NOV', 'DEC'];
  const today = new Date();
  const shortDate = `${String(today.getDate()).padStart(2, '0')} ${MONTHS[today.getMonth()]} ${today.getFullYear()}`;
  $('collectedDate').textContent = today.toLocaleDateString('en-US');
  $('reportDate').textContent = today.toLocaleDateString('en-US', { day: 'numeric', month: 'long', year: 'numeric' });
  const pad3 = (n) => String(n).padStart(3, '0');
  let evidence = 1, evidenceUsed = false, lastVerdict = null;
  function newEvidence() { if (evidenceUsed) { evidence++; evidenceUsed = false; } $('evidenceNum').textContent = pad3(evidence); }

  // action icons (stroked SVG instead of emoji)
  const ICO = (d) => `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${d}</svg>`;
  const ICONS = {
    do_not_reply_block: ICO('<circle cx="12" cy="12" r="8.5"/><path d="M6 18 18 6"/>'),
    confirm_other_channel: ICO('<path d="M5.2 3.8h3.6l1.9 4.7-2.4 1.5a11 11 0 0 0 5.7 5.7l1.5-2.4 4.7 1.9v3.6a1.8 1.8 0 0 1-1.8 1.8A15.9 15.9 0 0 1 3.4 5.6a1.8 1.8 0 0 1 1.8-1.8z"/>'),
    official_bank_only: ICO('<path d="M3 9.5 12 4l9 5.5M5.5 10v7.5M10 10v7.5M14 10v7.5M18.5 10v7.5M3.5 20h17"/>'),
    do_not_click_link: ICO('<path d="M10 14a4 4 0 0 0 5.66 0l3-3a4 4 0 0 0-5.66-5.66l-1 1"/><path d="M14 10a4 4 0 0 0-5.66 0l-3 3a4 4 0 0 0 5.66 5.66l1-1"/><path d="M3.5 3.5l17 17"/>'),
    never_share_code: ICO('<rect x="5" y="10.5" width="14" height="9.5" rx="1.5"/><path d="M8 10.5V7.8a4 4 0 0 1 8 0v2.7M12 14.5v2"/>'),
    distrust_promise: ICO('<path d="M12 3.5 2.8 19.5h18.4z"/><path d="M12 9.5v4.5M12 16.9v.1"/>'),
    safe_to_reply: ICO('<circle cx="12" cy="12" r="8.5"/><path d="m8 12.4 2.8 2.8 5.4-5.6"/>'),
  };
  const DEFAULT_ICON = ICO('<circle cx="10.5" cy="10.5" r="6.5"/><path d="m15.5 15.5 5 5"/>');
  const BOLT = '<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M13 2 3 14h7l-1 8 10-12h-7l1-8z"/></svg>';

  const VERDICT = {
    scam: { badge: 'high risk', title: 'IT IS A SCAM', stamp: 'Scam', sub: (p) => `Jev is ${p} certain that this is a scam.` },
    suspicious: { badge: 'attention', title: 'SUSPICIOUS', stamp: 'Suspicion', sub: (p) => `Scam probability: ${p}. Confirm before acting.` },
    safe: { badge: 'low risk', title: 'LOOKS SAFE', stamp: 'Legitimate', sub: (p) => `Scam probability: only ${p}.` },
  };
  const VERDICT_CLASS = { scam: 'scam', suspicious: 'suspicious', safe: 'safe' };

  // the example label arrives with a leading emoji; the card shows the case number instead
  const stripEmoji = (s) => String(s || '').replace(/^[^\p{L}\p{N}"“'(]+/u, '').trim();

  async function loadExamples() {
    const box = $('chips');
    try {
      const r = await api('/api/examples', undefined, { silent: true });
      r.examples.forEach((ex, i) => {
        const seal = el('span', { class: 'case-card-seal', hidden: true });
        const b = el('button', { class: 'case-card', type: 'button', onclick: (e) => {
          box.querySelectorAll('.case-card').forEach((c) => c.classList.remove('active'));
          e.currentTarget.classList.add('active');
          newEvidence();
          msg.value = ex.text; fitHeight(); analyze({ example: true, card: e.currentTarget });
        } }, [
          el('span', { class: 'case-card-num', text: 'Case ' + String(i + 1).padStart(2, '0') }),
          el('span', { class: 'case-card-label', text: stripEmoji(ex.label) }),
          seal,
        ]);
        b.style.setProperty('--i', i);
        box.append(b);
      });
    } catch (e) {
      box.replaceChildren(el('p', { class: 'case-cards-error', text: 'Could not open the case file right now. Paste a message above.' }));
    }
  }

  async function loadCounter() {
    try {
      const s = await api('/api/stats', undefined, { silent: true });
      $('counter').replaceChildren(
        el('span', { class: 'reg' }, [el('b', { text: fmt.int(s.analyses) }), ' messages analysed']),
        el('span', { class: 'reg reg-scam' }, [el('b', { text: fmt.int(s.scams) }), ' scams detected']),
      );
    } catch {}
  }

  function setBusy(on) {
    $('typing').hidden = !on;
    $('out').classList.toggle('stale', on);
    $('res').classList.toggle('examining', on);
    $('res').setAttribute('aria-busy', on ? 'true' : 'false');
  }

  async function analyze(opts) {
    opts = opts || {};
    const text = msg.value.trim();
    if (text.length < 8) { if (!opts.partial) JevKit.toast('Paste a message with at least a few words.'); return; }
    if (opts.partial && text === lastText) return;
    lastText = text;
    const my = ++seq;
    setBusy(true);
    try {
      const r = await api('/api/analyze', { text, partial: !!opts.partial, example: !!opts.example }, { label: opts.partial ? 'live' : 'analysis' });
      if (my !== seq) return;
      render(r, opts);
      if (!opts.partial) loadCounter();
    } catch (e) { /* toast already shown */ }
    finally { if (my === seq) setBusy(false); }
  }

  function render(r, opts) {
    opts = opts || {};
    $('empty').hidden = true; $('out').hidden = false;
    const res = $('res');
    const v = VERDICT[r.verdict] || VERDICT.suspicious;
    res.classList.remove('v-scam', 'v-suspicious', 'v-safe');
    res.classList.add('v-' + (VERDICT_CLASS[r.verdict] || 'suspicious'));
    res.classList.toggle('draft', !!opts.partial);
    evidenceUsed = true;

    // report header
    $('reportNum').textContent = pad3(evidence);
    $('reportState').textContent = opts.partial ? 'draft, live analysis' : 'report issued';
    const model = r._jev && r._jev.request && r._jev.request.model;
    $('model').textContent = model || '';

    // I. conclusion
    $('vbadge').textContent = v.badge;
    $('vtitle').textContent = v.title;
    $('vsub').innerHTML = escapeHtml(v.sub(fmt.pct(r.scam_probability))) + (r.verdict !== 'safe' ? `<br>Most likely type: <b class="highlight">${escapeHtml(r.type.label)}</b>` : '');
    stampReport(r, opts);
    renderGauge($('gauge'), r.scam_probability);

    // III. scam type
    const probs = {}; const labels = {}; const tones = {};
    r.type.ranking.forEach((t) => { probs[t.id] = t.p; labels[t.id] = t.label; tones[t.id] = t.id === 'not_a_scam' ? 'safe' : 'danger'; });
    bars($('types'), probs, { labels, tones });

    // IV. severity
    renderSeverity($('severity'), r.severity);

    // V. findings
    renderFindings(r.signals);

    // II. what to do
    $('aic').innerHTML = ICONS[r.action.choice] || DEFAULT_ICON;
    $('atitle').textContent = r.action.title;
    $('adetail').textContent = r.action.detail;

    const perMillion = (r.cost || 0) * 1e6;
    $('speed').innerHTML = `<span>${BOLT}decided in <b>${fmt.ms(r.latency_ms)}</b>${r.cached ? ' (cache)' : ''}</span><span><b>${r.n_questions}</b> questions in a single call</span><span>cost <b>${fmt.usd(r.cost)}</b></span>${perMillion ? `<span>1 million messages ≈ <b>US$ ${fmt.num(perMillion, 0)}</b></span>` : ''}`;

    // the archived case card gets the verdict seal
    if (opts.card) {
      const s = opts.case-card.querySelector('.case-card-seal');
      s.textContent = v.stamp; s.dataset.v = VERDICT_CLASS[r.verdict] || 'suspicious'; s.hidden = false;
    }
    if (!opts.partial) $('announcement').textContent = `${v.title}. ${v.sub(fmt.pct(r.scam_probability))}`;
  }

  // the stamp "hits" when the verdict changes or when the analysis is final (live, same verdict, only updates)
  function stampReport(r, opts) {
    const c = $('stamp');
    const v = VERDICT[r.verdict] || VERDICT.suspicious;
    $('stampText').textContent = v.stamp;
    $('stampLine').textContent = `${fmt.pct(r.scam_probability)} · ${shortDate}`;
    const changed = r.verdict !== lastVerdict;
    lastVerdict = r.verdict;
    if (!changed && opts.partial) return;
    c.style.setProperty('--rot', (-6 - Math.random() * 5).toFixed(1) + 'deg');
    c.classList.remove('stamp-hit'); void c.offsetWidth; c.classList.add('stamp-hit');
    const l = $('res'); l.classList.remove('impact'); void l.offsetWidth; l.classList.add('impact');
  }

  // forensic ruler: 0–100 % with the verdict thresholds (35 = suspicious, 70 = scam)
  function renderGauge(box, p) {
    const v = Math.max(0, Math.min(1, p || 0));
    if (!box.firstChild) {
      box.innerHTML = '<div class="rg-value"><b></b><span>chance of scam</span></div>'
        + '<div class="rg-scale" aria-hidden="true"><div class="rg-edge"></div><div class="rg-track"><i class="rg-fill"></i></div>'
        + '<i class="rg-threshold" style="left:35%"></i><i class="rg-threshold" style="left:70%"></i><div class="rg-mark"></div>'
        + '<div class="rg-nums"><span style="left:0">0</span><span class="rg-l" style="left:35%">35<em> · suspicion</em></span><span class="rg-l" style="left:70%">70<em> · scam</em></span><span style="left:100%">100</span></div></div>';
    }
    box.setAttribute('role', 'img');
    box.setAttribute('aria-label', `chance of scam ${Math.round(v * 100)}%`);
    box.querySelector('.rg-value b').textContent = Math.round(v * 100) + '%';
    requestAnimationFrame(() => requestAnimationFrame(() => box.style.setProperty('--p', v)));
  }

  // severity (score 0–4, continuous): boxes filled up to the score, with the chosen level marked
  const SEVERITY_LEVELS = ['none', 'low', 'medium', 'high', 'critical'];
  function renderSeverity(box, g) {
    const score = Math.max(0, Math.min(4, Number(g && g.score) || 0));
    const level = Math.round(score);
    const probs = (g && g.probabilities) || {};
    if (!box.querySelector('.gv-scale')) {
      const scale = el('div', { class: 'gv-scale' });
      SEVERITY_LEVELS.forEach((name) => scale.append(el('div', { class: 'gv-level' }, [el('span', { class: 'gv-box' }, [el('i')]), el('span', { class: 'gv-name', text: name })])));
      box.replaceChildren(scale, el('p', { class: 'gv-note' }));
    }
    box.querySelectorAll('.gv-level').forEach((n, i) => {
      n.classList.toggle('selected', i === level);
      n.title = `${SEVERITY_LEVELS[i]}: ${fmt.pct(probs[String(i)] || 0)}`;
      const f = Math.max(0, Math.min(1, 1 - (i - score)));
      requestAnimationFrame(() => n.style.setProperty('--f', f));
    });
    box.querySelector('.gv-note').innerHTML = `score <b>${fmt.num(score, 1)}</b> of 4 · level <b>${SEVERITY_LEVELS[level]}</b>`;
  }

  // numbered findings with an evidence tag; nodes are reused so the highlight animates only when a finding becomes confirmed
  const flagEls = new Map();
  function renderFindings(signals) {
    const box = $('flags');
    const nodes = signals.map((s, i) => {
      let li = flagEls.get(s.id);
      if (!li) {
        li = el('li', { class: 'flag' }, [
          el('span', { class: 'tag', 'aria-hidden': 'true' }),
          el('span', { class: 'flag-name' }, [el('span', { class: 'flag-text', text: s.label }), el('span', { class: 'sr-only flag-st' })]),
          el('span', { class: 'fp' }),
        ]);
        flagEls.set(s.id, li);
      }
      const cls = s.p >= 0.6 ? 'on' : s.p >= 0.35 ? 'maybe' : '';
      li.title = `${s.label}: ${fmt.pct(s.p)}`;
      li.querySelector('.tag').textContent = String(i + 1).padStart(2, '0');
      li.querySelector('.fp').textContent = fmt.pct(s.p);
      li.querySelector('.flag-st').textContent = cls === 'on' ? ' (found)' : cls === 'maybe' ? ' (inconclusive)' : ' (not found)';
      li.style.setProperty('--d', (i * 70) + 'ms');
      li.className = 'flag' + (cls ? ' ' + cls : '');
      return li;
    });
    box.replaceChildren(...nodes);
  }

  // the box grows with the message (up to a ceiling), so the whole evidence fits in the bag without scrolling
  function fitHeight() { msg.style.height = 'auto'; msg.style.height = Math.min(msg.scrollHeight + 2, 340) + 'px'; }
  const liveAnalyze = debounce(() => { if (live.checked) analyze({ partial: true }); }, 550);
  msg.addEventListener('input', () => { document.querySelectorAll('.case-card').forEach((c) => c.classList.remove('active')); fitHeight(); liveAnalyze(); });
  msg.addEventListener('keydown', (e) => { if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) analyze(); });
  $('go').addEventListener('click', () => analyze());
  $('clear').addEventListener('click', () => {
    seq++; setBusy(false);
    msg.value = ''; fitHeight(); lastText = ''; lastVerdict = null;
    $('out').hidden = true; $('empty').hidden = false;
    $('res').classList.remove('v-scam', 'v-suspicious', 'v-safe', 'draft');
    $('reportNum').textContent = '—'; $('reportState').textContent = 'awaiting evidence'; $('model').textContent = '';
    document.querySelectorAll('.case-card').forEach((c) => c.classList.remove('active'));
    newEvidence();
    msg.focus();
  });

  loadExamples(); loadCounter();
  const qp = new URLSearchParams(location.search).get('text');
  if (qp) { msg.value = qp; fitHeight(); analyze(); }
})();
