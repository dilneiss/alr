(function () {
  'use strict';
  const { fmt, el, api, bars, toast } = JevKit;
  JevKit.mountTopbar({ title: 'Tron: You vs Jev', tagline: 'An AI that decides every turn in milliseconds' });

  const $ = (id) => document.getElementById(id);
  const body = document.body;
  const LS = { get(k) { try { return localStorage.getItem(k); } catch { return null; } }, set(k, v) { try { localStorage.setItem(k, v); } catch {} } };
  const MOVE_IDS = ['straight', 'turn_left', 'turn_right'];
  const ARROW_GLYPH = { straight: '↑', turn_left: '↰', turn_right: '↱' };
  const MOVE_NAME = { straight: 'GO STRAIGHT', turn_left: 'TURN LEFT', turn_right: 'TURN RIGHT' };
  const MOVE_LABEL = { straight: '↑ straight', turn_left: '↰ turn left', turn_right: '↱ turn right' };
  const CORE = { '#22d3ee': '#e0fbff', '#fb923c': '#fff1e6', '#facc15': '#fffbe0', '#f472b6': '#ffe4f1' };
  const COLOR_EN = { blue: 'blue', orange: 'orange', yellow: 'yellow', pink: 'pink' };
  const coarsePointer = window.matchMedia && window.matchMedia('(pointer: coarse)').matches;
  const reducedMotion = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  // vector arrow of the diagnostic panel: one stroke per move; CSS shows the decision one (data-move) and redraws it on change
  const ARROWS_SVG = '<svg viewBox="0 0 40 40" aria-hidden="true"><path class="s-straight" pathLength="1" d="M20 33V8M12 16l8-8 8 8"/><path class="s-left" pathLength="1" d="M27 33V19H10M16 13l-6 6 6 6"/><path class="s-right" pathLength="1" d="M13 33V19h17M24 13l6 6-6 6"/></svg>';
  const flashLed = (led) => { if (!reducedMotion && led && led.animate) led.animate([{ opacity: 1, transform: 'scale(1.45)' }, { opacity: 0.55, transform: 'scale(1)' }], { duration: 320, easing: 'ease-out' }); };
  const pad3 = (k) => String(Math.max(0, k | 0)).padStart(3, '0');

  let P = null; // current match

  // ------------------------------------------------------------------ arena renderer (layered canvas)
  const R = (() => {
    const cv = $('arena'), ctx = cv.getContext('2d');
    const bg = document.createElement('canvas'), bgx = bg.getContext('2d');
    const tr = document.createElement('canvas'), trx = tr.getContext('2d');   // glow (thick stroke)
    const tc = document.createElement('canvas'), tcx = tc.getContext('2d');   // light core (never covered)
    let GW = 48, GH = 32, c = 18, dpr = 1, cw = 0, ch = 0, shake = 0, lastTime = performance.now();
    let bikes = [], part = [];
    const hud = {};

    function resizeCanvas() {
      const wrap = $('arenaWrap');
      const larg = wrap.clientWidth;
      const topo = wrap.getBoundingClientRect().top + window.scrollY;
      const alt = window.innerWidth > 1180 ? window.innerHeight - topo - 22 : 9999;
      c = Math.max(6, Math.floor(Math.min(larg / GW, alt / GH)));
      dpr = Math.min(2, window.devicePixelRatio || 1);
      cw = c * GW; ch = c * GH;
      for (const k of [cv, bg, tr, tc]) { k.width = Math.round(cw * dpr); k.height = Math.round(ch * dpr); }
      cv.style.width = cw + 'px'; cv.style.height = ch + 'px';
      for (const g of [ctx, bgx, trx, tcx]) g.setTransform(dpr, 0, 0, dpr, 0, 0);
      background(); redrawTrails();
    }
    function background() {
      bgx.fillStyle = '#03050b'; bgx.fillRect(0, 0, cw, ch);
      const g = bgx.createRadialGradient(cw / 2, ch / 2, 0, cw / 2, ch / 2, cw * 0.7);
      g.addColorStop(0, 'rgba(34,211,238,0.07)'); g.addColorStop(1, 'rgba(0,0,0,0)');
      bgx.fillStyle = g; bgx.fillRect(0, 0, cw, ch);
      bgx.lineWidth = 1;
      for (let x = 0; x <= GW; x++) { bgx.strokeStyle = x % 4 === 0 ? 'rgba(34,211,238,0.14)' : 'rgba(34,211,238,0.05)'; bgx.beginPath(); bgx.moveTo(x * c + 0.5, 0); bgx.lineTo(x * c + 0.5, ch); bgx.stroke(); }
      for (let y = 0; y <= GH; y++) { bgx.strokeStyle = y % 4 === 0 ? 'rgba(34,211,238,0.14)' : 'rgba(34,211,238,0.05)'; bgx.beginPath(); bgx.moveTo(0, y * c + 0.5); bgx.lineTo(cw, y * c + 0.5); bgx.stroke(); }
      bgx.save(); bgx.strokeStyle = 'rgba(103,232,249,0.85)'; bgx.lineWidth = 2; bgx.shadowColor = '#22d3ee'; bgx.shadowBlur = 14; bgx.strokeRect(1, 1, cw - 2, ch - 2); bgx.restore();
    }
    const center = (p) => [(p[0] + 0.5) * c, (p[1] + 0.5) * c];
    function glowSegment(g, m, a, b) {
      const [ax, ay] = center(a), [bx, by] = center(b);
      g.save(); g.lineCap = 'round';
      g.strokeStyle = m.hex; g.shadowColor = m.hex; g.shadowBlur = c * 0.9; g.lineWidth = Math.max(2, c * 0.46);
      g.beginPath(); g.moveTo(ax, ay); g.lineTo(bx, by); g.stroke();
      g.restore();
    }
    function coreSegment(g, m, a, b) {
      const [ax, ay] = center(a), [bx, by] = center(b);
      g.save(); g.lineCap = 'round'; g.strokeStyle = m.core; g.lineWidth = Math.max(1, c * 0.14);
      g.beginPath(); g.moveTo(ax, ay); g.lineTo(bx, by); g.stroke();
      g.restore();
    }
    function commit(m, until) {
      while (m.done < until) { glowSegment(trx, m, m.path[m.done - 1], m.path[m.done]); coreSegment(tcx, m, m.path[m.done - 1], m.path[m.done]); m.done++; }
    }
    function redrawTrails() {
      trx.clearRect(0, 0, cw, ch); tcx.clearRect(0, 0, cw, ch);
      for (const m of bikes) { m.done = 1; commit(m, m.path.length - (m.anim ? 1 : 0)); }
    }
    function reset(d) {
      GW = d.W; GH = d.H;
      bikes = d.bikes.map((m) => ({ ...m, core: CORE[m.hex] || '#fff', path: (m.path || [[m.x, m.y]]).map((p) => [p[0], p[1]]), done: 1, anim: null }));
      part = []; for (const k of Object.keys(hud)) delete hud[k];
      resizeCanvas();
    }
    function tick(d) {
      const now = performance.now();
      const dur = Math.min(d.T * 0.8, 190);
      for (const s of d.bikes) {
        const m = bikes[s.i]; if (!m) continue;
        const lastPos = m.path[m.path.length - 1];
        if (m.anim) { commit(m, m.path.length); m.anim = null; }
        if (s.alive && (lastPos[0] !== s.x || lastPos[1] !== s.y)) { m.path.push([s.x, s.y]); m.anim = reducedMotion ? null : { t0: now, dur }; if (!m.anim) commit(m, m.path.length); }
        m.dir = s.dir;
        if (m.alive && !s.alive) boom(m, s.crash || { x: s.x, y: s.y });
        m.alive = s.alive;
      }
    }
    function boom(m, pos) {
      const [x, y] = center([pos.x, pos.y]);
      shake = reducedMotion ? 0 : 7;
      for (let i = 0; i < 70; i++) {
        const a = Math.random() * Math.PI * 2, v = (0.5 + Math.random() * 3.5) * c;
        part.push({ x, y, vx: Math.cos(a) * v, vy: Math.sin(a) * v, life: 0.6 + Math.random() * 0.7, t: 0, color: Math.random() < 0.3 ? '#ffffff' : m.hex });
      }
      part.push({ ring: true, x, y, t: 0, life: 0.7, color: m.hex });
    }
    function bike(m, hx, hy) {
      const [x, y] = center([hx, hy]);
      const ang = [-Math.PI / 2, 0, Math.PI / 2, Math.PI][m.dir] || 0;
      ctx.save(); ctx.translate(x, y);
      const halo = ctx.createRadialGradient(0, 0, 0, 0, 0, c * 2.2);
      halo.addColorStop(0, m.hex + '88'); halo.addColorStop(1, m.hex + '00');
      ctx.fillStyle = halo; ctx.beginPath(); ctx.arc(0, 0, c * 2.2, 0, Math.PI * 2); ctx.fill();
      ctx.rotate(ang);
      ctx.shadowColor = m.hex; ctx.shadowBlur = c * 1.2; ctx.fillStyle = m.hex;
      rr(ctx, -c * 0.95, -c * 0.36, c * 1.55, c * 0.72, c * 0.3); ctx.fill();
      ctx.shadowBlur = 0; ctx.fillStyle = m.core;
      rr(ctx, -c * 0.6, -c * 0.14, c * 1.0, c * 0.28, c * 0.14); ctx.fill();
      ctx.fillStyle = '#ffffff'; ctx.beginPath(); ctx.arc(c * 0.46, 0, c * 0.17, 0, Math.PI * 2); ctx.fill();
      ctx.restore();
    }
    function rr(g, x, y, w, h, r) { g.beginPath(); g.moveTo(x + r, y); g.arcTo(x + w, y, x + w, y + h, r); g.arcTo(x + w, y + h, x, y + h, r); g.arcTo(x, y + h, x, y, r); g.arcTo(x, y, x + w, y, r); g.closePath(); }
    function drawHud(m, hx, hy, occupied) {
      const d = hud[m.i]; if (!d || c < 12) return;
      const bw = 150, bh = 74;
      const [x, y] = center([hx, hy]);
      const cand = [[x + c * 1.4, y - bh - c * 1.1], [x - c * 1.4 - bw, y - bh - c * 1.1], [x + c * 1.4, y + c * 1.3], [x - c * 1.4 - bw, y + c * 1.3]]
        .map(([a, b2]) => [Math.max(6, Math.min(cw - bw - 6, a)), Math.max(6, Math.min(ch - bh - 6, b2))]);
      const crashes = (a, b2) => occupied.some((o) => a < o[0] + o[2] + 6 && a + bw + 6 > o[0] && b2 < o[1] + o[3] + 6 && b2 + bh + 6 > o[1]);
      const [bx, by] = cand.find(([a, b2]) => !crashes(a, b2)) || cand[0];
      occupied.push([bx, by, bw, bh]);
      ctx.save();
      ctx.globalAlpha = 0.95;
      ctx.strokeStyle = m.hex + '88'; ctx.lineWidth = 1; ctx.beginPath(); ctx.moveTo(x, y); ctx.lineTo(bx + (bx > x ? 0 : bw), by + bh / 2); ctx.stroke();
      ctx.fillStyle = 'rgba(3,8,16,0.86)'; rr(ctx, bx, by, bw, bh, 9); ctx.fill();
      ctx.strokeStyle = m.hex; ctx.globalAlpha = 0.8; rr(ctx, bx + 0.5, by + 0.5, bw - 1, bh - 1, 9); ctx.stroke(); ctx.globalAlpha = 1;
      ctx.font = '800 10px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace';
      ctx.textBaseline = 'middle';
      ctx.fillStyle = m.hex; ctx.fillText('JEV', bx + 9, by + 12);
      ctx.fillStyle = '#cbd5e1'; ctx.fillText(d.fallback ? 'autopilot' : (d.mode === 'attack' ? 'attack' : d.mode === 'defend' ? 'defend' : d.mode === 'survive' ? 'survive' : d.mode === 'escape' ? 'escape' : (d.mode || '')), bx + 34, by + 12);
      ctx.textAlign = 'right'; ctx.fillStyle = d.fallback ? '#f87171' : '#94a3b8'; ctx.fillText(d.fallback ? 'late' : d.lat + ' ms', bx + bw - 9, by + 12); ctx.textAlign = 'left';
      MOVE_IDS.forEach((id, j) => {
        const p = (d.probs && d.probs[id]) || 0, yy = by + 28 + j * 15, on = id === d.move;
        ctx.fillStyle = on ? '#ffffff' : '#94a3b8'; ctx.font = (on ? '900 ' : '700 ') + '11px ui-monospace, SFMono-Regular, Menlo, monospace';
        ctx.fillText(ARROW_GLYPH[id], bx + 10, yy);
        ctx.fillStyle = 'rgba(255,255,255,0.08)'; rr(ctx, bx + 26, yy - 4, 80, 8, 4); ctx.fill();
        if (p > 0.005) { ctx.fillStyle = on ? m.hex : 'rgba(148,163,184,0.55)'; rr(ctx, bx + 26, yy - 4, Math.max(8, 80 * p), 8, 4); ctx.fill(); }
        ctx.fillStyle = on ? '#ffffff' : '#94a3b8'; ctx.textAlign = 'right'; ctx.fillText(Math.round(p * 100) + '%', bx + bw - 9, yy); ctx.textAlign = 'left';
      });
      ctx.restore();
    }
    function frame(now) {
      const dt = Math.min(0.05, (now - lastTime) / 1000); lastTime = now;
      ctx.clearRect(0, 0, cw, ch);
      ctx.save();
      if (shake > 0) { ctx.translate((Math.random() - 0.5) * shake, (Math.random() - 0.5) * shake); shake *= 0.88; if (shake < 0.3) shake = 0; }
      ctx.drawImage(bg, 0, 0, cw, ch);
      ctx.drawImage(tr, 0, 0, cw, ch);
      const heads = [], partials = [];
      for (const m of bikes) {
        const n = m.path.length, last = m.path[n - 1], prev = m.path[n - 2] || last;
        let hx = last[0], hy = last[1];
        if (m.anim) {
          const p = Math.min(1, (now - m.anim.t0) / m.anim.dur);
          if (p < 1) { hx = prev[0] + (last[0] - prev[0]) * p; hy = prev[1] + (last[1] - prev[1]) * p; glowSegment(ctx, m, prev, [hx, hy]); partials.push([m, prev, [hx, hy]]); }
          else { commit(m, n); m.anim = null; }
        }
        if (m.alive) heads.push([m, hx, hy]);
      }
      ctx.drawImage(tc, 0, 0, cw, ch);
      for (const [m, a, b] of partials) coreSegment(ctx, m, a, b);
      for (const [m, hx, hy] of heads) bike(m, hx, hy);
      if (part.length) {
        ctx.save(); ctx.globalCompositeOperation = 'lighter';
        part = part.filter((q) => (q.t += dt) < q.life);
        for (const q of part) {
          const k = 1 - q.t / q.life;
          if (q.ring) { ctx.strokeStyle = q.color; ctx.globalAlpha = k; ctx.lineWidth = 3; ctx.beginPath(); ctx.arc(q.x, q.y, (1 - k) * c * 6, 0, Math.PI * 2); ctx.stroke(); continue; }
          q.x += q.vx * dt; q.y += q.vy * dt; q.vx *= 0.96; q.vy *= 0.96;
          ctx.globalAlpha = k; ctx.fillStyle = q.color; ctx.fillRect(q.x - 1.5, q.y - 1.5, 3, 3);
        }
        ctx.restore();
      }
      const occupied = [];
      for (const [m, hx, hy] of heads) if (m.ctrl === 'jev') drawHud(m, hx, hy, occupied);
      ctx.restore();
      requestAnimationFrame(frame);
    }
    requestAnimationFrame(frame);
    let rz; window.addEventListener('resize', () => { clearTimeout(rz); rz = setTimeout(resizeCanvas, 150); });
    resizeCanvas();
    return { reset, tick, hud, resizeCanvas, get cell() { return c; }, get bikes() { return bikes; } };
  })();

  // ------------------------------------------------------------------ scoreboard, legend, panels
  // arcade high-score table: one block per matchup, 3-letter initials and wins of the day
  const INITIALS = {
    jev: { initial: 'JEV', name: 'Jev', color: '#19E6FF' }, human: { initial: 'YOU', name: 'You', color: '#FF8A00' },
    robot: { initial: 'BOT', name: 'Classic Bot', color: '#FACC15' }, blue: { initial: 'BLU', name: 'Blue Jev', color: '#22D3EE' }, pink: { initial: 'PNK', name: 'Pink Jev', color: '#F472B6' },
  };
  function renderScoreboard(p) {
    if (!p) return;
    const dd = (n) => String(Math.max(0, n | 0)).padStart(2, '0');
    const block = (title, group, sides) => {
      const rows = sides.map((k) => ({ ...INITIALS[k], v: (group && group[k]) || 0 })).sort((a, b) => b.v - a.v);
      return `<tbody><tr class="hs-group"><th colspan="3" scope="rowgroup">${title}</th></tr>` + rows.map((l, i) =>
        `<tr style="--c:${l.color}"><td class="hs-pos">#${i && l.v < rows[0].v ? i + 1 : 1}</td><td class="hs-initial"><span class="hs-line"><abbr title="${l.name}">${l.initial}</abbr><span class="hs-points" aria-hidden="true"></span></span></td><td class="hs-pts">${dd(l.v)}</td></tr>`).join('') + '</tbody>';
    };
    const day = /^\d{4}-\d{2}-\d{2}$/.test(p.day || '') ? `${p.day.slice(8, 10)}/${p.day.slice(5, 7)}` : 'today';
    $('scoreboard').innerHTML =
      `<table class="hs"><caption>wins · ${day}</caption>` +
      block('You × Jev', p.human, ['jev', 'human']) + block('Jev × Classic Bot', p.robot, ['jev', 'robot']) + block('Jev × Jev', p.jevjev, ['blue', 'pink']) +
      `</table><p class="hs-footer"><span>matches <b>${dd(p.matches)}</b></span>` +
      `<span title="Jev decisions that arrived before the tick, across all of today's matches">on time <b>${p.inTimePct != null ? fmt.pct(p.inTimePct) : '—'}</b></span></p>`;
  }
  function renderLegend(bikes) {
    $('legend').innerHTML = '';
    bikes.forEach((m) => $('legend').append(el('span', { class: 'lg' + (m.alive ? '' : ' dead'), 'data-i': m.i }, [el('span', { class: 'sw', style: { background: m.hex, color: m.hex } }), m.ctrl === 'human' ? 'You (orange)' : m.name === 'Jev' ? 'Jev (blue)' : `${m.name} (${COLOR_EN[m.color] || m.color})`])));
  }
  function renderBrains(bikes) {
    const jevBikes = bikes.filter((m) => m.ctrl === 'jev');
    const box = $('brains'); box.innerHTML = '';
    jevBikes.forEach((m) => {
      const card = el('section', { class: 'brain' + (jevBikes.length > 1 ? ' compact' : ''), 'data-i': m.i, style: `--c:${m.hex}` });
      card.innerHTML = `<div class="brain-head"><span class="dot" aria-hidden="true"></span><h3>${jevBikes.length > 1 ? m.name + ' brain' : 'Jev\'s Brain'}${jevBikes.length > 1 ? '' : ' · bike ' + (COLOR_EN[m.color] || m.color)}</h3><span class="mode-pill" hidden></span></div>
        <div class="brain-dec"><span class="arrow" aria-hidden="true">${ARROWS_SVG}</span><div><b>waiting for the start</b><small>the first decision is already requested during the countdown</small></div></div>
        <div class="bb"></div>
        <table class="sensors"><thead><tr><th></th><th>↑ straight</th><th>↰ left</th><th>↱ right</th></tr></thead><tbody></tbody></table>`;
      box.append(card);
      bars(card.querySelector('.bb'), { straight: 0, turn_left: 0, turn_right: 0 }, { order: 'keys', keys: MOVE_IDS, labels: MOVE_LABEL });
    });
  }
  function updateBrain(j) {
    const card = document.querySelector(`#brains .brain[data-i="${j.i}"]`);
    if (!card) return;
    card.querySelector('.arrow').dataset.move = MOVE_IDS.includes(j.move) ? j.move : '';
    card.classList.toggle('late-decision', !!j.fallback);
    flashLed(card.querySelector('.dot'));
    const dec = card.querySelector('.brain-dec div');
    if (j.fallback) {
      dec.innerHTML = `<b>${MOVE_NAME[j.move]}</b><small class="late"><i class="late-warn" aria-hidden="true">!</i> decision was late → autopilot (most space)</small>`;
      card.querySelector('.bb').style.opacity = '.45';
      return;
    }
    card.querySelector('.bb').style.opacity = '1';
    const p = (j.probs || {})[j.move] || 0;
    dec.innerHTML = `<b>${MOVE_NAME[j.move]}</b><small>${fmt.pct(p)} confidence · <b>${j.lat} ms</b> · on time ✓</small>`;
    bars(card.querySelector('.bb'), j.probs, { order: 'keys', keys: MOVE_IDS, labels: MOVE_LABEL, top: j.move });
    const pill = card.querySelector('.mode-pill');
    if (j.mode) { pill.hidden = false; pill.className = 'mode-pill ' + j.mode; pill.textContent = 'mode: ' + (j.mode === 'attack' ? 'attack' : j.mode === 'defend' ? 'defend' : j.mode === 'survive' ? 'survive' : j.mode === 'escape' ? 'escape' : j.mode); }
    const s = j.sensors || {};
    const freeMoves = MOVE_IDS.filter((id) => s[id] && !s[id].crashes);
    const maxE = Math.max(0, ...freeMoves.map((id) => s[id].space));
    const maxT = Math.max(0, ...freeMoves.map((id) => s[id].territory));
    const cell = (id, field) => {
      const o = s[id]; if (!o) return '<td>—</td>';
      if (o.crashes) return '<td class="bad">CRASH</td>';
      if (field === 'space') return `<td class="${o.space === maxE ? 'best' : ''}">${fmt.int(o.space)}</td>`;
      if (field === 'territory') return `<td class="${o.territory === maxT ? 'best' : ''}">${fmt.int(o.territory)}</td>`;
      const deadEnd = o.space < Math.min(60, maxE * 0.6);
      return `<td class="${o.risk || deadEnd ? 'warn' : ''}">${o.risk ? 'risk!' : deadEnd ? 'dead end' : 'clear'}</td>`;
    };
    card.querySelector('.sensors tbody').innerHTML =
      `<tr><td>accessible space</td>${MOVE_IDS.map((id) => cell(id, 'space')).join('')}</tr>` +
      `<tr><td>territory</td>${MOVE_IDS.map((id) => cell(id, 'territory')).join('')}</tr>` +
      `<tr><td>status</td>${MOVE_IDS.map((id) => cell(id, 'sit')).join('')}</tr>`;
  }

  // latency × deadline chart
  const spark = { pts: [], T: 400 };
  function drawSpark() {
    const cv = $('spark'), w = cv.clientWidth || 380, h = cv.clientHeight || 64, dpr = Math.min(2, window.devicePixelRatio || 1);
    if (cv.width !== Math.round(w * dpr) || cv.height !== Math.round(h * dpr)) { cv.width = Math.round(w * dpr); cv.height = Math.round(h * dpr); }
    const g = cv.getContext('2d'); g.setTransform(dpr, 0, 0, dpr, 0, 0); g.clearRect(0, 0, w, h);
    const N = 60, bw = w / N, ceiling = Math.max(spark.T * 1.6, 1);
    spark.pts.slice(-N).forEach((p, i) => {
      const v = p.ok ? p.lat : spark.T * 1.3;
      const bh = Math.max(2, Math.min(h - 4, (v / ceiling) * (h - 4)));
      g.fillStyle = p.ok ? 'rgba(57,242,138,0.88)' : 'rgba(255,77,77,0.92)';
      g.fillRect(i * bw + 1, h - bh, Math.max(1, bw - 2), bh);
    });
    const yT = h - (spark.T / ceiling) * (h - 4);
    g.strokeStyle = 'rgba(255,176,0,0.95)'; g.setLineDash([4, 4]); g.lineWidth = 1; g.beginPath(); g.moveTo(0, yT); g.lineTo(w, yT); g.stroke(); g.setLineDash([]);
    g.fillStyle = 'rgba(255,176,0,1)'; g.font = '11px "Share Tech Mono", ui-monospace, Menlo, monospace'; g.fillText(`deadline ${Math.round(spark.T)} ms`, 6, Math.max(11, yT - 5));
  }
  if (document.fonts && document.fonts.ready) document.fonts.ready.then(() => drawSpark());
  function updateStats(s) {
    $('kDecisions').textContent = fmt.int(s.decisions);
    $('kInTime').textContent = s.decisions ? fmt.pct(s.inTimePct) : '—';
    $('kLatency').textContent = s.lastLatency != null ? `${s.lastLatency} ms` : '—';
    $('kLatency').title = s.avgLatency != null ? `average ${s.avgLatency} ms · p90 ${s.latencyP90} ms` : '';
    $('kTick').textContent = `${s.T} ms`;
    $('kAvg').textContent = s.avgLatency != null ? `${s.avgLatency} ms` : '—';
    $('kCost').textContent = fmt.usd(s.cost);
    body.dataset.decisions = String(s.decisions);
    body.dataset.inTime = s.decisions ? s.inTimePct.toFixed(3) : '';
  }

  // ------------------------------------------------------------------ match flow
  // the button icon (pause ▸ continue) comes from CSS, via the body data-state
  function setState(e) { if (P) P.state = e; body.dataset.state = e; $('btnPause').hidden = !(e === 'running' || e === 'paused' || e === 'countdown'); $('btnQuit').hidden = !(e === 'running' || e === 'paused' || e === 'countdown'); $('btnPause').textContent = e === 'paused' ? 'Continue' : 'Pause'; }
  function showOverlay(id) { ['ovIntro', 'ovCount', 'ovPause', 'ovOver'].forEach((k) => { $(k).hidden = k !== id; }); }
  function notice(txt) { const a = $('notice'); a.textContent = txt; a.hidden = false; clearTimeout(notice.t); notice.t = setTimeout(() => { a.hidden = true; }, 7000); }

  async function startMatch(mode) {
    if (P && P.starting) return;
    if (P) leaveMatch(true);
    P = { starting: true, mode };
    body.dataset.mode = mode; body.dataset.winner = '';
    LS.set('tron.mode', mode);
    $('dpad').hidden = !(mode === 'human' && (coarsePointer || window.innerWidth < 760));
    try {
      const r = await api('/api/match', { mode }, { label: 'new match' });
      P = { id: r.id, mode, state: 'waiting', T: r.T };
      spark.pts = []; spark.T = r.T; drawSpark();
      connectStream();
    } catch (e) {
      P = null; setState('idle'); showOverlay('ovIntro');
    }
  }

  function connectStream() {
    const es = new EventSource(`/api/match/${encodeURIComponent(P.id)}/sse`);
    const mine = P; mine.es = es;
    const ok = () => P === mine;
    es.addEventListener('start', (e) => { if (ok()) onStart(JSON.parse(e.data)); });
    es.addEventListener('countdown', (e) => { if (ok()) onCountdown(JSON.parse(e.data)); });
    es.addEventListener('tick', (e) => { if (!ok()) return; const d = JSON.parse(e.data); if (d._jev) JevKit.record(d._jev); onTick(d); });
    es.addEventListener('pause', (e) => { if (ok()) { setState('paused'); showOverlay('ovPause'); } });
    es.addEventListener('over', (e) => { es.close(); if (ok()) onOver(JSON.parse(e.data)); });
    es.onerror = () => { if (ok() && es.readyState === EventSource.CLOSED && P.state !== 'over') { notice('The arena connection dropped. Start a new match.'); setState('idle'); showOverlay('ovIntro'); } };
  }

  function onStart(d) {
    P.bikes = d.bikes; P.T = d.T;
    R.reset(d);
    renderLegend(d.bikes); renderBrains(d.bikes);
    updateStats(d.stats);
    $('arenaInfo').innerHTML = `<span class="ai-mode">${d.modeName}</span><span class="ai-step">step <b id="kStep">${pad3(d.k)}</b></span>`;
    setState(d.state);
    if (d.state === 'paused') showOverlay('ovPause');
  }
  function onCountdown({ n }) {
    setState('countdown');
    showOverlay('ovCount');
    const cn = $('countN');
    cn.classList.remove('go'); void cn.offsetWidth;
    cn.textContent = n > 0 ? String(n) : 'GO!';
    if (n === 0) cn.classList.add('go');
    cn.style.animation = 'none'; void cn.offsetWidth; cn.style.animation = '';
    const sub = { human: coarsePointer || window.innerWidth < 760 ? 'You are the ORANGE bike · swipe or use the arrows below' : 'You are the ORANGE bike (on the right) · arrow keys or WASD', robot: 'Jev (blue) × Classic Bot (yellow)', jevjev: 'Blue Jev × Pink Jev · one call decides both' }[P.mode];
    $('countSub').textContent = sub;
    if (n === 0) setTimeout(() => { if (P && P.state !== 'paused' && P.state !== 'over') { showOverlay(null); setState('running'); } }, 650);
  }
  function onTick(d) {
    if (P.state !== 'running') { showOverlay(null); setState('running'); }
    P.T = d.T;
    R.tick(d);
    for (const j of d.jev) {
      updateBrain(j);
      R.hud[j.i] = { probs: j.probs, move: j.move, mode: j.mode, lat: j.lat, fallback: !!j.fallback };
      spark.pts.push({ lat: j.lat || 0, ok: !j.fallback });
    }
    if (spark.pts.length > 120) spark.pts.splice(0, spark.pts.length - 120);
    spark.T = d.T; drawSpark();
    updateStats(d.stats);
    if (d.deaths && d.deaths.length) { P.bikes = P.bikes.map((m) => ({ ...m, alive: d.bikes[m.i].alive })); renderLegend(P.bikes); }
    const kp = $('kStep'); if (kp) kp.textContent = pad3(d.k);
    body.dataset.k = String(d.k);
    const h = d.bikes.find((m) => P.bikes[m.i] && P.bikes[m.i].ctrl === 'human');
    if (h) body.dataset.humanDir = String(h.dir);
    if (d.notice) notice(d.notice);
  }
  function onOver(r) {
    setState('over');
    if (r.abandoned) { showOverlay('ovIntro'); return; }
    renderScoreboard(r.scoreboard);
    const v = r.winner;
    let title, color = '#e8e8ec', side = 'draw';
    if (!v) title = 'DRAW';
    else if (P.mode === 'human') { title = v.ctrl === 'human' ? 'YOU WIN!' : 'JEV WINS'; side = v.ctrl === 'human' ? 'human' : 'jev'; color = v.hex; }
    else if (P.mode === 'robot') { title = v.ctrl === 'jev' ? 'JEV WINS' : 'CLASSIC BOT WINS'; side = v.ctrl === 'jev' ? 'jev' : 'robot'; color = v.hex; }
    else { title = `JEV ${v.color === 'blue' ? 'BLUE' : v.color === 'pink' ? 'PINK' : v.color.toUpperCase()} WINS`; side = v.color; color = v.hex; }
    body.dataset.winner = side;
    const t = $('overTitle'); t.textContent = title; t.style.setProperty('--color', color); // the neon (glow layers) comes from CSS
    $('overReason').textContent = r.reason;
    const s = r.stats;
    const k = (a, b) => `<div><span>${a}</span><b>${b}</b></div>`;
    $('overKpis').innerHTML = k('duration', `${(r.duration_ms / 1000).toFixed(1)} s`) + k('steps', fmt.int(r.k)) + k('Jev decisions', fmt.int(s.decisions)) +
      k('on time', s.decisions ? fmt.pct(s.inTimePct) : '—') + k('average latency', s.avgLatency != null ? `${s.avgLatency} ms` : '—') + k('match cost', fmt.usd(s.cost));
    setTimeout(() => { if (P && P.state === 'over') showOverlay('ovOver'); }, 900);
  }
  function leaveMatch(silent) {
    if (!P) return;
    const p = P; P = null;
    if (p.es) p.es.close();
    if (p.id) fetch(`/api/match/${encodeURIComponent(p.id)}/leave`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{}', keepalive: true }).catch(() => {});
    if (!silent) { setState('idle'); showOverlay('ovIntro'); }
  }

  // ------------------------------------------------------------------ controls
  const KEY_DIR = { ArrowUp: 0, KeyW: 0, ArrowRight: 1, KeyD: 1, ArrowDown: 2, KeyS: 2, ArrowLeft: 3, KeyA: 3 };
  function sendKey(d) {
    if (!P || P.mode !== 'human' || !P.id || !['countdown', 'running'].includes(P.state)) return;
    fetch(`/api/match/${encodeURIComponent(P.id)}/key`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ dir: d }) }).catch(() => {});
    const b = document.querySelector(`#dpad [data-dir="${d}"]`); if (b) { b.classList.add('hit'); setTimeout(() => b.classList.remove('hit'), 120); }
  }
  window.addEventListener('keydown', (e) => {
    const d = KEY_DIR[e.code];
    if (d == null || !P || P.mode !== 'human' || !['countdown', 'running'].includes(P.state)) return;
    e.preventDefault(); sendKey(d);
  });
  let touchStart = null;
  const cv = $('arena');
  cv.addEventListener('pointerdown', (e) => { touchStart = [e.clientX, e.clientY]; });
  cv.addEventListener('pointerup', (e) => {
    if (!touchStart) return;
    const dx = e.clientX - touchStart[0], dy = e.clientY - touchStart[1]; touchStart = null;
    if (Math.max(Math.abs(dx), Math.abs(dy)) < 18) return;
    sendKey(Math.abs(dx) > Math.abs(dy) ? (dx > 0 ? 1 : 3) : (dy > 0 ? 2 : 0));
  });
  document.querySelectorAll('#dpad [data-dir]').forEach((b) => b.addEventListener('pointerdown', (e) => { e.preventDefault(); sendKey(+b.dataset.dir); }));
  document.querySelectorAll('button[data-mode]').forEach((b) => b.addEventListener('click', () => startMatch(b.dataset.mode)));
  $('btnAgain').addEventListener('click', () => startMatch(body.dataset.mode || 'robot'));
  $('btnChangeMode').addEventListener('click', () => { leaveMatch(true); setState('idle'); showOverlay('ovIntro'); });
  $('btnInsp').addEventListener('click', () => JevKit.inspector.open());
  $('btnQuit').addEventListener('click', () => leaveMatch(false));
  const pause = (v) => { if (P && P.id) fetch(`/api/match/${encodeURIComponent(P.id)}/pause`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ pause: v }) }).catch(() => {}); };
  $('btnPause').addEventListener('click', () => { if (!P) return; if (P.state === 'paused') { pause(false); } else pause(true); });
  $('btnContinue').addEventListener('click', () => pause(false));
  document.addEventListener('visibilitychange', () => {
    if (!P || !P.id) return;
    if (document.visibilityState === 'hidden' && ['countdown', 'running'].includes(P.state)) { P.pausedByTab = true; pause(true); }
    else if (document.visibilityState === 'visible' && P.pausedByTab) { P.pausedByTab = false; pause(false); }
  });
  // "Architecture" pop-up open → pauses the match (nobody steers with the diagram in front); closing it resumes
  document.addEventListener('jev:diagram', (e) => {
    if (!P || !P.id) return;
    if (e.detail && e.detail.open && ['countdown', 'running'].includes(P.state)) { P.pausedByDiagram = true; pause(true); }
    else if (e.detail && !e.detail.open && P.pausedByDiagram) { P.pausedByDiagram = false; pause(false); }
  });
  window.addEventListener('pagehide', () => { if (P && P.id && P.state !== 'over') navigator.sendBeacon && navigator.sendBeacon(`/api/match/${encodeURIComponent(P.id)}/leave`, new Blob(['{}'], { type: 'application/json' })); });

  // ------------------------------------------------------------------ startup
  R.reset({ W: 48, H: 32, bikes: [
    { i: 0, hex: '#22d3ee', x: 17, y: 5, dir: 1, alive: true, ctrl: 'deco', path: [[3, 9], [4, 9], [5, 9], [6, 9], [7, 9], [8, 9], [9, 9], [9, 8], [9, 7], [9, 6], [9, 5], [10, 5], [11, 5], [12, 5], [13, 5], [14, 5], [15, 5], [16, 5], [17, 5]] },
    { i: 1, hex: '#fb923c', x: 30, y: 26, dir: 3, alive: true, ctrl: 'deco', path: [[44, 22], [43, 22], [42, 22], [41, 22], [40, 22], [39, 22], [38, 22], [38, 23], [38, 24], [38, 25], [38, 26], [37, 26], [36, 26], [35, 26], [34, 26], [33, 26], [32, 26], [31, 26], [30, 26]] },
  ] });
  setState('idle');
  api('/api/info', undefined, { silent: true }).then((r) => { renderScoreboard(r.scoreboard); spark.T = r.tick; drawSpark(); })
    .catch(() => { if (!$('scoreboard').querySelector('.hs')) $('scoreboard').innerHTML = '<p class="hs-loading hs-off">scoreboard unavailable right now</p>'; });
  const q = new URLSearchParams(location.search).get('mode');
  if (q && ['human', 'robot', 'jevjev'].includes(q)) startMatch(q);
})();
