// Support Center with Triage — every incoming ticket is triaged by Jev in a single call (9 questions):
// department, priority, frustration, sentiment, 4 risk signals and the best ready reply (macro).
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createApp, HttpError, chunk, pool } from '../../shared/server/kit.mjs';
import {
  QUESTIONS, N_PERGUNTAS, DEPARTAMENTOS, PRIORIDADES, FRUSTRACAO, SENTIMENTO, SINAIS, MACROS, CANAIS, LIMITES, LOTE,
  buildState, interpretar, normalizarTicket, buildStateLote, questionsLote, interpretarLote,
} from './triagem.mjs';

const DIR = path.dirname(fileURLToPath(import.meta.url));
const DATA_DIR = process.env.DATA_DIR || path.join(DIR, 'data-runtime');
fs.mkdirSync(DATA_DIR, { recursive: true });

// ---------- tickets semente ----------
const SEED = JSON.parse(fs.readFileSync(path.join(DIR, 'data', 'tickets.json'), 'utf8'));
const SEED_BY_ID = new Map(SEED.map((t) => [t.id, t]));
// The first tickets in the queue were chosen to show variety right in the first 20 s (7 departments, P1 to P4).
const ABERTURA = ['t01', 't27', 't15', 't44', 't38', 't22', 't52', 't57', 't06', 't45', 't60', 't19', 't03', 't29', 't10', 't37'];
const publico = (t) => ({ id: t.id, nome: t.nome, handle: t.handle, canal: t.canal, assunto: t.assunto, plano: t.plano, cliente_ha: t.cliente_ha, texto: t.texto });
const TICKETS_PUBLICOS = [...ABERTURA.map((id) => SEED_BY_ID.get(id)), ...SEED.filter((t) => !ABERTURA.includes(t.id))].map(publico);

// ---------- global statistics (all visitors) ----------
const STATS = path.join(DATA_DIR, 'stats.json');
let stats = { triados: 0, escritos: 0, porDepartamento: {}, p1: 0 };
try { stats = { ...stats, ...JSON.parse(fs.readFileSync(STATS, 'utf8')) }; } catch {}
let dirty = false;
setInterval(() => { if (dirty) { dirty = false; fs.writeFile(STATS, JSON.stringify(stats), () => {}); } }, 3000).unref();

// ---------- economy: seed tickets run "live" up to a quota per IP; after that they reuse the cached answer ----------
// (tickets typed by the user are always live). Protects the budget if a video goes viral.
const LIVE_PER_IP_HOUR = +(process.env.SEED_LIVE_PER_IP_HOUR || 80);
const LIVE_GLOBAL_HOUR = +(process.env.SEED_LIVE_GLOBAL_HOUR || 3000);
const liveByIp = new Map(); let liveGlobal = { n: 0, at: Date.now() };
function seedAoVivo(ip) {
  const now = Date.now();
  if (now - liveGlobal.at > 3600e3) liveGlobal = { n: 0, at: now };
  let b = liveByIp.get(ip);
  if (!b || now - b.at > 3600e3) { b = { n: 0, at: now }; liveByIp.set(ip, b); }
  if (b.n >= LIVE_PER_IP_HOUR || liveGlobal.n >= LIVE_GLOBAL_HOUR) return false;
  b.n++; liveGlobal.n++;
  return true;
}
// Batch (backlog): up to LOTE_LIVE_PER_IP_HOUR live batches per IP/hour; after that the gateway reuses the cache when the batch is identical.
const LOTE_LIVE_PER_IP_HOUR = +(process.env.LOTE_LIVE_PER_IP_HOUR || 8);
const loteByIp = new Map();
function loteAoVivo(ip) {
  const now = Date.now();
  let b = loteByIp.get(ip);
  if (!b || now - b.at > 3600e3) { b = { n: 0, at: now }; loteByIp.set(ip, b); }
  if (b.n >= LOTE_LIVE_PER_IP_HOUR) return false;
  b.n++;
  return true;
}
setInterval(() => {
  const cut = Date.now() - 3600e3;
  for (const m of [liveByIp, loteByIp]) for (const [k, b] of m) if (b.at < cut) m.delete(k);
}, 600e3).unref();

const PRESETS = [
  { rotulo: '💸 Charged twice + Procon', canal: 'whatsapp', texto: 'I was charged twice, I want my money back today or I will go to Procon' },
  { rotulo: '🔒 Paid but no access', canal: 'whatsapp', texto: 'I paid yesterday and still have no access. My live class is today at 7 p.m.!' },
  { rotulo: '👋 I want to cancel', canal: 'email', assunto: 'Cancellation', texto: 'Hi, I would like to cancel my subscription. I have no time to study this semester.' },
  { rotulo: '🎓 Certificate', canal: 'email', assunto: 'Certificate', texto: 'I finished the course yesterday. How do I issue the certificate? I want to add it to LinkedIn.' },
  { rotulo: '🚀 Upgrade', canal: 'instagram', texto: 'I am loving the course! How do I switch to the annual plan with live classes?' },
  { rotulo: '🇺🇸 In English', canal: 'email', assunto: 'Double charge', texto: 'Hi, I was charged twice for the annual plan. Please refund the extra charge as soon as possible.' },
];
const PLANOS = ['AI Pro Program · annual (R$ 1,497)', 'AI Pro Program · monthly (R$ 147)', 'Sinapse Community · monthly (R$ 67)', 'n8n Automation Course (R$ 397)', 'No purchase (lead)'];
const CLIENTE_HA = ['3 days', '2 months', '1 year', '—'];

const CONFIG = {
  departamentos: Object.fromEntries(Object.entries(DEPARTAMENTOS).map(([k, d]) => [k, { label: d.label, curto: d.curto, icone: d.icone, cor: d.cor }])),
  prioridades: PRIORIDADES.map(({ p, label, sla }) => ({ p, label, sla })),
  frustracao: FRUSTRACAO.map(({ emoji, label }) => ({ emoji, label })),
  sentimento: SENTIMENTO.map(({ label }) => label),
  sinais: Object.fromEntries(Object.entries(SINAIS).map(([k, s]) => [k, { label: s.label, curto: s.curto }])),
  macros: Object.fromEntries(Object.entries(MACROS).map(([k, m]) => [k, { titulo: m.titulo, icone: m.icone }])),
  canais: CANAIS, limites: LIMITES, presets: PRESETS, planos: PLANOS, cliente_ha: CLIENTE_HA,
  n_perguntas: N_PERGUNTAS, minutos_por_ticket: 3, lote: LOTE,
};

const app = createApp({ name: 'suporte', publicDir: new URL('./public/', import.meta.url) });

app.get('/api/config', () => ({ ok: true, ...CONFIG }));
app.get('/api/tickets', () => ({ ok: true, tickets: TICKETS_PUBLICOS }));
app.get('/api/stats', () => ({ ok: true, triados: stats.triados, escritos: stats.escritos, p1: stats.p1, porDepartamento: stats.porDepartamento }));

app.post('/api/triage', async ({ body, jev, ip }) => {
  let t, seed = false;
  if (body && body.id != null) {
    const s = SEED_BY_ID.get(String(body.id));
    if (!s) throw new HttpError(404, 'Ticket not found.');
    t = s; seed = true;
  } else {
    t = normalizarTicket(body && body.ticket);
    if (t.texto.length < LIMITES.textoMin) throw new HttpError(400, 'Write the ticket message (at least a few letters).');
    if (t.texto.length > LIMITES.texto) throw new HttpError(400, `Message is too long (maximum ${LIMITES.texto.toLocaleString('en-US')} characters).`);
  }
  const cache = seed ? !seedAoVivo(ip) : false;
  const r = await jev({ state: buildState(t), questions: QUESTIONS, cache });
  const tri = interpretar(r.answers, t);
  stats.triados++; if (!seed) stats.escritos++;
  stats.porDepartamento[tri.departamento.escolha] = (stats.porDepartamento[tri.departamento.escolha] || 0) + 1;
  if (tri.prioridade.nivel === 3) stats.p1++;
  dirty = true;
  return {
    ok: true, id: seed ? t.id : null, ticket: seed ? null : publico({ ...t, id: null }),
    ...tri,
    latency_ms: r.latency_ms, cost: r.cost, cached: r.cached, tokens: r.usage?.input_tokens || null, n_perguntas: N_PERGUNTAS,
    _jev: r.debug,
  };
}, { rate: 90 });

// Backlog: several seed tickets in one round — groups of 12 tickets x 3 questions = 36 questions per call, calls in parallel.
app.post('/api/triage-batch', async ({ body, jev, ip }) => {
  const ids = [...new Set((Array.isArray(body && body.ids) ? body.ids : []).map(String))].filter((id) => SEED_BY_ID.has(id)).slice(0, LOTE.max);
  if (!ids.length) throw new HttpError(400, 'There are no tickets in the queue to triage in a batch. Click Restart.');
  const grupos = chunk(ids.map((id) => SEED_BY_ID.get(id)), LOTE.porChamada);
  const cache = !loteAoVivo(ip);
  const t0 = performance.now();
  const partes = await pool(grupos, grupos.length, async (g) => ({ g, r: await jev({ state: buildStateLote(g), questions: questionsLote(g), cache }) }));
  const wall_ms = Math.round(performance.now() - t0);
  const resultados = partes.flatMap(({ g, r }) => g.map((t) => interpretarLote(r.answers, t)));
  for (const x of resultados) {
    stats.porDepartamento[x.departamento.escolha] = (stats.porDepartamento[x.departamento.escolha] || 0) + 1;
    if (x.prioridade.nivel === 3) stats.p1++;
  }
  stats.triados += resultados.length; dirty = true;
  const cost = partes.reduce((s, p) => s + (p.r.cost || 0), 0);
  return {
    ok: true, resultados,
    chamadas: partes.length, perguntas: partes.reduce((s, p) => s + p.r.debug.n_questions, 0), perguntas_por_chamada: LOTE.porChamada * LOTE.perguntasPorTicket,
    wall_ms, latency_ms: Math.max(...partes.map((p) => p.r.latency_ms || 0)), cost, cached: partes.every((p) => p.r.cached),
    tokens: partes.reduce((s, p) => s + (p.r.usage?.input_tokens || 0), 0),
    _jev: partes.map((p) => ({ ...p.r.debug, label: 'backlog em lote' })),
  };
}, { rate: 8 });

app.start(+(process.env.PORT || 4106));
