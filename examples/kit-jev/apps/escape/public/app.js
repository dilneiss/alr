(function () {
  'use strict';
  const { fmt, el, api, bars, toast } = JevKit;
  JevKit.mountTopbar({ title: 'Escape Room', tagline: 'A text adventure that understands any command' });

  const $ = (id) => document.getElementById(id);
  const body = document.body;
  const logEl = $('log'), input = $('cmd'), form = $('form'), sceneEl = $('scene');
  const LS = {
    get(k) { try { return localStorage.getItem(k); } catch { return null; } },
    set(k, v) { try { localStorage.setItem(k, v); } catch {} },
    del(k) { try { localStorage.removeItem(k); } catch {} },
  };
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const reduceMotion = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  const coarsePointer = window.matchMedia && window.matchMedia('(pointer: coarse)').matches;

  let sid = null, state = null, svg = null, currentRoom = null, clockOffset = 0;
  let pending = false, typingCmd = false, skipTyping = false, busy = 0;
  const queue = [];

  const setBusy = (d) => { busy = Math.max(0, busy + d); body.dataset.busy = busy > 0 ? '1' : '0'; };
  const TONE_NAMES = { polite: 'polite', neutral: 'neutral', rude: 'rude', funny: 'funny' };
  // Pen-and-ink drawings for pocket items (symbols in index.html); unknown items use the game's emoji.
  const DRAWINGS = { key: 'i-key', card: 'i-card', chip: 'i-chip' };
  const ROMAN = ['', 'I', 'II', 'III'];
  const svgUse = (id, cls) => { const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg'); s.setAttribute('class', cls); s.setAttribute('aria-hidden', 'true'); const u = document.createElementNS('http://www.w3.org/2000/svg', 'use'); u.setAttribute('href', '#' + id); s.append(u); return s; };
  const lamp = document.querySelector('.esc-lamp');
  function react() { // the lantern flashes when Jev decides
    if (!lamp || reduceMotion) return;
    lamp.classList.remove('flare'); void lamp.offsetWidth; lamp.classList.add('flare');
  }
  const ABSURD_NAMES = { violence: 'violence', magic: 'magic', eat_drink: 'eating/drinking', off_topic: 'off-topic', cheating: 'cheating', party: 'partying', give_up: 'giving up', nonsense: 'nonsense', not_applicable: '—' };
  const SUGGESTION = {
    desk: 'look at the desk', drawer: 'open the drawer', mug: 'look at the mug', whiteboard: 'read the whiteboard', portrait: 'look at the cat portrait',
    clock: 'what time does the clock show?', safe: 'examine the safe', lab_door: 'open the metal door', bip: 'talk to Bip',
    bookcase: 'look at the bookcase', box: 'open the small box', terminal: 'use the terminal', vials: 'look at the vials',
    exit_door: 'open the exit door', keypad: 'enter a code on the keypad', plant: 'look at the plant', doormat: 'lift the doormat',
  };
  const mmss = (ms) => { const s = Math.floor(ms / 1000); return String(Math.floor(s / 60)).padStart(2, '0') + ':' + String(s % 60).padStart(2, '0'); };

  // ------------------------------------------------------------------ typewriter text effect
  function segments(text) {
    const out = []; const re = /(\*\*[^*]+\*\*|\*[^*]+\*)/g; let last = 0, m;
    while ((m = re.exec(text))) {
      if (m.index > last) out.push({ t: text.slice(last, m.index), k: 'span' });
      const s = m[0];
      out.push(s.startsWith('**') ? { t: s.slice(2, -2), k: 'b' } : { t: s.slice(1, -1), k: 'i' });
      last = m.index + s.length;
    }
    if (last < text.length) out.push({ t: text.slice(last), k: 'span' });
    return out;
  }
  const scrollLog = () => { logEl.scrollTop = logEl.scrollHeight; };
  function writeText(container, text, animate) {
    const nodes = segments(text).map((s) => { const n = document.createElement(s.k); container.append(n); return { n, t: s.t }; });
    const total = nodes.reduce((a, x) => a + x.t.length, 0);
    if (!animate || reduceMotion || skipTyping) { nodes.forEach((x) => { x.n.textContent = x.t; }); scrollLog(); return Promise.resolve(); }
    const dur = Math.min(1500, Math.max(250, total * 12));
    setBusy(+1);
    return new Promise((resolve) => {
      const t0 = performance.now();
      const frame = (now) => {
        const k = skipTyping ? total : Math.floor(total * Math.min(1, (now - t0) / dur));
        let remaining = k;
        for (const x of nodes) { const n = Math.min(x.t.length, Math.max(0, remaining)); if (x.n.textContent.length !== n) x.n.textContent = x.t.slice(0, n); remaining -= x.t.length; }
        scrollLog();
        if (k >= total) { setBusy(-1); resolve(); } else requestAnimationFrame(frame);
      };
      requestAnimationFrame(frame);
    });
  }
  const CLS = { narrator: 't-narr', bip: 't-bip', success: 't-ok', hint: 't-hint', flavor: 't-flavor', question: 't-question', system: 't-sis' };
  async function writeLines(turnEl, lines, animate) {
    for (const s of lines || []) {
      const d = el('div', { class: 't-line ' + (CLS[s.type] || 't-narr') });
      turnEl.append(d);
      await writeText(d, s.text, animate);
    }
  }

  // ------------------------------------------------------------------ x-ray (log entry + side panel)
  function xrayLine(rx) {
    const d = el('div', { class: 't-rx' });
    if (rx.chosen) { d.append('you chose → ', el('span', { class: 'ac', text: rx.chosen })); return d; }
    const top = rx.top || [];
    d.append(rx.uncertain ? 'Jev was unsure → ' : 'Jev understood → ', el('span', { class: 'ac', text: rx.uncertain ? (top[0] && top[0].id) || '?' : rx.action }),
      el('span', { class: 'pc' + (rx.uncertain ? ' low' : ''), text: fmt.pct(rx.uncertain ? (top[0] && top[0].p) : rx.p) }),
      el('span', { text: `· tone ${TONE_NAMES[rx.tone && rx.tone.choice || rx.tone] || 'neutral'} · ${fmt.ms(rx.latency_ms)}` }));
    const mini = el('span', { class: 'mini' });
    top.slice(0, 3).forEach((t) => mini.append(el('span', {}, [t.p >= 0.01 ? el('i', { style: { width: Math.max(3, Math.round(t.p * 44)) + 'px' } }) : null, `${t.id} ${fmt.pct(t.p)}`])));
    d.append(mini);
    return d;
  }

  let previousActions = [];
  // idle instrument (before the first command and at the start of each new game)
  function resetXray() {
    const rxEl = $('rx');
    rxEl.classList.remove('decoded'); rxEl.style.setProperty('--conf', '0');
    const c = $('rxCmd'); c.textContent = 'no command yet'; c.className = 'empty';
    const a = $('rxAction'); a.textContent = 'waiting for a command'; a.className = 'empty';
    const pc = $('rxPct'); pc.textContent = '—'; pc.className = 'rx-pct media';
  }

  // after a reload, remainingre the last saved decision summary from the turn
  function turnXray(t) {
    const rx = t && t.xray; if (!rx) return;
    const p = rx.uncertain ? (rx.top && rx.top[0] && rx.top[0].p) : rx.p;
    const c = $('rxCmd'); c.textContent = t.command; c.className = '';
    const a = $('rxAction'); a.textContent = rx.uncertain ? 'unsure' : rx.action; a.className = rx.uncertain ? 'uncertain' : rx.action === 'impossible_action' ? 'impossible' : '';
    const pc = $('rxPct'); pc.textContent = fmt.pct(p) + (rx.uncertain ? ' · uncertain' : ''); pc.className = 'rx-pct ' + (rx.uncertain ? 'uncertain' : p >= 0.85 ? 'high' : 'medium');
    $('rx').style.setProperty('--conf', String(Math.max(0, Math.min(1, p || 0))));
  }

  function renderXrayPanel(command, rx) {
    $('rxEmpty').hidden = true; $('rxBody').hidden = false;
    $('rxCmd').textContent = command; $('rxCmd').className = '';
    const code = $('rxAction');
    const action = rx.uncertain ? 'unsure' : rx.action;
    code.textContent = action;
    code.className = rx.uncertain ? 'uncertain' : rx.action === 'impossible_action' ? 'impossible' : '';
    const pct = $('rxPct');
    const p = rx.uncertain ? (rx.top[0] && rx.top[0].p) : rx.p;
    pct.textContent = fmt.pct(p) + (rx.uncertain ? ' · uncertain' : '');
    pct.className = 'rx-pct ' + (rx.uncertain ? 'uncertain' : p >= 0.85 ? 'high' : 'medium');
    // the dial needle shows confidence; the tape prints the chosen action
    const rxEl = $('rx');
    rxEl.style.setProperty('--conf', String(Math.max(0, Math.min(1, p || 0))));
    rxEl.classList.remove('decoded'); void rxEl.offsetWidth; rxEl.classList.add('decoded');
    react();
    const probs = {}; (rx.top || []).forEach((t) => { probs[t.id] = t.p; });
    bars($('rxBars'), probs, { limit: 4, tones: { impossible_action: 'danger' } });
    const tone = $('rxTone'); tone.innerHTML = '';
    ['polite', 'neutral', 'rude', 'funny'].forEach((k) => {
      const v = (rx.tone.probs || {})[k] || 0;
      tone.append(el('div', { class: 'tone' + (rx.tone.choice === k ? ' on' : '') }, [el('span', { class: 'flag', 'aria-hidden': 'true' }), el('span', { text: TONE_NAMES[k] }), el('b', { text: fmt.pct(v) })]));
    });
    const ex = $('rxExtra'); ex.innerHTML = '';
    if (rx.absurd && rx.absurd.choice !== 'not_applicable' && (rx.action === 'impossible_action' || rx.absurd.p >= 0.6)) ex.append(el('span', { class: 'jev-badge low', text: `category: ${ABSURD_NAMES[rx.absurd.choice] || rx.absurd.choice} ${fmt.pct(rx.absurd.p)}` }));
    if (rx.object && rx.object.choice !== 'no_object') ex.append(el('span', { class: 'jev-badge info', text: `target: ${rx.object.choice} ${fmt.pct(rx.object.p)}` }));
    $('rxN').textContent = `Jev chose from ${rx.action_count} actions currently available`;
    const chips = $('rxChips'); chips.innerHTML = '';
    const newActions = previousActions.length ? rx.actions.filter((id) => !previousActions.includes(id)) : [];
    const mark = newActions.length <= 3 ? newActions : [];
    rx.actions.forEach((id) => chips.append(el('span', { class: (id === rx.action && !rx.uncertain ? 'on' : '') + (mark.includes(id) ? ' new' : ''), text: id, title: mark.includes(id) ? 'unlocked by your last move' : '' })));
    previousActions = rx.actions;
    $('rxMeta').innerHTML = `<span><b>${fmt.ms(rx.latency_ms)}</b>${rx.cached ? ' (cached)' : ''}</span><span>4 questions · <b>1</b> call</span><span title="cost of this call"><b>${fmt.usd(rx.cost)}</b></span>`;
  }

  // ------------------------------------------------------------------ game state → screen
  async function applyState(nextState, effects) {
    const previous = state;
    state = nextState;
    if (nextState.stats && nextState.stats.now) clockOffset = nextState.stats.now - Date.now();
    body.dataset.room = nextState.room;
    body.dataset.inventory = nextState.inventory.map((i) => i.id).join(',');
    body.dataset.ended = nextState.endedAt ? '1' : '0';
    body.dataset.question = nextState.pendingChoice ? '1' : '0';
    body.dataset.bip = (nextState.bip && nextState.bip.face) || '';
    body.dataset.commands = String(nextState.stats.commands);
    // sceneAnimation
    if (!svg || nextState.room !== currentRoom) {
      if (svg && !reduceMotion) { sceneEl.classList.add('fade'); await sleep(200); }
      svg = EscapeScene.render(sceneEl, nextState.room); currentRoom = nextState.room;
      sceneEl.classList.remove('fade');
    }
    EscapeScene.update(svg, nextState);
    if (effects && effects.target) EscapeScene.highlight(svg, effects.target, effects.effect);
    const names = { office: "Dr. Maestro's Office", laboratory: 'Laboratory', exit: 'Exit Hallway' };
    $('sceneLabel').innerHTML = `Plate ${ROMAN[nextState.roomNumber] || nextState.roomNumber} · <b>${JevKit.escapeHtml(nextState.roomName || names[nextState.room])}</b> · room ${nextState.roomNumber} of 3`;
    // inventory (pockets)
    const inventory = $('inventory'); inventory.innerHTML = '';
    const had = previous ? previous.inventory.map((i) => i.id) : nextState.inventory.map((i) => i.id);
    for (let i = 0; i < 3; i++) {
      const it = nextState.inventory[i];
      if (it) inventory.append(el('button', { type: 'button', class: 'slot full' + (!had.includes(it.id) ? ' new' : ''), title: 'Examine ' + it.name, 'data-item': it.id, onclick: () => suggestCommand('examine ' + it.name.toLowerCase()) }, [DRAWINGS[it.id] ? svgUse(DRAWINGS[it.id], 'drawing') : el('span', { class: 'em', text: it.emoji }), it.name]));
      else inventory.append(el('span', { class: 'slot', text: '·' }));
    }
    // map (layout)
    document.querySelectorAll('#map .node').forEach((n) => {
      const s = n.dataset.room;
      n.className = 'node' + (s === nextState.room ? ' here' : nextState.visited.includes(s) ? ' seen' : '');
    });
    const doors = { lab: nextState.flags.labDoorOpen, exit: nextState.flags.exitDoorOpen };
    document.querySelectorAll('#map .link').forEach((l) => { const ab = doors[l.dataset.door]; l.className = 'link' + (ab ? ' open' : ''); l.title = ab ? 'door open' : 'door locked'; });
    // HUD and examples
    $('hudCommands').textContent = fmt.int(nextState.stats.commands);
    $('hudCommandsLabel').textContent = nextState.stats.commands === 1 ? 'command' : 'commands';
    $('hudHints').textContent = fmt.int(nextState.stats.hints);
    $('hudHintsLabel').textContent = nextState.stats.hints === 1 ? 'hint' : 'hints';
    tick();
    const chips = $('chips'); chips.innerHTML = '';
    (nextState.examples || []).forEach((t) => chips.append(el('button', { class: 'jev-chip', type: 'button', onclick: () => typeExample(t) }, [t])));
    if (!nextState.examples || !nextState.examples.length) chips.append(el('span', { class: 'dim', text: 'Game complete. How about another round?' }));
  }

  function tick() {
    if (!state) return;
    const s = state.stats;
    const endedAt = s.endedAt || (Date.now() + clockOffset);
    $('hudTime').textContent = mmss(Math.max(0, endedAt - s.startedAt));
  }
  setInterval(tick, 500);

  // ------------------------------------------------------------------ turns
  function newTurn() { const t = el('div', { class: 'turn' }); logEl.append(t); scrollLog(); return t; }
  function questionButtons(turnEl, options, active) {
    const box = el('div', { class: 't-opts' });
    const all = [...options.map((o) => ({ id: o.id, txt: o.label || o.id })), { id: 'none', txt: 'none of these', ghost: true }];
    all.forEach((o) => box.append(el('button', { type: 'button', class: o.ghost ? 'ghost' : '', 'data-action': o.id, disabled: !active, onclick: (e) => chooseOption(o.id, turnEl, box, e.currentTarget) }, [o.txt])));
    turnEl.append(box);
  }
  function renderSavedTurn(t, last) {
    const tEl = newTurn();
    if (t.command) tEl.append(el('div', { class: 't-cmd', text: t.command }));
    if (t.choice) tEl.append(el('div', { class: 't-cmd chosen', text: t.choice === 'none' ? 'none of these' : `you chose: ${t.choiceLabel || t.choice}` }));
    if (t.xray) tEl.append(xrayLine(t.xray));
    for (const s of t.lines || []) { const d = el('div', { class: 't-line ' + (CLS[s.type] || 't-narr') }); tEl.append(d); writeText(d, s.text, false); }
    if (t.options && t.options.length) questionButtons(tEl, t.options, last && state && state.pendingChoice);
  }

  async function sendCommand(text) {
    text = String(text || '').trim();
    if (!text) { input.focus(); return; }
    if (!sid) { toast('Click "Start Escape" first.'); return; }
    if (state && state.endedAt) { toast('You already escaped! Click "Play Again".'); return; }
    if (pending) { if (queue.length < 2) queue.push(text); else toast('Easy! One command at a time.'); return; }
    pending = true; body.dataset.pending = '1'; setBusy(+1); skipTyping = false;
    const tEl = newTurn();
    tEl.append(el('div', { class: 't-cmd', text: text }));
    const rxc = $('rxCmd'); rxc.textContent = text; rxc.className = ''; // show the input while the instrument decodes it
    const thinking = el('div', { class: 't-rx' }, [el('span', { class: 'thinking jev-pulse', text: 'Jev is deciding…' })]);
    tEl.append(thinking); scrollLog();
    try {
      const r = await api('/api/command', { sid, text }, { label: 'command' });
      const rx = r.turn.xray;
      thinking.replaceWith(xrayLine(rx));
      renderXrayPanel(text, rx);
      body.dataset.action = rx.uncertain ? 'question' : rx.action;
      const sceneAnimation = applyState(r.state, { target: r.target, effect: r.effect });
      if (r.effect === 'escape') celebrate();
      await writeLines(tEl, r.turn.lines, true);
      await sceneAnimation;
      if (r.state.pendingChoice) questionButtons(tEl, r.state.pendingChoice, true);
      scrollLog();
      if (r.state.endedAt) scheduleFinal(r.state.endedAt);
    } catch (e) {
      thinking.remove();
      const d = el('div', { class: 't-line t-sis' }); tEl.append(d);
      writeText(d, e.message || 'Could not reach the server.', false);
      if (e.code === 'session_expired') { LS.del('escape.sid'); sid = null; showIntro(); }
      if (e.code === 'finished' && state && state.endedAt) showFinal(state.endedAt);
    } finally {
      pending = false; body.dataset.pending = '0'; setBusy(-1);
      if (queue.length) sendCommand(queue.shift());
      else if (!coarsePointer && document.activeElement !== input && !(state && state.endedAt)) input.focus();
    }
  }

  async function chooseOption(action, tEl, box, btn) {
    if (pending) return;
    box.querySelectorAll('button').forEach((b) => { b.disabled = true; });
    btn.classList.add('picked');
    pending = true; setBusy(+1); skipTyping = false;
    try {
      const r = await api('/api/choose', { sid, action }, { label: 'choice' });
      const t = r.turn;
      tEl.append(el('div', { class: 't-cmd chosen', text: action === 'none' ? 'none of these' : `you chose: ${t.choiceLabel || action}` }));
      body.dataset.action = action;
      const sceneAnimation = applyState(r.state, { target: r.target, effect: r.effect });
      if (r.effect === 'escape') celebrate();
      await writeLines(tEl, t.lines, true);
      await sceneAnimation;
      if (r.state.endedAt) scheduleFinal(r.state.endedAt);
    } catch (e) {
      box.querySelectorAll('button').forEach((b) => { b.disabled = false; });
    } finally { pending = false; setBusy(-1); input.focus(); }
  }

  async function typeExample(text) {
    if (!sid) { await newGame(); if (!sid) return; }
    if (pending || typingCmd || (state && state.endedAt)) return;
    typingCmd = true; setBusy(+1);
    input.value = '';
    const step = reduceMotion ? text.length : 1;
    for (let i = step; i <= text.length; i += step) { input.value = text.slice(0, i); await sleep(14); }
    input.value = text;
    typingCmd = false; setBusy(-1);
    input.value = '';
    sendCommand(text);
  }
  function suggestCommand(text) { if (!sid || (state && state.endedAt)) return; input.value = text; input.focus(); input.setSelectionRange(text.length, text.length); }

  form.addEventListener('submit', (e) => { e.preventDefault(); const t = input.value; input.value = ''; sendCommand(t); });
  logEl.addEventListener('click', () => { skipTyping = true; });
  input.addEventListener('keydown', () => { if (busy && !pending) skipTyping = true; });
  sceneEl.addEventListener('click', (e) => { const g = e.target.closest && e.target.closest('[data-obj]'); if (g && SUGGESTION[g.dataset.obj]) suggestCommand(SUGGESTION[g.dataset.obj]); });

  // ------------------------------------------------------------------ start / resume / finish
  function showIntro() { $('intro').hidden = false; $('final').hidden = true; loadInfo(); }
  function rankingItems(list, you, empty) {
    if (!list || !list.length) return `<li class="empty"><span></span><span class="n dim">${empty || 'No one has escaped today. Be the first!'}</span></li>`;
    return list.map((e) => `<li class="${e.id === you ? 'me' : ''}"><span class="p">${e.pos}.</span><span class="n">${JevKit.escapeHtml(e.nickname)}</span><span class="t">${mmss(e.time_ms)}</span><span class="c">${e.commands} commands</span></li>`).join('');
  }
  async function loadInfo() {
    try {
      const r = await api('/api/info', undefined, { silent: true });
      $('introRank').innerHTML = `<div class="rank-t"><b>Today's leaderboard</b> · ${fmt.int(r.stats.games)} games, ${fmt.int(r.stats.escapes)} escapes</div><ol class="rank">${rankingItems(r.ranking.slice(0, 5))}</ol>`;
      if (!sid && r.examples) { const chips = $('chips'); chips.innerHTML = ''; r.examples.forEach((t) => chips.append(el('button', { class: 'jev-chip', type: 'button', onclick: () => typeExample(t) }, [t]))); }
    } catch {}
  }

  async function newGame() {
    setBusy(+1);
    try {
      const r = await api('/api/new', {}, { label: 'new game' });
      sid = r.sid; LS.set('escape.sid', sid);
      logEl.innerHTML = ''; previousActions = []; queue.length = 0;
      $('rxEmpty').hidden = false; $('rxBody').hidden = true; resetXray();
      $('intro').hidden = true; $('final').hidden = true;
      const book = $('game'); book.classList.remove('opening'); void book.offsetWidth; book.classList.add('opening');
      await applyState(r.state);
      const tEl = newTurn();
      skipTyping = false;
      await writeLines(tEl, r.turns[0].lines, true);
      input.focus();
    } catch (e) { /* toast already shown */ } finally { setBusy(-1); }
  }

  async function resumeGame(s) {
    try {
      const r = await api('/api/state', { sid: s }, { silent: true });
      sid = s;
      await applyState(r.state);
      logEl.innerHTML = '';
      r.turns.forEach((t, i) => renderSavedTurn(t, i === r.turns.length - 1));
      turnXray([...r.turns].reverse().find((t) => t.xray && t.command));
      $('intro').hidden = true;
      if (r.state.endedAt) showFinal(r.state.endedAt);
      scrollLog();
      return true;
    } catch { LS.del('escape.sid'); return false; }
  }

  function scheduleFinal(endedAt) {
    const currentSid = sid;
    setTimeout(() => { if (sid === currentSid) showFinal(endedAt); }, 1800);
  }
  function showFinal(endedAt) {
    $('final').hidden = false;
    $('finTitle').textContent = endedAt.title;
    const kp = $('finKpis'); kp.innerHTML = '';
    const kpi = (k, v, s) => el('div', { class: 'jev-kpi' }, [el('div', { class: 'k', text: k }), el('div', { class: 'v', text: v }), s ? el('div', { class: 's', text: s }) : null]);
    kp.append(
      kpi('Time', mmss(endedAt.time_ms)),
      kpi('Commands', fmt.int(endedAt.commands), `${fmt.int(endedAt.hints)} hint(s)`),
      kpi('Understood', fmt.pct(endedAt.accuracy), 'on the first try'),
      kpi('Average latency', fmt.ms(endedAt.avg_latency_ms), 'per decision'),
      kpi('Jev decisions', fmt.int(endedAt.decisions), '1 call per command'),
      kpi('Game cost', fmt.usd(endedAt.cost), 'in Jev calls'),
    );
    $('finTones').innerHTML = 'Your tone, according to Jev: ' + ['polite', 'neutral', 'rude', 'funny'].map((k) => `${TONE_NAMES[k]} <b>${fmt.int(endedAt.tones[k] || 0)}</b>`).join(' · ');
    $('finForm').hidden = !!endedAt.ranked;
    loadRanking();
  }
  async function loadRanking(you) {
    try { const r = await api('/api/ranking', undefined, { silent: true }); $('finRank').innerHTML = rankingItems(r.ranking, you, "Today's leaderboard is empty. Add your nickname and take first place!"); } catch {}
  }
  $('finForm').addEventListener('submit', async (e) => {
    e.preventDefault();
    const btn = $('finSave'); btn.disabled = true;
    try {
      const r = await api('/api/ranking', { sid, nickname: $('finNickname').value }, { label: 'nickname' });
      $('finForm').hidden = true;
      if (state && state.endedAt) state.endedAt.ranked = true;
      $('finRank').innerHTML = rankingItems(r.ranking, r.you);
      toast(r.moderated ? 'Nickname changed to "Anonymous Escapee" (Jev found it inappropriate).' : r.position ? `You are today's number ${r.position}!` : "Escape recorded! It did not make today's top 50 fastest.", 'ok');
    } catch {} finally { btn.disabled = false; }
  });
  $('finPlayAgain').addEventListener('click', () => newGame());
  $('finInspect').addEventListener('click', () => JevKit.inspector.open());
  $('btnStart').addEventListener('click', () => newGame());

  let resetArmed = null;
  $('btnReset').addEventListener('click', () => {
    const b = $('btnReset');
    const inGame = state && !state.endedAt && state.stats.commands > 0;
    if (inGame && !resetArmed) {
      const label = b.innerHTML;
      b.textContent = 'Are you sure? Click again';
      resetArmed = setTimeout(() => { resetArmed = null; b.innerHTML = label; }, 3000);
      b.dataset.label = label;
      return;
    }
    clearTimeout(resetArmed); resetArmed = null; if (b.dataset.label) b.innerHTML = b.dataset.label;
    newGame();
  });

  function celebrate() {
    const f = $('flash'); f.classList.remove('on'); void f.offsetWidth; f.classList.add('on');
    if (reduceMotion) return;
    const colors = ['#C8A15A', '#EBDDBF', '#E6C47E', '#7B1E22', '#F4EAD3', '#8A6A2F'];
    for (let i = 0; i < 90; i++) {
      const c = el('div', { class: 'confetti', style: { left: Math.random() * 100 + 'vw', background: colors[i % colors.length], animationDelay: Math.random() * 0.8 + 's', animationDuration: 2.4 + Math.random() * 1.6 + 's', transform: `rotate(${Math.random() * 360}deg)` } });
      document.body.append(c);
      setTimeout(() => c.remove(), 5000);
    }
  }

  // toggle the x-ray view (saved in this browser)
  const rxT = $('rxToggle');
  if (LS.get('escape.rx') === '0') rxT.checked = false;
  const applyXray = () => { body.classList.toggle('no-rx', !rxT.checked); LS.set('escape.rx', rxT.checked ? '1' : '0'); };
  rxT.addEventListener('change', applyXray); applyXray();

  // startup: show the office in the background and resume a saved game, if available
  setTimeout(() => body.classList.remove('entrance'), 2200); // end of the staged entrance
  (async () => {
    setBusy(+1);
    svg = EscapeScene.render(sceneEl, 'office'); currentRoom = 'office';
    EscapeScene.update(svg, { flags: {}, bip: { face: 'confused' }, room: 'office' });
    const savedSid = LS.get('escape.sid');
    const ok = savedSid ? await resumeGame(savedSid) : false;
    if (!ok) showIntro();
    setBusy(-1);
  })();
})();
