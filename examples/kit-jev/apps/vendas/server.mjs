// Live Sales Copilot — on every customer line (even mid-sentence, during pauses), Jev reads the last
// lines and decides in a ~300 ms call: objection, buying signal, sentiment, stage, next step (battlecard),
// risk of losing the sale and chance to close. The right card appears for the seller before the objection "passes".
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createApp, HttpError } from '../../shared/server/kit.mjs';
import { QUESTIONS, N_PERGUNTAS, OBJECOES, ESTAGIOS, ORDEM_ESTAGIOS, SENTIMENTO, CARDS, LIMITES, PRODUTO, buildState, interpretar, normalizarHistorico, decidirLocal } from './copiloto.mjs';

const DIR = path.dirname(fileURLToPath(import.meta.url));
const DATA_DIR = process.env.DATA_DIR || path.join(DIR, 'data-runtime');
fs.mkdirSync(DATA_DIR, { recursive: true });

const OBJECTION_OUT = {
  nenhuma: 'none',
  preco: 'price',
  tempo_prioridade: 'time_priority',
  confianca_no_resultado: 'trust_in_result',
  precisa_consultar_socio: 'needs_partner',
  ja_usa_concorrente: 'already_uses_competitor',
  nao_entendeu_valor: 'does_not_see_value',
  momento_ruim: 'bad_timing',
};
const STAGE_OUT = {
  abertura: 'opening',
  descoberta: 'discovery',
  apresentacao: 'presentation',
  negociacao: 'negotiation',
  fechamento: 'closing',
};
const CARD_OUT = {
  roi_30_dias: 'roi_30_days',
  parcelamento: 'annual_plan',
  case_parecido: 'similar_case',
  quem_mais_decide: 'who_else_decides',
  piloto_14_dias: 'pilot_14_days',
  tabela_concorrente: 'competitor_table',
  garantia: 'guarantee',
  pergunta_aberta: 'open_question',
  conectar_dor: 'connect_pain',
  resumir_valor: 'summarize_value',
  urgencia_real: 'real_urgency',
  validar_e_ouvir: 'validate_and_listen',
  fechamento_direto: 'direct_close',
  proximo_passo_agenda: 'book_next_step',
};
const SPEAKER_OUT = { vendedor: 'salesperson', cliente: 'customer' }; // i18n-exempt: internal copiloto speaker ids

const mapKeys = (values, mapping) => Object.fromEntries(
  Object.entries(values || {}).map(([key, value]) => [mapping[key] || key, value]),
);

const ROTEIROS = JSON.parse(fs.readFileSync(path.join(DIR, 'data', 'roteiros.json'), 'utf8'));
const SCRIPT_IDS = new Set(ROTEIROS.map((script) => script.id));

function publicScripts() {
  return ROTEIROS.map((script) => ({
    id: script.id,
    emoji: script.emoji,
    short: script.curto,
    hook: script.gancho,
    color: script.cor,
    title: script.titulo,
    summary: script.resumo,
    customer: {
      name: script.cliente.nome, // i18n-exempt: Portuguese fixture key
      role: script.cliente.cargo, // i18n-exempt: Portuguese fixture key
      company: script.cliente.empresa, // i18n-exempt: Portuguese fixture key
    },
    salesperson: script.vendedor,
    turns: script.falas.map((turn) => ({ speaker: SPEAKER_OUT[turn.quem] || turn.quem, line: turn.fala })),
  }));
}

// ---------- global statistics ----------
const STATS = path.join(DATA_DIR, 'stats.json');
let stats = { lines: 0, objections: {}, buying_signals: 0 };
try {
  const parsed = JSON.parse(fs.readFileSync(STATS, 'utf8'));
  stats = { ...stats, ...parsed };
  stats.objections = mapKeys(stats.objections, OBJECTION_OUT);
} catch {}
let dirty = false;
setInterval(() => { if (dirty) { dirty = false; fs.writeFile(STATS, JSON.stringify(stats), () => {}); } }, 3000).unref();

// ---------- economy: scripted lines run live up to a quota per IP/hour; after that the gateway ----------
// reuses the identical cached answer. Microphone and typed lines are always live.
const SIM_LIVE_PER_IP_HOUR = +(process.env.SIM_LIVE_PER_IP_HOUR || 150);
const liveByIp = new Map();
function scriptLive(ip) {
  const now = Date.now();
  let bucket = liveByIp.get(ip);
  if (!bucket || now - bucket.at > 3600e3) { bucket = { n: 0, at: now }; liveByIp.set(ip, bucket); }
  if (bucket.n >= SIM_LIVE_PER_IP_HOUR) return false;
  bucket.n++;
  return true;
}
setInterval(() => { const cutoff = Date.now() - 3600e3; for (const [key, bucket] of liveByIp) if (bucket.at < cutoff) liveByIp.delete(key); }, 600e3).unref();

const CONFIG = {
  product: PRODUTO,
  objections: Object.fromEntries(Object.entries(OBJECOES).map(([key, objection]) => [OBJECTION_OUT[key] || key, { label: objection.label, icon: objection.icone, color: objection.cor }])),
  stages: ORDEM_ESTAGIOS.map((key) => ({ id: STAGE_OUT[key] || key, label: ESTAGIOS[key].label })),
  sentiment: SENTIMENTO.map((sentiment) => sentiment.label),
  cards: Object.fromEntries(Object.entries(CARDS).map(([key, card]) => [CARD_OUT[key] || key, { icon: card.icone, title: card.titulo, phrase: card.frase, tip: card.dica }])),
  scripts: publicScripts(),
  limits: { line: LIMITES.fala, history: LIMITES.historico, min_line: LIMITES.falaMin },
  question_count: N_PERGUNTAS,
};

function formatAnalysis(x) {
  return {
    objection: {
      choice: OBJECTION_OUT[x.objecao.escolha] || x.objecao.escolha,
      label: x.objecao.label,
      icon: x.objecao.icone,
      probability: x.objecao.p,
      detected: x.objecao.detectada,
      probabilities: mapKeys(x.objecao.probabilidades, OBJECTION_OUT),
    },
    buying_signal: x.sinal_compra,
    sentiment: {
      score: x.sentimento.score,
      level: x.sentimento.nivel,
      label: x.sentimento.label,
      probabilities: x.sentimento.probabilidades,
    },
    stage: {
      choice: STAGE_OUT[x.estagio.escolha] || x.estagio.escolha,
      label: x.estagio.label,
      index: x.estagio.idx,
      probability: x.estagio.p,
      probabilities: mapKeys(x.estagio.probabilidades, STAGE_OUT),
    },
    next_step: {
      choice: CARD_OUT[x.proximo_passo.escolha] || x.proximo_passo.escolha,
      icon: x.proximo_passo.icone,
      title: x.proximo_passo.titulo,
      phrase: x.proximo_passo.frase,
      tip: x.proximo_passo.dica,
      confidence: x.proximo_passo.confianca,
      ranking: (x.proximo_passo.ranking || []).map((item) => ({
        id: CARD_OUT[item.id] || item.id,
        title: item.titulo,
        icon: item.icone,
        probability: item.p,
      })),
    },
    risk_of_losing: x.risco_perder,
    chance_to_close: x.chance_fechar,
  };
}

const app = createApp({ name: 'vendas', publicDir: new URL('./public/', import.meta.url) });

app.get('/api/config', () => ({ ok: true, ...CONFIG }));
app.get('/api/stats', () => ({ ok: true, lines: stats.lines, objections: stats.objections, buying_signals: stats.buying_signals }));

app.post('/api/analyze', async ({ body, jev, ip }) => {
  const line = String((body && body.line) || '').replace(/\s+/g, ' ').trim();
  if (line.length < LIMITES.falaMin) throw new HttpError(400, 'Write a customer line (at least a few letters).');
  if (line.length > LIMITES.fala) throw new HttpError(400, `Line is too long (maximum ${LIMITES.fala} characters).`);
  const sourceHistory = Array.isArray(body.history) ? body.history : [];
  const history = normalizarHistorico(sourceHistory.map((turn) => ({
    quem: turn && turn.speaker === 'salesperson' ? 'vendedor' : 'cliente', // i18n-exempt: internal copiloto history schema
    fala: turn && turn.line,
  })));
  const partial = !!body.partial;
  const simulation = SCRIPT_IDS.has(String(body.script || ''));
  const cache = simulation ? !scriptLive(ip) : false;
  const r = await jev({ state: buildState(history, line, partial), questions: QUESTIONS, cache });
  const x = decidirLocal(history, line, partial);
  if (!partial) {
    stats.lines++;
    if (x.objecao.detectada) {
      const choice = OBJECTION_OUT[x.objecao.escolha] || x.objecao.escolha;
      stats.objections[choice] = (stats.objections[choice] || 0) + 1;
    }
    if (x.sinal_compra >= 0.6) stats.buying_signals++;
    dirty = true;
  }
  return {
    ok: true, ...formatAnalysis(x), partial,
    latency_ms: r.latency_ms, cost: r.cost, cached: r.cached, tokens: r.usage?.input_tokens || null,
    question_count: N_PERGUNTAS,
    _jev: r.debug,
  };
}, { rate: 120 });

app.start(+(process.env.PORT || 4110));
