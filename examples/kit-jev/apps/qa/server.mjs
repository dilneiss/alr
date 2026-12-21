// Adversarial QA — Jev drives a real browser and hunts bugs in a planted store.
// One run at a time (queue with position); spectators watch the current run live over SSE.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createApp, HttpError } from '../../shared/server/kit.mjs';
import { registrarIntencoes } from '../../shared/server/intencoes.mjs';
import { montarLoja } from './loja.mjs';
import { QaRun, carregarBugs, VALORES, ESTRATEGIAS } from './agent.mjs';

const DIR = path.dirname(fileURLToPath(import.meta.url));
const PORT = +(process.env.PORT || 4108);
const BASE = process.env.SELF_URL || `http://127.0.0.1:${PORT}`;
const MAX_STEPS = +(process.env.QA_MAX_STEPS || 70);
const MAX_MS = +(process.env.QA_MAX_MS || 120000);

const app = createApp({ name: 'qa', publicDir: new URL('./public/', import.meta.url) });
registrarIntencoes(app); // “Intentions on any site” layer (/_jev/intencoes.js script in the panel and in the Buggy Store)
const BUGS = carregarBugs(DIR);
montarLoja(app, DIR);

// ---------------- live run state ----------------
const clientes = new Set();          // canais SSE assistindo
let atual = null;                    // run in progress (compact state for replay)
let ultimo = null;                   // last completed report
const fila = [];                     // pending requests
let ultimosRuns = [];                // short score history

// Keeps a compact summary for late viewers (without blowing memory with
// screenshots): current state, found bugs, latest steps with Jev debug, and the last screen.
function broadcast(type, data) {
  if (atual) {
    if (type === 'passo') { atual.passos.push(data); if (atual.passos.length > 40) atual.passos.shift(); atual.placar = data.placar; }
    else if (type === 'bug') atual.bugs.push(data);
    else if (type === 'tela') atual.ultimaTela = data;
    else if (type === 'inicio') atual.inicio = data;
  }
  for (const ch of clientes) ch.send(type, data);
}

function snapshotParaNovoCliente(ch) {
  ch.send('estado', { rodando: !!atual && !atual.terminado, fila: fila.length, bugsTotais: BUGS.length, maxSteps: MAX_STEPS, maxMs: MAX_MS });
  if (atual) {
    if (atual.inicio) ch.send('inicio', atual.inicio);
    for (const b of atual.bugs) ch.send('bug', b);
    for (const p of atual.passos.slice(-30)) ch.send('passo', p);
    if (atual.ultimaTela) ch.send('tela', atual.ultimaTela);
  } else if (ultimo) ch.send('fim', ultimo);
}

async function rodar(forcarFallback = false) {
  if (atual && !atual.terminado) return;
  const id = 'run-' + Date.now().toString(36);
  atual = { id, iniciadoEm: Date.now(), passos: [], bugs: [], ultimaTela: null, inicio: null, placar: null, terminado: false };
  broadcast('estado', { rodando: true, fila: fila.length, bugsTotais: BUGS.length, maxSteps: MAX_STEPS, maxMs: MAX_MS });

  const run = new QaRun({
    dir: DIR, base: BASE, bugs: BUGS, maxSteps: MAX_STEPS, maxMs: MAX_MS, forcarFallback,
    jev: (o) => app.jev({ ...o }),        // server loop: does not count toward the per-IP limit
    onEvent: (type, data) => broadcast(type, data),
  });
  let rel;
  try { rel = await run.run(); }
  catch (e) {
    // failed before the loop (e.g., Chromium did not open): the agent never emits 'fim', so the server emits it,
    // otherwise the viewer's button stays on "Testing…" until the page is reloaded
    broadcast('erro_execucao', { msg: String(e.message).slice(0, 200) });
    rel = run.relatorio(Date.now() - atual.iniciadoEm);
    broadcast('fim', rel);
  }

  atual.terminado = true; atual.relatorio = rel; ultimo = rel;
  ultimosRuns.unshift({ at: new Date().toISOString(), placar: rel.placar, ms: rel.duracao_ms, custo: rel.custo }); ultimosRuns = ultimosRuns.slice(0, 8);
  broadcast('estado', { rodando: false, fila: fila.length, bugsTotais: BUGS.length });
  atual = null;

  if (fila.length) { const next = fila.shift(); setTimeout(() => rodar(next.forcarFallback), 400); }
}

// ---------------- panel routes ----------------
app.get('/api/info', () => ({
  ok: true, bugsTotais: BUGS.length, maxSteps: MAX_STEPS, maxMs: MAX_MS,
  vocabulario: { valores: Object.keys(VALORES), estrategias: Object.keys(ESTRATEGIAS) },
  gabarito: BUGS.map((b) => ({ id: b.id, titulo: b.titulo, curto: b.curto, icone: b.icone, onde: b.onde })),
  ultimosRuns, rodando: !!atual && !atual.terminado, fila: fila.length,
}));

app.post('/api/run', ({ ip, body }) => {
  const forcarFallback = body?.http_fallback === true;
  if (atual && !atual.terminado) {
    // a run is already live: the visitor watches the current one. We queue at most a few
    // following runs (one per IP) to avoid chaining dozens and blowing the budget.
    const ja = fila.findIndex((f) => f.ip === ip);
    if (ja >= 0) return { ok: true, status: 'na_fila', posicao: ja + 1, rodando: true };
    if (fila.length >= 3) return { ok: true, status: 'assistindo', rodando: true };
    fila.push({ ip, at: Date.now(), forcarFallback });
    return { ok: true, status: 'na_fila', posicao: fila.length, rodando: true };
  }
  rodar(forcarFallback);
  return { ok: true, status: 'iniciado' };
}, { rate: 12 });

// live stream (SSE). Spectators join the run in progress.
app.get('/api/stream', ({ sse }) => {
  const ch = sse();
  clientes.add(ch);
  snapshotParaNovoCliente(ch);
  ch.onclose = () => clientes.delete(ch);
});

app.get('/api/latest', () => ({ ok: true, relatorio: ultimo }));

app.start(PORT);
console.log(`[qa] Buggy Store at ${BASE}/alvo/ · panel at ${BASE}/ · ${BUGS.length} planted bugs`);
