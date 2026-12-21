// Tron: You vs Jev — authoritative per-match server.
// On every step Jev chooses straight / turn_left / turn_right by reading arena sensors (space via flood fill,
// territory, crash risk). Pipeline: as soon as a tick is applied, the decision request for the next tick is already sent.
// The tick interval adapts to Jev's measured latency; a decision that arrives after the tick becomes a deterministic fallback
// (option with the most space) and is honestly counted as "late".
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { createApp, HttpError } from '../../shared/server/kit.mjs';
import { W, H, MOVE_IDS, newArena, step, sensors, classicBot, bikeView, bikeQuestions, RULES, isolated, bikeSpace } from './engine.mjs';

const DIR = path.dirname(fileURLToPath(import.meta.url));
const DATA_DIR = process.env.DATA_DIR || path.join(DIR, 'data-runtime');
fs.mkdirSync(DATA_DIR, { recursive: true });

const MODES = {
  human: { name: 'You vs Jev', bikes: [{ id: 'jev', name: 'Jev', color: 'blue', hex: '#22d3ee', ctrl: 'jev' }, { id: 'you', name: 'You', color: 'orange', hex: '#fb923c', ctrl: 'human' }] },
  robot: { name: 'Jev vs Classic Bot', bikes: [{ id: 'jev', name: 'Jev', color: 'blue', hex: '#22d3ee', ctrl: 'jev' }, { id: 'robot', name: 'Classic Bot', color: 'yellow', hex: '#facc15', ctrl: 'robot' }] },
  jevjev: { name: 'Jev vs Jev', bikes: [{ id: 'jev', name: 'Blue Jev', color: 'blue', hex: '#22d3ee', ctrl: 'jev' }, { id: 'jev2', name: 'Pink Jev', color: 'pink', hex: '#f472b6', ctrl: 'jev' }] },
};
const MAX_TICKS = 700;          // per-match cap (≈ US$ 0.03 worst case)
const MAX_ACTIVE = 16;          // simultaneous matches on the server
const MAX_PER_IP = 2;           // simultaneous matches per IP
const T_MIN = 240, T_MAX = 700; // adaptive tick bounds (ms)
const COUNTDOWN = 3;

// ---------------------------------------------------------------- daily scoreboard (persisted)
const SCOREBOARD_FILE = path.join(DATA_DIR, 'scoreboard.json');
const today = () => new Intl.DateTimeFormat('en-CA', { timeZone: 'America/Sao_Paulo' }).format(new Date());
const emptyScoreboard = () => ({ day: today(), human: { jev: 0, human: 0, draw: 0 }, robot: { jev: 0, robot: 0, draw: 0 }, jevjev: { blue: 0, pink: 0, draw: 0 }, matches: 0, decisions: 0, inTime: 0, cost: 0 });
let scoreboard = emptyScoreboard();
try { const p = JSON.parse(fs.readFileSync(SCOREBOARD_FILE, 'utf8')); if (p && p.day) scoreboard = { ...emptyScoreboard(), ...p }; } catch {}
function scoreboardToday() { if (scoreboard.day !== today()) scoreboard = emptyScoreboard(); return scoreboard; }
const saveScoreboard = () => fs.writeFile(SCOREBOARD_FILE, JSON.stringify(scoreboard), () => {});

// ---------------------------------------------------------------- global latency (for the initial tick)
const latGlobal = [];
const pct = (arr, p) => { if (!arr.length) return null; const s = [...arr].sort((a, b) => a - b); return s[Math.min(s.length - 1, Math.floor(p * s.length))]; };
const clampT = (t) => Math.max(T_MIN, Math.min(T_MAX, Math.round(t)));
// tick deadline = margin over the measured latency: max(p90 + 90 ms, p95 + 40 ms)
const targetTick = (l) => clampT(Math.max(pct(l, 0.9) + 90, pct(l, 0.95) + 40));
const initialTick = () => { const l = latGlobal.slice(-60); return l.length < 8 ? 520 : targetTick(l); };
let budgetExhaustedUntil = 0;

// ---------------------------------------------------------------- match
const MATCHES = new Map();

class Match {
  constructor(mode, ip) {
    this.id = crypto.randomBytes(9).toString('base64url');
    this.mode = mode; this.ip = ip; this.createdAt = Date.now();
    this.A = newArena(MODES[mode].bikes);
    for (const b of this.A.bikes) b.path = [[b.x, b.y]];
    this.T = initialTick();
    this.state = 'waiting'; // waiting | countdown | running | paused | over
    this.clients = new Set();
    this.keys = [];
    this.pend = new Map();      // target tick → { [bike]: decision }
    this.debugs = [];           // completed calls since the last tick (go to the inspector)
    this.lat = [];
    this.st = { decisions: 0, inTime: 0, calls: 0, errors: 0, cost: 0, start: null, over: null };
    this.timer = null; this.nextTick = 0; this.abandonTimer = null; this.notice = null;
    this.cleanupTimer = setTimeout(() => { if (!this.clients.size && this.state === 'waiting') this.endMatch('abandoned'); }, 20000);
  }

  get jevBikes() { return this.A.bikes.filter((b) => b.ctrl === 'jev'); }
  send(ev, obj) { for (const c of this.clients) c.send(ev, obj); }

  bikeSummary() { return this.A.bikes.map((b) => ({ i: b.i, id: b.id, name: b.name, color: b.color, hex: b.hex, ctrl: b.ctrl, x: b.x, y: b.y, dir: b.dir, alive: b.alive, cause: b.cause, crash: b.crash })); }
  stats() {
    const lat = this.lat;
    return {
      decisions: this.st.decisions, inTime: this.st.inTime, inTimePct: this.st.decisions ? this.st.inTime / this.st.decisions : 1,
      lastLatency: lat.length ? lat[lat.length - 1] : null, avgLatency: lat.length ? Math.round(lat.reduce((a, b) => a + b, 0) / lat.length) : null,
      latencyP90: pct(lat, 0.9), cost: this.st.cost, calls: this.st.calls, T: this.T,
    };
  }

  connectStream(ch) {
    this.clients.add(ch);
    clearTimeout(this.abandonTimer); this.abandonTimer = null;
    ch.send('start', {
      id: this.id, mode: this.mode, modeName: MODES[this.mode].name, W, H, T: this.T, k: this.A.k, state: this.state,
      bikes: this.bikeSummary().map((m, i) => ({ ...m, path: this.A.bikes[i].path })), stats: this.stats(),
    });
    if (this.state === 'waiting' || (this.state === 'paused' && !this.manualPause)) this.countdown();
    if (this.state === 'over') ch.send('over', this.result);
  }
  disconnect(ch) {
    this.clients.delete(ch);
    if (this.clients.size || this.state === 'over') return;
    this.pause(false);
    this.abandonTimer = setTimeout(() => this.endMatch('abandoned'), 30000);
  }

  countdown() {
    clearTimeout(this.timer);
    this.state = 'countdown';
    let n = COUNTDOWN;
    const countdownStep = () => {
      if (this.state !== 'countdown') return;
      this.send('countdown', { n });
      if (n === 1) this.requestDecisions(this.A.k + 1);
      if (n === 0) { this.state = 'running'; this.st.start ||= Date.now(); this.nextTick = performance.now() + this.T; this.schedule(); return; }
      n--; this.timer = setTimeout(countdownStep, n === 0 ? 700 : 1000);
    };
    countdownStep();
  }

  pause(manual) {
    if (this.state !== 'running' && this.state !== 'countdown') return;
    clearTimeout(this.timer);
    this.state = 'paused'; this.manualPause = !!manual;
    this.pend.clear();
    this.send('pause', { manual: !!manual });
  }
  resume() { if (this.state === 'paused') { this.manualPause = false; this.countdown(); } }

  schedule() {
    const espera = Math.max(0, this.nextTick - performance.now());
    this.timer = setTimeout(() => this.tick(), espera);
  }

  humanKey(dir) {
    const h = this.A.bikes.find((b) => b.ctrl === 'human');
    if (!h || !h.alive) return false;
    const ultima = this.keys.length ? this.keys[this.keys.length - 1] : h.dir;
    if (dir === ultima || dir === (ultima + 2) % 4) return false;
    if (this.keys.length >= 2) return false; // 2-command buffer
    this.keys.push(dir);
    return true;
  }
  humanMove(b) {
    if (!this.keys.length) return 'straight';
    const d = this.keys.shift();
    return d === (b.dir + 1) % 4 ? 'turn_right' : d === (b.dir + 3) % 4 ? 'turn_left' : 'straight';
  }

  tick() {
    if (this.state !== 'running') return;
    const target = this.A.k + 1;
    const decididas = this.pend.get(target) || {};
    this.pend.delete(target);
    const moves = {}, jev = [];
    for (const b of this.A.bikes) {
      if (!b.alive) continue;
      if (b.ctrl === 'jev') {
        const d = decididas[b.i];
        this.st.decisions++;
        if (d && d.move) { moves[b.i] = d.move; this.st.inTime++; jev.push({ i: b.i, ...d, inTime: true }); }
        else { moves[b.i] = classicBot(this.A, b.i); jev.push({ i: b.i, move: moves[b.i], inTime: false, fallback: true }); }
      } else if (b.ctrl === 'human') moves[b.i] = this.humanMove(b);
      else moves[b.i] = classicBot(this.A, b.i);
    }
    const deaths = step(this.A, moves);
    for (const b of this.A.bikes) if (b.alive && (b.path[b.path.length - 1][0] !== b.x || b.path[b.path.length - 1][1] !== b.y)) b.path.push([b.x, b.y]);
    if (!this.A.over && this.A.k >= 30 && isolated(this.A)) {
      const e = [bikeSpace(this.A, 0), bikeSpace(this.A, 1)];
      this.A.over = { winner: e[0] > e[1] ? 0 : e[1] > e[0] ? 1 : null, k: this.A.k, isolated: true, spaces: e };
    }
    if (!this.A.over && this.A.k >= MAX_TICKS) this.A.over = { winner: null, k: this.A.k, time: true };

    // adjust the tick to real latency: rises fast when a decision is late, falls slowly when there is slack
    if (jev.some((j) => !j.inTime) && this.A.k - (this.lastAdjustment || 0) >= 2) { this.T = clampT(this.T + 25); this.lastAdjustment = this.A.k; }
    if (this.A.k % 8 === 0 && this.lat.length >= 8) {
      const alvoT = targetTick(this.lat.slice(-40));
      this.T = alvoT > this.T ? alvoT : clampT(this.T - (this.T - alvoT) * 0.2);
    }

    const debugs = this.debugs; this.debugs = [];
    this.send('tick', { k: this.A.k, T: this.T, bikes: this.bikeSummary(), deaths, jev, stats: this.stats(), notice: this.notice, ...(debugs.length ? { _jev: debugs } : {}) });
    this.notice = null;
    if (this.A.over) return this.finalize();
    this.requestDecisions(this.A.k + 1);
    this.nextTick += this.T;
    if (this.nextTick < performance.now() - this.T) this.nextTick = performance.now(); // do not accumulate delay
    this.schedule();
  }

  requestDecisions(target) {
    const aliveBikes = this.jevBikes.filter((b) => b.alive);
    if (!aliveBikes.length || this.pend.has(target) || this.requesting === target) return;
    if (Date.now() < budgetExhaustedUntil) { this.notice = 'The Jev demo budget is exhausted for today: the Jev bike is on autopilot (heuristic), and that counts as a late decision.'; return; }
    this.requesting = target;
    const double = this.mode === 'jevjev';
    const sensed = new Map(aliveBikes.map((b) => [b.i, sensors(this.A, b.i)]));
    let state, questions;
    if (double) {
      state = { rules: RULES };
      questions = {};
      for (const b of aliveBikes) { state[`bike_${b.color}`] = bikeView(this.A, b.i, sensed.get(b.i)); Object.assign(questions, bikeQuestions(b.color, b.color)); }
    } else {
      const b = aliveBikes[0];
      state = { rules: RULES, ...bikeView(this.A, b.i, sensed.get(b.i)) };
      questions = bikeQuestions(b.color);
    }
    const summarize = (s) => Object.fromEntries(MOVE_IDS.map((id) => { const o = s.options[id]; return [id, o.crashes ? { crashes: true } : { space: o.space, territory: o.territory, opponent: o.opponent_territory, risk: o.head_on_risk }]; }));
    const t0 = performance.now();
    this.st.calls++;
    app.jev({ state, questions }).then((r) => {
      const lat = Math.round(performance.now() - t0);
      this.lat.push(lat); if (this.lat.length > 200) this.lat.shift();
      latGlobal.push(lat); if (latGlobal.length > 80) latGlobal.shift();
      this.st.cost += r.cost || 0;
      if (this.state === 'countdown') this.T = clampT(Math.max(this.T, lat + 130)); // calibrate the deadline before the start
      const inTime = this.A.k < target && (this.state === 'running' || this.state === 'countdown');
      this.debugs.push({ ...r.debug, label: inTime ? `step ${target}` : `step ${target} · late` });
      if (this.debugs.length > 4) this.debugs.shift();
      if (!inTime) return;
      const dec = {};
      for (const b of aliveBikes) {
        const suffix = double ? `_${b.color}` : '';
        const mv = r.answers[`movement${suffix}`], md = r.answers[`mode${suffix}`];
        dec[b.i] = {
          move: MOVE_IDS.includes(mv?.choice) ? mv.choice : null, probs: mv?.probabilities || {}, confidence: mv?.confidence,
          mode: md?.choice || null, modeProbs: md?.probabilities || {}, lat, sensors: summarize(sensed.get(b.i)),
        };
      }
      this.pend.set(target, dec);
    }).catch((e) => {
      this.st.errors++;
      if (e.code === 'budget_exhausted') { budgetExhaustedUntil = Date.now() + 10 * 60 * 1000; this.notice = e.message; }
      else if (e.code === 'gateway_down') this.notice = 'Jev did not respond right now (gateway unavailable): using autopilot until it returns.';
    }).finally(() => { if (this.requesting === target) this.requesting = null; });
  }

  finalize() {
    clearTimeout(this.timer);
    this.state = 'over'; this.st.over = Date.now();
    const f = this.A.over, bikes = this.A.bikes;
    const winnerBike = f.winner == null ? null : bikes[f.winner];
    const loser = winnerBike ? bikes.find((b) => b !== winnerBike) : null;
    const who = (b) => (b.ctrl === 'human' ? 'You' : b.name);
    const ownerOf = (b) => (b.ctrl === 'human' ? 'your' : `${b.name}'s`);
    const CAUSE = { wall: () => 'hit the wall', own_trail: () => 'hit its own trail', trail: (v) => `hit ${ownerOf(v)} trail`, ahead: () => 'crashed head-on' };
    let reason;
    if (f.isolated) reason = `Isolated regions: ${who(bikes[0])} has ${f.spaces[0]} free cells and ${who(bikes[1])} has ${f.spaces[1]}. Most space wins.`;
    else if (f.time) reason = 'Time expired: draw.';
    else if (!winnerBike) reason = 'Both bikes crashed on the same step: draw.';
    else reason = `${who(loser)} ${(CAUSE[loser.cause] || (() => 'crashed'))(winnerBike)}.`;
    const P = scoreboardToday();
    const counted = this.A.k >= 5;
    if (counted) {
      const side = this.mode === 'human' ? (winnerBike ? (winnerBike.ctrl === 'jev' ? 'jev' : 'human') : 'draw')
        : this.mode === 'robot' ? (winnerBike ? (winnerBike.ctrl === 'jev' ? 'jev' : 'robot') : 'draw')
        : (winnerBike ? winnerBike.color : 'draw');
      P[this.mode][side]++;
      P.matches++; P.decisions += this.st.decisions; P.inTime += this.st.inTime; P.cost += this.st.cost;
      saveScoreboard();
    }
    this.result = {
      winner: winnerBike ? { i: winnerBike.i, name: winnerBike.name, color: winnerBike.color, hex: winnerBike.hex, ctrl: winnerBike.ctrl } : null,
      reason, k: this.A.k, duration_ms: (this.st.over - (this.st.start || this.st.over)), stats: this.stats(), scoreboard: publicScoreboard(), counted,
      isolated: !!f.isolated, spaces: f.spaces || null,
    };
    this.send('over', this.result);
    setTimeout(() => { for (const c of this.clients) c.close(); }, 800);
    setTimeout(() => MATCHES.delete(this.id), 60000);
  }

  endMatch(reason) {
    clearTimeout(this.timer); clearTimeout(this.cleanupTimer); clearTimeout(this.abandonTimer);
    if (this.state !== 'over') { this.state = 'over'; this.result = { abandoned: true, reason }; this.send('over', this.result); }
    for (const c of this.clients) c.close();
    MATCHES.delete(this.id);
  }
}

function publicScoreboard() {
  const P = scoreboardToday();
  return { day: P.day, human: P.human, robot: P.robot, jevjev: P.jevjev, matches: P.matches, inTimePct: P.decisions ? P.inTime / P.decisions : null, decisions: P.decisions };
}

function getMatch(id) {
  const p = MATCHES.get(String(id || ''));
  if (!p) throw new HttpError(404, 'This match is already over. Start another one!', 'no_match');
  return p;
}

// ---------------------------------------------------------------- routes
const app = createApp({ name: 'tron', publicDir: new URL('./public/', import.meta.url) });

app.get('/api/info', () => ({ ok: true, W, H, scoreboard: publicScoreboard(), tick: initialTick(), active: [...MATCHES.values()].filter((p) => p.state !== 'over').length }));

app.post('/api/match', ({ body, ip }) => {
  const mode = String(body.mode || '');
  if (!MODES[mode]) throw new HttpError(400, 'Invalid mode. Use "human", "robot" or "jevjev".');
  if (Date.now() < budgetExhaustedUntil) throw new HttpError(429, 'The Jev demo budget is exhausted for today. Come back tomorrow!', 'budget_exhausted');
  const activeByIp = [...MATCHES.values()].filter((p) => p.ip === ip && p.state !== 'over').sort((a, b) => a.createdAt - b.createdAt);
  while (activeByIp.length >= MAX_PER_IP) activeByIp.shift().endMatch('replaced');
  if ([...MATCHES.values()].filter((p) => p.state !== 'over').length >= MAX_ACTIVE) throw new HttpError(429, 'The arena is full right now. Try again in a few seconds!', 'arena_full');
  const p = new Match(mode, ip);
  MATCHES.set(p.id, p);
  return { ok: true, id: p.id, mode, modeName: MODES[mode].name, W, H, T: p.T };
}, { rate: 12 });

app.get('/api/match/:id/sse', ({ params, sse }) => {
  const p = getMatch(params.id);
  const ch = sse();
  p.connectStream(ch);
  ch.onclose = () => p.disconnect(ch);
}, { rate: 40 });

app.post('/api/match/:id/key', ({ params, body }) => {
  const p = getMatch(params.id);
  if (p.mode !== 'human') throw new HttpError(400, 'In this mode you can only watch.');
  const dir = Number(body.dir);
  if (![0, 1, 2, 3].includes(dir)) throw new HttpError(400, 'Invalid direction.');
  const accepted = (p.state === 'running' || p.state === 'countdown') && p.humanKey(dir);
  return { ok: true, accepted, buffer: p.keys.length };
}, { rate: 400 });

app.post('/api/match/:id/pause', ({ params, body }) => {
  const p = getMatch(params.id);
  if (body.pause) p.pause(true); else p.resume();
  return { ok: true, state: p.state };
}, { rate: 60 });

app.post('/api/match/:id/leave', ({ params }) => {
  const p = MATCHES.get(String(params.id || ''));
  if (p) p.endMatch('left');
  return { ok: true };
}, { rate: 60 });

app.start(+(process.env.PORT || 4114));
