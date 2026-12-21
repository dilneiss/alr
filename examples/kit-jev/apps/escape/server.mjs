// Escape Room — "Dr. Maestro's Laboratory." A text adventure that understands any command:
// one Jev call per command with four questions (currently valid action, tone, absurdity type, target object).
// The engine (game.mjs) builds the valid-action list and writes all story text; Jev only chooses.
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { createApp, HttpError, top } from '../../shared/server/kit.mjs';
import { newGame, buildCall, execute, publicView, recordTurn, gameSummary, validActions, normalize, CONFIDENCE_THRESHOLD, TONE } from './game.mjs';

const DIR = path.dirname(fileURLToPath(import.meta.url));
const DATA_DIR = process.env.DATA_DIR || path.join(DIR, 'data-runtime');
fs.mkdirSync(DATA_DIR, { recursive: true });

// ---------------------------------------------------------------- persistent statistics and leaderboard
const STATS_FILE = path.join(DATA_DIR, 'stats.json');
const RANK_FILE = path.join(DATA_DIR, 'ranking.json');
let stats = { games: 0, escapes: 0, commands: 0 };
try { stats = { ...stats, ...JSON.parse(fs.readFileSync(STATS_FILE, 'utf8')) }; } catch {}
let statsDirty = false;
setInterval(() => { if (statsDirty) { statsDirty = false; fs.writeFile(STATS_FILE, JSON.stringify(stats), () => {}); } }, 3000).unref();

const todayKey = () => new Intl.DateTimeFormat('en-CA', { timeZone: 'America/Sao_Paulo' }).format(new Date());
let ranking = { day: todayKey(), list: [] };
try { const r = JSON.parse(fs.readFileSync(RANK_FILE, 'utf8')); if (r && Array.isArray(r.list)) ranking = r; } catch {}
function todayList() { if (ranking.day !== todayKey()) ranking = { day: todayKey(), list: [] }; return ranking.list; }
const publicRanking = (n = 10) => todayList().slice(0, n).map((e, i) => ({ pos: i + 1, nickname: e.nickname, time_ms: e.time_ms, commands: e.commands, hints: e.hints, title: e.title, id: e.id }));

// ---------------------------------------------------------------- sessions (in memory, 2-hour TTL, maximum 5,000)
const SESS = new Map();
const TTL_MS = 2 * 60 * 60 * 1000;
const MAX_SESS = 5000;
const MAX_CMDS = 300;
function createSession() {
  const g = newGame();
  g.sid = crypto.randomBytes(12).toString('base64url');
  g.lastSeenAt = Date.now();
  SESS.set(g.sid, g);
  while (SESS.size > MAX_SESS) SESS.delete(SESS.keys().next().value);
  return g;
}
function getSession(sid) {
  sid = String(sid || '').slice(0, 40);
  const g = SESS.get(sid);
  if (!g || Date.now() - g.lastSeenAt > TTL_MS) {
    if (g) SESS.delete(sid);
    throw new HttpError(404, 'This game has expired. Start a new one!', 'session_expired');
  }
  g.lastSeenAt = Date.now();
  SESS.delete(sid); SESS.set(sid, g); // LRU
  return g;
}
setInterval(() => { const cut = Date.now() - TTL_MS; for (const [k, g] of SESS) if (g.lastSeenAt < cut) SESS.delete(k); }, 5 * 60 * 1000).unref();

// Process one command at a time per game (order matters in a text adventure).
function enqueue(g, fn) {
  if ((g._pending || 0) >= 3) throw new HttpError(429, 'One command at a time! 🙂', 'rate_limited');
  g._pending = (g._pending || 0) + 1;
  const p = (g._queue || Promise.resolve()).catch(() => {}).then(fn).finally(() => { g._pending--; });
  g._queue = p;
  return p;
}

const cleanText = (s) => String(s ?? '').replace(/[\u0000-\u001f\u007f]/g, ' ').replace(/\s+/g, ' ').trim();

// ---------------------------------------------------------------- app
const app = createApp({ name: 'escape', publicDir: new URL('./public/', import.meta.url) });

const INITIAL_EXAMPLES = publicView(newGame()).examples;
app.get('/api/info', () => { todayList(); return { ok: true, stats, day: ranking.day, ranking: publicRanking(10), examples: INITIAL_EXAMPLES }; });
app.get('/api/ranking', () => { todayList(); return { ok: true, day: ranking.day, ranking: publicRanking(10) }; });

app.post('/api/new', () => {
  const g = createSession();
  stats.games++; statsDirty = true;
  return { ok: true, sid: g.sid, state: publicView(g), turns: g.turns };
}, { rate: 20 });

app.post('/api/state', ({ body }) => {
  const g = getSession(body.sid);
  return { ok: true, sid: g.sid, state: publicView(g), turns: g.turns };
}, { rate: 60 });

app.post('/api/command', async ({ body, jev }) => {
  const text = cleanText(body.text);
  if (!text) throw new HttpError(400, 'Enter a command. Try something like "look around" or "pull open the drawer"…');
  if (text.length > 200) throw new HttpError(400, 'Command too long (200 characters maximum). Keep it brief: Dr. Maestro is on his way back!');
  const g = getSession(body.sid);
  if (g.flags.escaped) throw new HttpError(409, 'You already escaped! Start a new game.', 'finished');
  if (g.stats.commands >= MAX_CMDS) throw new HttpError(429, `Limit of ${MAX_CMDS} commands per game reached. Dr. Maestro is back with the bread! Start a new game.`, 'game_limit');

  return enqueue(g, async () => {
    // Check again here: a command queued when the player escaped must not run or count another escape.
    if (g.flags.escaped) throw new HttpError(409, 'You already escaped! Start a new game.', 'finished');
    if (g.stats.commands >= MAX_CMDS) throw new HttpError(429, `Limit of ${MAX_CMDS} commands per game reached. Dr. Maestro is back with the bread! Start a new game.`, 'game_limit');
    const { state: requestState, questions, actions } = buildCall(g, text);
    const r = await jev({ state: requestState, questions });
    const a = r.answers || {};
    const ids = new Set(actions.map((x) => x.id));
    const labels = Object.fromEntries(actions.map((x) => [x.id, x.label]));
    const probs = a.action?.probabilities || {};
    const rank = top(probs).filter(([k]) => ids.has(k));
    const choice = ids.has(a.action?.choice) ? a.action.choice : 'impossible_action';
    const conf = typeof a.action?.confidence === 'number' ? a.action.confidence : (probs[choice] ?? 0);
    const tone = a.tone?.choice in TONE ? a.tone.choice : 'neutral';
    const toneProbability = a.tone?.probabilities?.[tone] ?? a.tone?.confidence ?? 0;
    const ctx = { text, tone, toneProbability, absurd: a.absurd?.choice || 'not_applicable', absurdProbability: a.absurd?.probabilities?.[a.absurd?.choice] ?? 0, object: a.object?.choice || 'no_object' };

    g.stats.commands++; g.tones[tone]++; g.latencies.push(r.latency_ms || 0); g.cost += r.cost || 0;
    stats.commands++; statsDirty = true;

    const xray = {
      action: choice, label: labels[choice], p: probs[choice] ?? conf, confidence: conf,
      top: rank.slice(0, 5).map(([id, p]) => ({ id, label: labels[id], p })),
      tone: { choice: tone, p: toneProbability, probs: a.tone?.probabilities || {} },
      absurd: { choice: ctx.absurd, p: ctx.absurdProbability },
      object: { choice: ctx.object, p: a.object?.probabilities?.[ctx.object] ?? 0 },
      action_count: actions.length, actions: actions.map((x) => x.id),
      latency_ms: r.latency_ms, cost: r.cost, cached: r.cached, uncertain: false,
    };

    let res = null;
    if (conf < CONFIDENCE_THRESHOLD) {
      const cands = rank.filter(([k, p]) => k !== 'impossible_action' && p >= 0.08).slice(0, 2);
      if (cands.length) {
        g.stats.questions++;
        g.pendingChoice = { text, options: cands.map((c) => c[0]), labels, ctx };
        xray.uncertain = true;
        res = { lines: [{ type: 'question', text: 'Hmm, I am not sure. Did you mean:' }], target: null, effect: null };
      }
    }
    if (!res) { g.pendingChoice = null; res = execute(g, choice, ctx); }

    g.history.push({ command: text.slice(0, 80), action: xray.uncertain ? 'question' : choice });
    if (g.history.length > 6) g.history.shift();
    const view = publicView(g);
    const turn = { command: text, xray: { action: xray.action, p: xray.p, tone, latency_ms: xray.latency_ms, uncertain: xray.uncertain, top: xray.top.slice(0, 3) }, lines: res.lines, options: view.pendingChoice };
    recordTurn(g, turn);
    if (g.flags.escaped) { stats.escapes++; statsDirty = true; }

    return {
      ok: true, turn: { ...turn, xray }, target: res.target, effect: res.effect, state: view,
      latency_ms: r.latency_ms, cost: r.cost, question_count: Object.keys(questions).length, _jev: r.debug,
    };
  });
}, { rate: 45 });

// Clicking "Did you mean…" runs the selected option without another Jev call.
app.post('/api/choose', ({ body }) => {
  const g = getSession(body.sid);
  if (!g.pendingChoice) throw new HttpError(409, 'There is nothing to choose right now.', 'nothing_to_choose');
  const action = String(body.action || '');
  if (action === 'none') {
    g.pendingChoice = null;
    const turn = { command: null, choice: 'none', lines: [{ type: 'narrator', text: 'All right. Try phrasing that another way — Jev understands slang, typos, and even emoji.' }] };
    recordTurn(g, turn);
    return { ok: true, turn, target: null, effect: null, state: publicView(g) };
  }
  if (!g.pendingChoice.options.includes(action) || !validActions(g).some((a) => a.id === action)) throw new HttpError(400, 'Invalid option.', 'invalid_option');
  const { ctx, labels } = g.pendingChoice;
  g.pendingChoice = null;
  const res = execute(g, action, { ...ctx, clicked: true });
  g.history.push({ command: ctx.text.slice(0, 80), action });
  if (g.history.length > 6) g.history.shift();
  const turn = { command: null, choice: action, choiceLabel: labels[action], lines: res.lines };
  recordTurn(g, turn);
  if (g.flags.escaped) { stats.escapes++; statsDirty = true; }
  return { ok: true, turn, target: res.target, effect: res.effect, state: publicView(g) };
}, { rate: 45 });

// Daily leaderboard. Jev checks whether a nickname is inappropriate before it appears publicly.
app.post('/api/ranking', async ({ body, jev }) => {
  const g = getSession(body.sid);
  if (!g.flags.escaped) throw new HttpError(409, 'Escape first, then join the leaderboard!', 'not_finished');
  if (g.ranked) throw new HttpError(409, "You are already on today's leaderboard.", 'already_ranked');
  const ANON = 'Anonymous Escapee';
  let nickname = cleanText(body.nickname).replace(/[<>]/g, '').slice(0, 18).trim();
  if (!nickname || /(https?:|www\.|\.com|\.br|@)/.test(normalize(nickname))) nickname = ANON;
  let debug;
  let moderated = false;
  if (nickname !== ANON) {
    try {
      const r = await jev({
        state: { nickname, context: "Nickname entered by a player to appear on a public leaderboard for a Brazilian game." },
        questions: { inappropriate: { type: 'noul', instructions: 'Does this nickname contain profanity, insults, hate speech, sexual content, personal attacks, or advertising?', criteria: { true: 'Inappropriate for a public leaderboard', false: 'Nickname appropriate for all audiences' } } },
      });
      debug = r.debug;
      if ((r.answers?.inappropriate?.noul ?? 1) >= 0.6) { nickname = ANON; moderated = true; }
    } catch { nickname = ANON; moderated = true; }
  }
  const endedAt = gameSummary(g);
  const id = g.sid.slice(0, 8);
  const list = todayList();
  list.push({ nickname, time_ms: endedAt.time_ms, commands: endedAt.commands, hints: endedAt.hints, title: endedAt.title, id, at: Date.now() });
  list.sort((x, y) => x.time_ms - y.time_ms || x.commands - y.commands);
  if (list.length > 50) list.length = 50;
  g.ranked = true;
  fs.writeFile(RANK_FILE, JSON.stringify(ranking), () => {});
  const pos = list.findIndex((e) => e.id === id) + 1;
  return { ok: true, nickname, moderated, position: pos || null, ranking: publicRanking(10), you: id, ...(debug ? { _jev: debug } : {}) };
}, { rate: 10 });

app.start(+(process.env.PORT || 4109));
