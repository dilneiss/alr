// Escape Room — "Dr. Maestro's Laboratory." A text adventure that understands any command:
// one Jev call per command with four questions (currently valid action, tone, absurdity type, target object).
// The engine (game.mjs) builds the valid-action list and writes all story text; Jev only chooses.
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { createApp, HttpError, top } from '../../shared/server/kit.mjs';
import { novoJogo, montarChamada, executar, publico, registrarTurno, resumoFim, acoesValidas, normaliza, LIMIAR_CONFIANCA, TOM } from './game.mjs';

const DIR = path.dirname(fileURLToPath(import.meta.url));
const DATA_DIR = process.env.DATA_DIR || path.join(DIR, 'data-runtime');
fs.mkdirSync(DATA_DIR, { recursive: true });

// ---------------------------------------------------------------- persistent statistics and leaderboard
const STATS_FILE = path.join(DATA_DIR, 'stats.json');
const RANK_FILE = path.join(DATA_DIR, 'ranking.json');
let stats = { partidas: 0, fugas: 0, comandos: 0 };
try { stats = { ...stats, ...JSON.parse(fs.readFileSync(STATS_FILE, 'utf8')) }; } catch {}
let statsDirty = false;
setInterval(() => { if (statsDirty) { statsDirty = false; fs.writeFile(STATS_FILE, JSON.stringify(stats), () => {}); } }, 3000).unref();

const hoje = () => new Intl.DateTimeFormat('en-CA', { timeZone: 'America/Sao_Paulo' }).format(new Date());
let ranking = { dia: hoje(), lista: [] };
try { const r = JSON.parse(fs.readFileSync(RANK_FILE, 'utf8')); if (r && Array.isArray(r.lista)) ranking = r; } catch {}
function listaHoje() { if (ranking.dia !== hoje()) ranking = { dia: hoje(), lista: [] }; return ranking.lista; }
const rankingPublico = (n = 10) => listaHoje().slice(0, n).map((e, i) => ({ pos: i + 1, apelido: e.apelido, tempo_ms: e.tempo_ms, comandos: e.comandos, dicas: e.dicas, titulo: e.titulo, id: e.id }));

// ---------------------------------------------------------------- sessions (in memory, 2-hour TTL, maximum 5,000)
const SESS = new Map();
const TTL_MS = 2 * 60 * 60 * 1000;
const MAX_SESS = 5000;
const MAX_CMDS = 300;
function criarSessao() {
  const g = novoJogo();
  g.sid = crypto.randomBytes(12).toString('base64url');
  g.visto = Date.now();
  SESS.set(g.sid, g);
  while (SESS.size > MAX_SESS) SESS.delete(SESS.keys().next().value);
  return g;
}
function sessao(sid) {
  sid = String(sid || '').slice(0, 40);
  const g = SESS.get(sid);
  if (!g || Date.now() - g.visto > TTL_MS) {
    if (g) SESS.delete(sid);
    throw new HttpError(404, 'This game has expired. Start a new one!', 'sessao_expirada');
  }
  g.visto = Date.now();
  SESS.delete(sid); SESS.set(sid, g); // LRU
  return g;
}
setInterval(() => { const cut = Date.now() - TTL_MS; for (const [k, g] of SESS) if (g.visto < cut) SESS.delete(k); }, 5 * 60 * 1000).unref();

// Process one command at a time per game (order matters in a text adventure).
function emFila(g, fn) {
  if ((g._pend || 0) >= 3) throw new HttpError(429, 'One command at a time! 🙂', 'rate_limited');
  g._pend = (g._pend || 0) + 1;
  const p = (g._fila || Promise.resolve()).catch(() => {}).then(fn).finally(() => { g._pend--; });
  g._fila = p;
  return p;
}

const limpaTexto = (s) => String(s ?? '').replace(/[\u0000-\u001f\u007f]/g, ' ').replace(/\s+/g, ' ').trim();

// ---------------------------------------------------------------- app
const app = createApp({ name: 'escape', publicDir: new URL('./public/', import.meta.url) });

const EXEMPLOS_INICIAIS = publico(novoJogo()).exemplos;
app.get('/api/info', () => { listaHoje(); return { ok: true, stats, dia: ranking.dia, ranking: rankingPublico(10), exemplos: EXEMPLOS_INICIAIS }; });
app.get('/api/ranking', () => { listaHoje(); return { ok: true, dia: ranking.dia, ranking: rankingPublico(10) }; });

app.post('/api/novo', () => { // i18n-exempt: existing API route
  const g = criarSessao();
  stats.partidas++; statsDirty = true;
  return { ok: true, sid: g.sid, estado: publico(g), turnos: g.turnos };
}, { rate: 20 });

app.post('/api/estado', ({ body }) => {
  const g = sessao(body.sid);
  return { ok: true, sid: g.sid, estado: publico(g), turnos: g.turnos };
}, { rate: 60 });

app.post('/api/comando', async ({ body, jev }) => {
  const texto = limpaTexto(body.texto);
  if (!texto) throw new HttpError(400, 'Enter a command. Try something like "look around" or "pull open the drawer"…');
  if (texto.length > 200) throw new HttpError(400, 'Command too long (200 characters maximum). Keep it brief: Dr. Maestro is on his way back!');
  const g = sessao(body.sid);
  if (g.f.escapou) throw new HttpError(409, 'You already escaped! Start a new game.', 'fim'); // i18n-exempt: existing API error code
  if (g.n.comandos >= MAX_CMDS) throw new HttpError(429, `Limit of ${MAX_CMDS} commands per game reached. Dr. Maestro is back with the bread! Start a new game.`, 'limite_partida');

  return emFila(g, async () => {
    // Check again here: a command queued when the player escaped must not run or count another escape.
    if (g.f.escapou) throw new HttpError(409, 'You already escaped! Start a new game.', 'fim'); // i18n-exempt: existing API error code
    if (g.n.comandos >= MAX_CMDS) throw new HttpError(429, `Limit of ${MAX_CMDS} commands per game reached. Dr. Maestro is back with the bread! Start a new game.`, 'limite_partida');
    const { state, questions, acoes } = montarChamada(g, texto);
    const r = await jev({ state, questions });
    const a = r.answers || {};
    const ids = new Set(acoes.map((x) => x.id));
    const rotulos = Object.fromEntries(acoes.map((x) => [x.id, x.rotulo]));
    const probs = a.acao?.probabilities || {};
    const rank = top(probs).filter(([k]) => ids.has(k));
    const escolha = ids.has(a.acao?.choice) ? a.acao.choice : 'acao_impossivel';
    const conf = typeof a.acao?.confidence === 'number' ? a.acao.confidence : (probs[escolha] ?? 0);
    const tom = a.tom?.choice in TOM ? a.tom.choice : 'neutro'; // i18n-exempt: existing tone enum value
    const tomP = a.tom?.probabilities?.[tom] ?? a.tom?.confidence ?? 0;
    const ctx = { texto, tom, tomP, absurdo: a.absurdo?.choice || 'nada_disso', absurdoP: a.absurdo?.probabilities?.[a.absurdo?.choice] ?? 0, objeto: a.objeto?.choice || 'nenhum' };

    g.n.comandos++; g.tons[tom]++; g.lat.push(r.latency_ms || 0); g.custo += r.cost || 0;
    stats.comandos++; statsDirty = true;

    const raiox = {
      acao: escolha, rotulo: rotulos[escolha], p: probs[escolha] ?? conf, confianca: conf,
      top: rank.slice(0, 5).map(([id, p]) => ({ id, rotulo: rotulos[id], p })),
      tom: { escolha: tom, p: tomP, probs: a.tom?.probabilities || {} },
      absurdo: { escolha: ctx.absurdo, p: ctx.absurdoP },
      objeto: { escolha: ctx.objeto, p: a.objeto?.probabilities?.[ctx.objeto] ?? 0 },
      n_acoes: acoes.length, acoes: acoes.map((x) => x.id),
      latency_ms: r.latency_ms, cost: r.cost, cached: r.cached, duvida: false,
    };

    let res = null;
    if (conf < LIMIAR_CONFIANCA) {
      const cands = rank.filter(([k, p]) => k !== 'acao_impossivel' && p >= 0.08).slice(0, 2);
      if (cands.length) {
        g.n.duvidas++;
        g.duvida = { texto, opcoes: cands.map((c) => c[0]), rotulos, ctx };
        raiox.duvida = true;
        res = { saida: [{ tipo: 'duvida', texto: 'Hmm, I am not sure. Did you mean:' }], alvo: null, efeito: null };
      }
    }
    if (!res) { g.duvida = null; res = executar(g, escolha, ctx); }

    g.hist.push({ comando: texto.slice(0, 80), acao: raiox.duvida ? 'duvida' : escolha });
    if (g.hist.length > 6) g.hist.shift();
    const estado = publico(g);
    const turno = { comando: texto, raiox: { acao: raiox.acao, p: raiox.p, tom: tom, latency_ms: raiox.latency_ms, duvida: raiox.duvida, top: raiox.top.slice(0, 3) }, saida: res.saida, opcoes: estado.duvida };
    registrarTurno(g, turno);
    if (g.f.escapou) { stats.fugas++; statsDirty = true; }

    return {
      ok: true, turno: { ...turno, raiox }, alvo: res.alvo, efeito: res.efeito, estado,
      latency_ms: r.latency_ms, cost: r.cost, n_perguntas: Object.keys(questions).length, _jev: r.debug,
    };
  });
}, { rate: 45 });

// Clicking "Did you mean…" runs the selected option without another Jev call.
app.post('/api/escolher', ({ body }) => {
  const g = sessao(body.sid);
  if (!g.duvida) throw new HttpError(409, 'There is nothing to choose right now.', 'sem_duvida');
  const acao = String(body.acao || '');
  if (acao === 'nenhuma') {
    g.duvida = null;
    const turno = { comando: null, escolha: 'nenhuma', saida: [{ tipo: 'narrador', texto: 'All right. Try phrasing that another way — Jev understands slang, typos, and even emoji.' }] };
    registrarTurno(g, turno);
    return { ok: true, turno, alvo: null, efeito: null, estado: publico(g) };
  }
  if (!g.duvida.opcoes.includes(acao) || !acoesValidas(g).some((a) => a.id === acao)) throw new HttpError(400, 'Invalid option.', 'opcao_invalida');
  const { ctx, rotulos } = g.duvida;
  g.duvida = null;
  const res = executar(g, acao, { ...ctx, clicado: true });
  g.hist.push({ comando: ctx.texto.slice(0, 80), acao });
  if (g.hist.length > 6) g.hist.shift();
  const turno = { comando: null, escolha: acao, rotuloEscolha: rotulos[acao], saida: res.saida };
  registrarTurno(g, turno);
  if (g.f.escapou) { stats.fugas++; statsDirty = true; }
  return { ok: true, turno, alvo: res.alvo, efeito: res.efeito, estado: publico(g) };
}, { rate: 45 });

// Daily leaderboard. Jev checks whether a nickname is inappropriate before it appears publicly.
app.post('/api/ranking', async ({ body, jev }) => {
  const g = sessao(body.sid);
  if (!g.f.escapou) throw new HttpError(409, 'Escape first, then join the leaderboard!', 'nao_terminou');
  if (g.ranqueado) throw new HttpError(409, "You are already on today's leaderboard.", 'ja_ranqueado');
  const ANON = 'Anonymous Escapee';
  let apelido = limpaTexto(body.apelido).replace(/[<>]/g, '').slice(0, 18).trim();
  if (!apelido || /(https?:|www\.|\.com|\.br|@)/.test(normaliza(apelido))) apelido = ANON;
  let debug;
  let moderado = false;
  if (apelido !== ANON) {
    try {
      const r = await jev({
        state: { apelido, contexto: "Nickname entered by a player to appear on a public leaderboard for a Brazilian game." },
        questions: { improprio: { type: 'noul', instructions: 'Does this nickname contain profanity, insults, hate speech, sexual content, personal attacks, or advertising?', criteria: { true: 'Inappropriate for a public leaderboard', false: 'Nickname appropriate for all audiences' } } },
      });
      debug = r.debug;
      if ((r.answers?.improprio?.noul ?? 1) >= 0.6) { apelido = ANON; moderado = true; }
    } catch { apelido = ANON; moderado = true; }
  }
  const fim = resumoFim(g);
  const id = g.sid.slice(0, 8);
  const lista = listaHoje();
  lista.push({ apelido, tempo_ms: fim.tempo_ms, comandos: fim.comandos, dicas: fim.dicas, titulo: fim.titulo, id, at: Date.now() });
  lista.sort((x, y) => x.tempo_ms - y.tempo_ms || x.comandos - y.comandos);
  if (lista.length > 50) lista.length = 50;
  g.ranqueado = true;
  fs.writeFile(RANK_FILE, JSON.stringify(ranking), () => {});
  const pos = lista.findIndex((e) => e.id === id) + 1;
  return { ok: true, apelido, moderado, posicao: pos || null, ranking: rankingPublico(10), voce: id, ...(debug ? { _jev: debug } : {}) };
}, { rate: 10 });

app.start(+(process.env.PORT || 4109));
