// Living City — 48 residents, each with a Jev brain. Every in-game hour (~4 s), all 48 decide what to do
// in a SINGLE call to Jev (48 `choice` questions). The world is shared by all viewers (server loop +
// SSE), pauses when nobody is watching, and has a daily cap on simulated hours (cost control).
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createApp, HttpError } from '../../shared/server/kit.mjs';
import * as S from './sim.mjs';

const DIR = path.dirname(fileURLToPath(import.meta.url));
const DATA_DIR = process.env.DATA_DIR || path.join(DIR, 'data-runtime');
fs.mkdirSync(DATA_DIR, { recursive: true });
const ARQ_MUNDO = path.join(DATA_DIR, 'cidade.json');
const PERFIS = JSON.parse(fs.readFileSync(path.join(DIR, 'data', 'moradores.json'), 'utf8'));

const SEG_POR_HORA = Math.max(2, +(process.env.CIDADE_SEG_POR_HORA || 4));   // 1 game hour every ~4 s
const HORAS_DIA = Math.max(24, +(process.env.CIDADE_HORAS_DIA || 900));      // daily cap on simulated hours (UTC): 900 h = 1 real hour
const EVENTO_INTERVALO_MS = 20000;                                            // 1 event every 20 s in total
const FILA_MAX = 6;
const MAX_CLIENTES = Math.max(10, +(process.env.CIDADE_MAX_CLIENTES || 400));
const MAX_CLIENTES_IP = 8;
const FEED_MAX = 90;

// ---------------------------------------------------------------- world + persistence
let W;
try { W = S.normalizarMundo(JSON.parse(fs.readFileSync(ARQ_MUNDO, 'utf8')), PERFIS); }
catch { W = S.criarMundo(PERFIS); }
W.stats.felicidade ||= [];

let salvando = false, salvarDeNovo = false;
function salvar() {
  if (salvando) { salvarDeNovo = true; return; }
  salvando = true;
  const tmp = ARQ_MUNDO + '.tmp';
  fs.writeFile(tmp, JSON.stringify(W), (err) => {
    if (!err) fs.rename(tmp, ARQ_MUNDO, () => {});
    salvando = false;
    if (salvarDeNovo) { salvarDeNovo = false; salvar(); }
  });
}
function salvarJa() { try { fs.writeFileSync(ARQ_MUNDO, JSON.stringify(W)); } catch {} }

const hojeUTC = () => new Date().toISOString().slice(0, 10);
function statsHoje() { return (W.stats.porData[hojeUTC()] ||= { horas: 0, custo: 0 }); }
function podarDatas() { const ks = Object.keys(W.stats.porData).sort(); while (ks.length > 14) delete W.stats.porData[ks.shift()]; }

// ---------------------------------------------------------------- payloads for the browser
const ATV_IDX = Object.fromEntries(S.ORDEM_ATIVIDADES.map((a, i) => [a, i]));
function linhaMorador(p) {
  const m = W.moradores[p.id];
  return {
    id: p.id, a: m.atv, l: m.lugar, p: m.p == null ? null : Math.round(m.p * 1000) / 1000, h: m.horas,
    n: [m.fome, m.energia, m.social, m.diversao, m.saude], $: m.dinheiro, d: S.despensaDe(p, W), g: m.gripe ? 1 : 0,
    f: Math.round(S.felicidade(m) * 100), alt: m.alt, hist: (m.hist || []).map((a) => ATV_IDX[a]),
  };
}
function probsTodos() {
  const o = {};
  for (const p of PERFIS) { const pr = W.moradores[p.id].probs; if (pr) o[p.id] = pr; }
  return o;
}
function custos() {
  const ult = W.stats.ultimas;
  const media = ult.length ? ult.reduce((a, b) => a + b.custo, 0) / ult.length : null;
  const latMed = ult.length ? [...ult].map((x) => x.ms).sort((a, b) => a - b)[Math.floor(ult.length / 2)] : null;
  const h = statsHoje();
  return {
    media_hora: media, dia_simulado: media == null ? null : media * 24, lat_p50: latMed,
    total: W.stats.custo, horas_total: W.stats.horas, decisoes_total: W.stats.decisoes,
    horas_hoje: h.horas, custo_hoje: h.custo, teto_horas: HORAS_DIA,
  };
}
function relogioCliente() { const r = S.relogio(W.t); return { t: W.t, dia: r.dia, hora: r.hora, diaSemana: r.diaSemana, periodo: r.periodo, label: r.label }; }
function eventosCliente() { return W.eventos.map((e) => S.eventoParaCliente(e, W)); }
function filaCliente() {
  const espera = Math.max(0, EVENTO_INTERVALO_MS - (Date.now() - ultimoEventoEm));
  return { n: fila.length, proximo_em_s: fila.length || espera ? Math.ceil(espera / 1000) : 0, intervalo_s: EVENTO_INTERVALO_MS / 1000 };
}
function snapshot() {
  return {
    perfis: PERFIS.map(({ id, nome, idade, g, prof, emoji, trabalho, turno, dias, tracos, casa, salario }) => ({ id, nome, idade, g, prof, emoji, trabalho, turno, dias, tracos, casa, estudante: trabalho === 'escola' && salario === 0 })),
    atividades: Object.fromEntries(S.ORDEM_ATIVIDADES.map((a) => [a, { emoji: S.ATIVIDADES[a].emoji, label: S.ATIVIDADES[a].label, lugar: S.ATIVIDADES[a].lugar }])),
    ordem_atividades: S.ORDEM_ATIVIDADES,
    lugares: S.LUGARES, ordem_lugares: S.ORDEM_LUGARES,
    relogio: relogioCliente(), clima: S.climaInfo(W), eventos: eventosCliente(), fila: filaCliente(),
    moradores: PERFIS.map(linhaMorador), probs: probsTodos(),
    ocupacao: S.ocupacao(W, PERFIS), felicidade: S.felicidadeMedia(W, PERFIS), felicidade_hist: W.stats.felicidade.slice(-48),
    feed: W.feed.slice(-60), custos: custos(), ultima: ultimaHora, estado, mensagem: mensagemEstado(),
    seg_por_hora: SEG_POR_HORA, espectadores: clientes.size,
  };
}

// ---------------------------------------------------------------- SSE
const clientes = new Set();
function transmitir(evento, dados) { for (const c of clientes) c.ch.send(evento, dados); }

// ---------------------------------------------------------------- city loop
let estado = 'pausado';          // running | paused | cap | budget | error
let timer = null, rodando = false, pausaAte = 0, ultimaHora = null, ultimaChamada = null;
function mensagemEstado() {
  if (estado === 'teto') return `The city has already lived ${HORAS_DIA} hours today — the daily cap that controls the demo cost. Come back tomorrow (the day flips at 9pm Brasília time)!`;
  if (estado === 'orcamento') return 'The Jev demo budget is exhausted for today. The city comes back tomorrow!';
  if (estado === 'erro') return 'Jev did not respond right now. Trying again in a few seconds…';
  return null;
}
function agendar(ms) { clearTimeout(timer); timer = setTimeout(tick, ms); }
function acordar() { if (!timer && !rodando) agendar(600); }
function mudarEstado(novo) {
  if (estado === novo) return;
  estado = novo;
  transmitir('status', { estado, mensagem: mensagemEstado(), custos: custos() });
}

async function tick() {
  timer = null;
  if (!clientes.size) { estado = 'pausado'; return; }                 // nobody watching: pause (zero cost)
  if (statsHoje().horas >= HORAS_DIA) { mudarEstado('teto'); agendar(60000); return; }
  if (pausaAte > Date.now()) { agendar(pausaAte - Date.now()); return; }
  rodando = true;
  const t0 = Date.now();
  processarFila();                                      // pending event enters before the backup copy
  const copia = structuredClone(W);
  try {
    S.avancarRelogio(W, PERFIS);
    const rel = S.relogio(W.t);
    transmitir('pensando', { t: W.t, label: rel.label, n: PERFIS.length });
    const chamada = S.montarChamada(W, PERFIS);
    const r = await app.jev({ state: chamada.state, questions: chamada.questions });
    const res = S.aplicarDecisoes(W, PERFIS, r.answers, chamada.opcoes);

    // contabilidade
    const tokens = +(r.usage?.input_tokens || 0);
    W.stats.horas++; W.stats.custo += r.cost || 0; W.stats.decisoes += PERFIS.length; W.stats.tokens += tokens;
    const h = statsHoje(); h.horas++; h.custo += r.cost || 0; podarDatas();
    W.stats.ultimas.push({ custo: r.cost || 0, ms: r.latency_ms, tokens }); if (W.stats.ultimas.length > 48) W.stats.ultimas.shift();
    const fel = S.felicidadeMedia(W, PERFIS);
    W.stats.felicidade.push(Math.round(fel * 1000) / 1000); if (W.stats.felicidade.length > 96) W.stats.felicidade.shift();
    ultimaHora = { t: W.t, label: rel.label, latency_ms: r.latency_ms, cost: r.cost, tokens, n: PERFIS.length, mudancas: res.mudancas, sem_resposta: res.semResposta };
    ultimaChamada = { t: W.t, hora: `${rel.diaSemana} ${rel.label}`, state: chamada.state, questions: chamada.questions, answers: r.answers, usage: r.usage, latency_ms: r.latency_ms, cost: r.cost };

    W.feed.push(...res.feed); if (W.feed.length > FEED_MAX) W.feed.splice(0, W.feed.length - FEED_MAX);
    transmitir('hora', {
      relogio: relogioCliente(), clima: S.climaInfo(W), eventos: eventosCliente(), fila: filaCliente(),
      moradores: PERFIS.map(linhaMorador), probs: probsTodos(), ocupacao: S.ocupacao(W, PERFIS), felicidade: fel,
      feed: res.feed, ultima: ultimaHora, custos: custos(), espectadores: clientes.size,
      _jev: debugResumido(r, chamada, rel),
    });
    if (estado !== 'rodando') mudarEstado('rodando');
    salvar();
  } catch (e) {
    W = copia;                                          // the hour did not happen: never invent a decision
    const code = e.code || 'erro';
    if (code === 'budget_exhausted') { pausaAte = Date.now() + 10 * 60000; mudarEstado('orcamento'); }
    else { pausaAte = Date.now() + 5000; mudarEstado('erro'); console.error('[city] hourly failure:', e.message); }
  } finally {
    rodando = false;
  }
  if (clientes.size) agendar(Math.max(250, SEG_POR_HORA * 1000 - (Date.now() - t0)));
  else estado = 'pausado';
}

// The page inspector shows the real call; to avoid sending ~40 KB per hour to every viewer,
// SSE carries a sample (6 cards, 3 questions, 8 answers). The full call stays at /api/last-call.
function debugResumido(r, chamada, rel) {
  const ids = PERFIS.map((p) => p.id);
  const pick = (obj, n) => Object.fromEntries(ids.slice(0, n).map((id) => [id, obj[id]]));
  const st = { ...chamada.state, moradores: { ...pick(chamada.state.moradores, 6), '…': `+ ${ids.length - 6} residents (full call at /api/last-call)` } };
  const qs = { ...pick(chamada.questions, 3), '…': `+ ${ids.length - 3} identical questions, one per resident, each with the options possible for them right now` };
  const ans = { ...pick(r.answers, 8), '…': `+ ${ids.length - 8} answers` };
  return {
    request: { model: r.model, state: st, questions: qs }, response: { answers: ans, usage: r.usage },
    latency_ms: r.latency_ms, cost: r.cost, cached: r.cached, n_questions: Object.keys(chamada.questions).length, label: `hour ${rel.label}`,
  };
}

// ---------------------------------------------------------------- God Mode: event queue
const fila = [];
let ultimoEventoEm = 0, seqFila = 0;
function processarFila() {
  if (!fila.length || Date.now() - ultimoEventoEm < EVENTO_INTERVALO_MS) return false;
  const item = fila.shift();
  const { ev, efeitos } = S.criarEvento(W, item.type, item.extra, PERFIS);
  ultimoEventoEm = Date.now();
  const f = { k: 'ev', t: W.t, ev: S.eventoParaCliente(ev, W), efeitos };
  W.feed.push(f); if (W.feed.length > FEED_MAX) W.feed.shift();
  transmitir('evento', { item: f, eventos: eventosCliente(), fila: filaCliente(), clima: S.climaInfo(W), moradores: item.type === 'gripe' ? PERFIS.map(linhaMorador) : undefined });
  salvar();
  return true;
}
setInterval(() => {
  if (rodando) return;
  if (!processarFila() && fila.length) transmitir('fila', filaCliente());
}, 1000).unref();

const EMOJI_TIPO = { festa: '🎉', comida: '🍕', perigo: '⚠️', clima: '🌦️', saude: '💊', esporte: '⚽', compras: '🛍️', animais: '🐾', cultura: '🎭', trabalho: '💼', tecnologia: '💡', outro: '📣' };
const Q_LIVRE = {
  suitable: {
    type: 'noul',
    instructions: 'Can this text be shown to everyone as an event in a public toy city on the internet?',
    criteria: { true: 'Can: harmless, creative, funny or dramatic event without offending anyone', false: 'Cannot: profanity, insult, hate, sexual content, graphic violence, advertising, link or spam' },
  },
  place: {
    type: 'choice', instructions: 'Where in the city does this happen?',
    criteria: { praca: 'In the square', parque: 'In the park', restaurante: 'At the restaurant', cafe: 'At the cafe', bar: 'At the bar', mercado: 'At the market', academia: 'At the gym', hospital: 'At the hospital', escola: 'At the school', escritorio: 'At the office', fabrica: 'At the factory', casa: 'In the houses, in the residential neighborhood', cidade_toda: 'In the whole city, or with no specific place' },
  },
  type: {
    type: 'choice', instructions: 'What kind of event is this?',
    criteria: { festa: 'Party, show, music or celebration', comida: 'Food or drink', perigo: 'Danger, accident, crime or emergency', clima: 'Weather or nature', saude: 'Health or illness', esporte: 'Sports or exercise', compras: 'Shopping, sale or money', animais: 'Animals', cultura: 'Art, culture, circus or show', trabalho: 'Work, school or politics', tecnologia: 'Technology, internet or electricity', outro: 'Other kind' },
  },
  mood: { type: 'score', instructions: 'How should residents feel about this event?', criteria: ['Very bad: fear or sadness', 'Bad: annoyed', 'Indifferent', 'Good: happy', 'Very good: excited'] },
};

const TYPE_IN = { free: 'livre', show: 'show', storm: 'tempestade', discount: 'desconto', flu: 'gripe', day_off: 'folga', holiday: 'feriado' };
const TYPE_OUT = { festa: 'party', comida: 'food', perigo: 'danger', clima: 'weather', saude: 'health', esporte: 'sports', compras: 'shopping', animais: 'animals', cultura: 'culture', trabalho: 'work', tecnologia: 'technology', outro: 'other' };
const PLACE_OUT = { praca: 'square', parque: 'park', restaurante: 'restaurant', cafe: 'cafe', bar: 'bar', mercado: 'market', academia: 'gym', hospital: 'hospital', escola: 'school', escritorio: 'office', fabrica: 'factory', casa: 'home', cidade_toda: 'whole_city' };

function limparTexto(v) {
  return String(v == null ? '' : v).replace(/[\u0000-\u001f\u007f\u200b-\u200f\u2028-\u202e]/g, ' ').replace(/\s+/g, ' ').trim();
}

const app = createApp({ name: 'cidade', publicDir: new URL('./public/', import.meta.url), maxBody: 20_000 });

app.get('/api/stream', ({ sse, ip }) => {
  if (clientes.size >= MAX_CLIENTES) throw new HttpError(503, 'The city is full of viewers right now. Try again in a moment.', 'lotado');
  let n = 0; for (const c of clientes) if (c.ip === ip) n++;
  if (n >= MAX_CLIENTES_IP) throw new HttpError(429, 'Too many city tabs open at the same time.', 'rate_limited');
  const ch = sse();
  const c = { ch, ip };
  clientes.add(c);
  ch.send('snapshot', snapshot());
  ch.onclose = () => { clientes.delete(c); };
  acordar();
  return undefined;
}, { rate: 40 });

app.get('/api/state', () => ({ ok: true, ...snapshot() }), { rate: 60 });

app.get('/api/last-call', () => {
  if (!ultimaChamada) throw new HttpError(404, 'No simulated hour has happened since the server started. Open the city and wait a few seconds.');
  return { ok: true, ...ultimaChamada };
}, { rate: 20 });

app.post('/api/event', async ({ body, jev }) => {
  const apiType = String(body.type || '');
  const type = TYPE_IN[apiType];
  if (!type) throw new HttpError(400, 'Unknown event.');
  if (fila.length >= FILA_MAX) throw new HttpError(429, 'The event queue is full. Wait a few seconds and try again.', 'queue_full');
  let extra = {}, _jev, classification;
  if (type === 'livre') {
    const text = limparTexto(body.text);
    const letras = [...text].length;
    if (letras < 4) throw new HttpError(400, 'Write an event (at least 4 characters).');
    if (letras > 100 || text.length > 200) throw new HttpError(400, 'A custom event has at most 100 characters.');
    if (/https?:\/\/|www\.|\b[\w-]+\.(com|net|org|br|io|xyz|ly)\b/i.test(text)) throw new HttpError(400, 'Links cannot enter the city. Describe an event!');
    const r = await jev({ state: { city: 'Jev Village, a small town in rural Brazil, a public simulation', proposed_event: text }, questions: Q_LIVRE });
    _jev = r.debug;
    const a = r.answers;
    const ok = a.suitable?.noul ?? 0;
    classification = { suitable: ok, place: PLACE_OUT[a.place?.choice] || a.place?.choice, place_p: a.place?.confidence, type: TYPE_OUT[a.type?.choice] || a.type?.choice, mood: a.mood?.score };
    if (ok < 0.4) return { ok: false, rejected: true, error: 'Jev thought this text does not fit a public city. Try another event!', classification, _jev };
    extra = { text, place: a.place?.choice && a.place.choice !== 'cidade_toda' ? a.place.choice : null, emoji: EMOJI_TIPO[a.type?.choice] || '📣', category: a.type?.choice, mood: a.mood?.score };
  }
  const item = { id: ++seqFila, type, extra, em: Date.now() };
  fila.push(item);
  const applied = !rodando && processarFila() && !fila.includes(item);
  const pos = fila.indexOf(item) + 1;
  const wait = applied ? 0 : Math.ceil((EVENTO_INTERVALO_MS * Math.max(0, pos - 1) + Math.max(0, EVENTO_INTERVALO_MS - (Date.now() - ultimoEventoEm))) / 1000);
  if (!applied) transmitir('fila', filaCliente());
  return { ok: true, applied, position: applied ? 0 : pos, wait_s: wait, event: { type: apiType, title: type === 'livre' ? extra.text : S.EVENTOS[type].titulo, emoji: type === 'livre' ? extra.emoji : S.EVENTOS[type].emoji }, classification, _jev };
}, { rate: 8 });

for (const sig of ['SIGTERM', 'SIGINT']) process.on(sig, () => { salvarJa(); process.exit(0); });

app.start(+(process.env.PORT || 4104));
