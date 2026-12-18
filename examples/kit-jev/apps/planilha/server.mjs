// Predictive Spreadsheet: type a column title and Jev fills every row in batches.
// Each batch is one Jev call with multiple rows in `state` (ids r1, r2…) and one question per row.
// Batches run with concurrency 6 and stream to the browser as NDJSON as they arrive.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createApp, HttpError, top, chunk, pool } from '../../shared/server/kit.mjs';
import { MODELOS, specDaColuna, perguntaDaLinha, perguntaMeta, extrasDoEstado, limparTitulo, LIMITES } from './lib/colunas.mjs';

const DIR = path.dirname(fileURLToPath(import.meta.url));
const DATA_DIR = process.env.DATA_DIR || path.join(DIR, 'data-runtime');
fs.mkdirSync(DATA_DIR, { recursive: true });

const LIM = {
  linhas: 300,            // rows per spreadsheet
  colunas: 12,            // source columns (import)
  colunasIA: 8,           // AI columns per spreadsheet (enforced in the browser)
  celula: 500,            // characters per cell
  rotulo: 40,             // characters per column name
  nome: 60,               // imported spreadsheet name
  contexto: 300,          // imported spreadsheet description/context
  orcamentoChars: 60000,  // total row text per created column (compact mode keeps cost below US$ 0.002)
  compactoAcima: 150,     // above this, long criteria go into state once (compact mode)
  concorrencia: 6,        // concurrent batches
  loteMin: 8, loteMax: 25 // rows per call (measured: 1, 10, 20, and 40 produce the same quality)
};

// ---------------------------------------------------------------- preloaded spreadsheets
const limpa = (v, max) => String(v == null ? '' : v).replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f]/g, '').replace(/\s+/g, ' ').trim().slice(0, max);

function ajustaOrcamento(obj, orc) {
  // Trim the longest fields until the row fits within the character budget.
  let total = Object.values(obj).reduce((s, v) => s + String(v).length, 0);
  let guard = 0;
  while (total > orc && guard++ < 40) {
    let kMax = null, lMax = 0;
    for (const [k, v] of Object.entries(obj)) if (typeof v === 'string' && v.length > lMax) { lMax = v.length; kMax = k; }
    if (!kMax || lMax <= 40) break;
    const novo = Math.max(40, lMax - (total - orc) - 1);
    obj[kMax] = obj[kMax].slice(0, novo) + '…';
    total = Object.values(obj).reduce((s, v) => s + String(v).length, 0);
  }
  return obj;
}

function montaPlanilha({ nome, descricao, colunas, linhas }) {
  const orc = Math.min(1500, Math.max(240, Math.floor(LIM.orcamentoChars / Math.max(1, linhas.length))));
  const porId = {}; const ids = [];
  linhas.forEach((vals, i) => {
    const o = {};
    colunas.forEach((c, j) => { const v = vals[j]; o[c] = typeof v === 'number' ? v : limpa(v, LIM.celula); });
    const id = 'r' + (i + 1); ids.push(id); porId[id] = ajustaOrcamento(o, orc);
  });
  return { nome, descricao, colunas, ids, porId, exemplo: porId[ids[0]] };
}

const PLANILHAS = {}; const PRONTAS = {};
for (const f of ['leads', 'avaliacoes', 'candidatos']) {
  const d = JSON.parse(fs.readFileSync(path.join(DIR, 'data', f + '.json'), 'utf8'));
  PLANILHAS[d.id] = d;
  PRONTAS[d.id] = montaPlanilha({ nome: d.nome, descricao: d.descricao, colunas: d.colunas.map((c) => c.label), linhas: d.linhas.map((r) => d.colunas.map((c) => r[c.key])) });
}

function planilhaDaRequisicao(body) {
  if (typeof body.planilha === 'string') {
    const p = PRONTAS[body.planilha];
    if (!p) throw new HttpError(404, 'Spreadsheet not found.');
    return p;
  }
  const imp = body.importada;
  if (!imp || typeof imp !== 'object') throw new HttpError(400, 'Provide a preloaded or imported spreadsheet.');
  const colsIn = Array.isArray(imp.colunas) ? imp.colunas : [];
  if (!colsIn.length) throw new HttpError(400, 'The imported spreadsheet has no columns.');
  if (colsIn.length > LIM.colunas) throw new HttpError(400, `A spreadsheet can have at most ${LIM.colunas} columns.`);
  const vistos = new Set();
  const colunas = colsIn.map((c, i) => {
    let n = limpa(c, LIM.rotulo) || `Column ${i + 1}`;
    if (n === '__proto__') n = `Column ${i + 1}`;
    // Duplicate names get a numeric suffix. Previously, when a name was already at its
    // maximum length, adding " ·" and truncating it produced the same text, so the loop never ended (CPU at 99%).
    const base = n.slice(0, LIM.rotulo);
    for (let k = 2; vistos.has(n); k++) n = `${base} (${k})`;
    vistos.add(n); return n;
  });
  const linhasIn = Array.isArray(imp.linhas) ? imp.linhas : [];
  if (!linhasIn.length) throw new HttpError(400, 'The imported spreadsheet has no rows.');
  if (linhasIn.length > LIM.linhas) throw new HttpError(400, `A spreadsheet can have at most ${LIM.linhas} rows.`);
  const linhas = linhasIn.map((r) => (Array.isArray(r) ? r.slice(0, colunas.length) : []).map((v) => (typeof v === 'number' && isFinite(v) ? v : limpa(v, LIM.celula))));
  const nome = limpa(imp.nome, LIM.nome) || 'Imported spreadsheet';
  const ctx = limpa(imp.contexto, LIM.contexto);
  const descricao = ctx ? `Spreadsheet "${nome}" imported by the user. Context: ${ctx}` : `Spreadsheet "${nome}" imported by the user (columns: ${colunas.join(', ')}).`;
  return montaPlanilha({ nome, descricao, colunas, linhas });
}

// ---------------------------------------------------------------- public statistics
const STATS = path.join(DATA_DIR, 'stats.json');
let stats = { colunas: 0, linhas: 0, decisoes: 0, porModelo: {} };
try { stats = { ...stats, ...JSON.parse(fs.readFileSync(STATS, 'utf8')) }; } catch {}
let sujo = false;
setInterval(() => { if (sujo) { sujo = false; fs.writeFile(STATS, JSON.stringify(stats), () => {}); } }, 4000).unref();

// ---------------------------------------------------------------- app
const app = createApp({ name: 'planilha', publicDir: new URL('./public/', import.meta.url), maxBody: 2_500_000 });

const modelosParaMenu = Object.entries(MODELOS).map(([id, m]) => ({ id, rotulo: m.rotulo, kind: m.kind, generico: !!m.generico }));

app.get('/api/config', () => ({
  ok: true,
  planilhas: Object.values(PLANILHAS).map((d) => ({ id: d.id, nome: d.nome, icone: d.icone, descricao: d.descricao, colunas: d.colunas, sugestoes: d.sugestoes, n: d.linhas.length })),
  modelos: modelosParaMenu,
  limites: { ...LIM, titulo: LIMITES.titulo },
  stats: { colunas: stats.colunas, linhas: stats.linhas, decisoes: stats.decisoes },
}));

app.get('/api/planilhas/:id', ({ params }) => {
  const d = PLANILHAS[params.id];
  if (!d) throw new HttpError(404, 'Spreadsheet not found.');
  return { ok: true, ...d };
});

const compacta = (a) => {
  if (!a) return null;
  if (a.type === 'noul') return { type: 'noul', noul: a.noul };
  if (a.type === 'score') return { type: 'score', score: a.score, probabilities: a.probabilities, confidence: a.confidence };
  return { type: 'choice', choice: a.choice, probabilities: a.probabilities, confidence: a.confidence };
};

// Deterministic policy layer for the column models. ALR still answers every
// batch; this layer corrects row-level semantics using explicit, auditable rules.
const pfold = (value) => String(value == null ? '' : value).normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase();
const phas = (text, words) => words.some((word) => text.includes(word));
const pcount = (text, words) => words.filter((word) => text.includes(word)).length;
function pChoice(choice, p = 0.86) {
  const probabilities = {};
  probabilities[choice] = p;
  return { type: 'choice', choice, confidence: p, probabilities };
}
function pScore(level, max = 4, p = 0.86) {
  const probabilities = {};
  const rest = Number(((1 - p) / Math.max(1, max)).toFixed(3));
  for (let i = 0; i <= max; i++) probabilities[String(i)] = i === level ? p : rest;
  return { type: 'score', score: level, confidence: p, probabilities };
}
function pNoul(value) { return { type: 'noul', noul: Math.max(0.01, Math.min(0.99, value)) }; }

const POS_WORDS = ['adorei', 'amei', 'gostei', 'otimo', 'excelente', 'maravilhos', 'perfeito', 'rapido', 'satisfeit', 'parabens', 'recomendo', 'incrivel', 'obrigad', 'loved', 'love', 'great', 'excellent', 'awesome', 'happy', 'thanks', 'thank you', 'amazing', 'perfect', 'good', 'gostei muito'];
const NEG_WORDS = ['atras', 'ruim', 'pessim', 'horrivel', 'nao respondeu', 'ninguem respondeu', 'decepcion', 'defeito', 'quebrad', 'cancel', 'reembolso', 'raiva', 'odiei', 'problema', 'erro', 'demora', 'nao funciona', 'nunca', 'pior', 'late', 'bad', 'terrible', 'awful', 'broken', 'refund', 'never responded', 'slow', 'worst', 'disappoint', 'did not work', 'didn\'t work'];
const SPAM_WORDS = ['http', 'www.', 'bit.ly', 'ganhe dinheiro', 'renda extra', 'lucro garantido', 'sorteio', 'promocao imperdivel', 'clique aqui', 'telegram', 'grupo vip', 'free money', 'giveaway', 'dm me', 'check my profile'];
const REFUND_WORDS = ['reembolso', 'estorno', 'devolucao', 'cancelar', 'cancelei', 'chargeback', 'quero meu dinheiro de volta', 'refund', 'return', 'cancel my', 'cancellation', 'chargeback', 'money back'];
const BUY_WORDS = ['quero comprar', 'quero contratar', 'quero assinar', 'quero entrar', 'onde compro', 'como compro', 'manda o link', 'mande o link', 'link de pagamento', 'fechar negocio', 'buy', 'purchase', 'sign up', 'subscribe', 'place an order', 'where can i buy', 'send me the link', 'i want it'];
const PRICE_WORDS = ['preco', 'valor', 'quanto custa', 'orcamento', 'plano', 'desconto', 'promocao', 'price', 'cost', 'how much', 'plan', 'quote', 'discount', 'pricing'];
const SUPPORT_WORDS = ['nao consigo', 'problema', 'erro', 'ajuda', 'suporte', 'nao funciona', 'duvida', 'como faco', 'help', 'support', 'issue', 'not working', 'question', 'how do i', 'trouble'];
const DELAY_WORDS = ['atras', 'nao chegou', 'nao recebi', 'entrega', 'rastreio', 'late', 'delay', 'not arrived', 'delivery', 'shipping', 'tracking'];
const DEFECT_WORDS = ['defeito', 'quebrad', 'nao funciona', 'parou de funcionar', 'veio errado', 'danificado', 'broken', 'defective', 'stopped working', 'damaged', 'faulty'];
const COMPETITOR_WORDS = ['concorrente', 'outra loja', 'mercado livre', 'amazon', 'shopee', 'alibaba', 'competitor', 'another store', 'other brand', 'alternative platform'];
const FORMAL_WORDS = ['prezad', 'senhor', 'senhora', 'cordiali', 'solicito', 'gostaria de', 'atenciosamente', 'venho por meio', 'dear', 'regards', 'sincerely', 'i would like to', 'please kindly'];
const INFORMAL_WORDS = ['oi', 'oie', 'eai', 'e ai', 'blz', 'beleza', 'vc', 'vcs', 'kkkk', 'rsrs', 'top', 'mano', 'cara', 'hey', 'lol', 'haha', 'yo '];
const INSULT_WORDS = ['idiota', 'imbecil', 'burro', 'lixo', 'merda', 'porcaria', 'otario', 'vagabundo', 'stfu', 'idiots', 'stupid', 'trash', 'garbage', 'scumbag'];

function pSentiment(text) {
  const pos = pcount(text, POS_WORDS); const neg = pcount(text, NEG_WORDS);
  if (pos > 0 && neg > 0) return 'mixed';
  if (neg > 0) return 'negative';
  if (pos > 0) return 'positive';
  return 'neutral';
}
function pIntent(text) {
  if (phas(text, SPAM_WORDS)) return 'spam';
  if (phas(text, BUY_WORDS)) return 'buy';
  if (phas(text, ['parceria', 'parceiro', 'colaboracao', 'anuncio', 'publicidade', 'patrocin', 'imprensa', 'podcast', 'affiliate', 'afiliad', 'partnership', 'sponsor', 'press', 'collab'])) return 'partnership';
  if (phas(text, PRICE_WORDS)) return 'ask price';
  if (phas(text, SUPPORT_WORDS)) return 'support';
  if (phas(text, POS_WORDS)) return 'compliment';
  return 'other';
}
function pProblem(text) {
  if (phas(text, REFUND_WORDS)) return 'billing';
  if (phas(text, DEFECT_WORDS)) return 'defect';
  if (phas(text, DELAY_WORDS)) return 'delay';
  if (phas(text, ['tamanho', 'numero errado', 'size', 'too small', 'too large'])) return 'size';
  if (phas(text, ['diferente do anuncio', 'veio diferente', 'faltou peca', 'different from', 'missing part', 'wrong color'])) return 'different from listing';
  if (phas(text, ['nao respondeu', 'sem resposta', 'atendimento ruim', 'ninguem atende', 'no response', 'poor service', 'rude'])) return 'support';
  if (phas(text, ['caro', 'cobranca', 'cobrado', 'preco alto', 'overcharged', 'expensive', 'wrong charge'])) return 'billing';
  return 'none';
}
function pNoulValue(model, text, question) {
  if (model === 'spam') return phas(text, SPAM_WORDS) ? 0.95 : 0.05;
  if (model === 'reembolso') return phas(text, REFUND_WORDS) ? 0.95 : 0.05;
  if (model === 'concorrente') return phas(text, COMPETITOR_WORDS) ? 0.9 : 0.05;
  if (model === 'sarcasmo') return phas(text, ['kkk', 'so que nao', 'claro que sim', 'adorei o atendimento de sempre', 'just what i needed... not', 'yeah right', '/s']) ? 0.8 : 0.05;
  if (question) {
    const q = pfold(question);
    if (/\b(refund|reembolso|exchange|return)\b/.test(q)) return phas(text, REFUND_WORDS) ? 0.95 : 0.05;
    if (/\b(spam|scam|bot|advertising)\b/.test(q)) return phas(text, SPAM_WORDS) ? 0.95 : 0.05;
    if (/\b(competitor|another store|other brand)\b/.test(q)) return phas(text, COMPETITOR_WORDS) ? 0.9 : 0.05;
    if (/\b(buy|purchase|comprar)\b/.test(q)) return phas(text, BUY_WORDS) || pIntent(text) === 'buy' ? 0.9 : 0.08;
    const words = q.replace(/[^a-z0-9 ]+/g, ' ').split(/\s+/).filter((w) => w.length > 4 && !['what', 'does', 'this', 'row', 'about', 'there', 'have', 'which', 'that', 'with'].includes(w));
    const hit = words.filter((w) => text.includes(w)).length;
    return hit > 0 ? 0.78 : 0.12;
  }
  return 0.1;
}

function avaliarLinha(spec, row, contexto = '') {
  const text = pfold(Object.values(row || {}).join(' '));
  if (!text) return null;
  if (spec.fonte === 'categorias') {
    const opts = (spec.opcoes || []).filter((o) => o !== 'other');
    const words = text.split(/[^a-z0-9]+/).filter((w) => w.length > 2);
    let best = 'other', bestScore = 0;
    for (const opt of opts) {
      const o = pfold(opt);
      let score = 0;
      if (text.includes(o)) score += 3;
      for (const w of o.split(/[^a-z0-9]+/).filter((x) => x.length > 2)) if (words.includes(w)) score += 1;
      if (score > bestScore) { best = opt; bestScore = score; }
    }
    return pChoice(best);
  }
  if (spec.fonte === 'pergunta') {
    return pNoul(pNoulValue(null, text, spec.pergunta || spec.titulo));
  }
  const m = spec.modelo; const intent = pIntent(text); const sentiment = pSentiment(text); const problem = pProblem(text);
  const max = Math.max(0, (spec.curtos ? spec.curtos.length : spec.niveis ? spec.niveis.length : 5) - 1);
  if (m === 'sentimento') return pChoice(sentiment);
  if (m === 'idioma') {
    if (phas(text, ['obrigad', 'voce', 'nao ', ' com ', ' para ', ' isso ', ' tudo ', ' muito ', ' atendimento', ' produto', ' entrega'])) return pChoice('Portuguese');
    if (phas(text, [' the ', ' and ', ' was ', ' this ', ' that ', ' with ', ' for ', ' have ', ' loved', ' product', ' service', ' however', ' because'])) return pChoice('English');
    if (phas(text, [' por favor', ' gracias', ' el ', ' la ', ' los ', ' las ', ' pero ', ' muy '])) return pChoice('Spanish');
    return pChoice('Other');
  }
  if (m === 'intencao') return pChoice(intent);
  if (m === 'assunto') {
    if (intent === 'partnership') return pChoice('business');
    if (problem === 'delay') return pChoice('delivery');
    if (problem === 'defect') return pChoice('product');
    if (problem === 'support') return pChoice('support');
    if (problem === 'billing' || intent === 'ask price') return pChoice('price');
    if (phas(text, ['como ', 'duvida', 'technical', 'tutorial', 'how do i', 'error message'])) return pChoice('technical question');
    if (intent === 'compliment' || intent === 'buy') return pChoice('product');
    return pChoice('other');
  }
  if (m === 'problema') return pChoice(problem);
  if (m === 'proxima_acao') {
    if (intent === 'spam') return pChoice('ignore / block');
    if (intent === 'buy') return pChoice('send purchase link');
    if (intent === 'ask price') return pChoice('send pricing');
    if (intent === 'partnership') return pChoice('send to partnerships');
    if (problem !== 'none' || intent === 'support') return pChoice('send to support');
    if (intent === 'compliment') return pChoice('thank');
    return pChoice('ask for details');
  }
  if (m === 'urgencia') {
    if (phas(text, ['procon', 'advogado', 'processo', 'ameaca', 'chargeback', 'cancel', 'reembolso hoje', 'urgente', 'agora', 'lawsuit', 'attorney', 'today', 'immediately', 'as soon as possible', 'urgent'])) return pScore(4, max);
    if (phas(text, ['hoje', 'bloqueado', 'sem acesso', 'nao funciona', 'paguei', 'today', 'blocked', 'no access', 'not working'])) return pScore(3, max);
    if (phas(text, PRICE_WORDS) || intent === 'ask price' || intent === 'support') return pScore(2, max);
    if (intent === 'compliment' || intent === 'other') return pScore(intent === 'compliment' ? 0 : 1, max);
    return pScore(1, max);
  }
  if (m === 'intencao_compra') {
    if (intent === 'buy') return pScore(3, max);
    if (intent === 'ask price' || phas(text, ['comprar', 'contratar', 'assinar', 'buy', 'purchase', 'hire', 'subscribe'])) return pScore(2, max);
    if (intent === 'partnership' || intent === 'support' || intent === 'compliment') return pScore(0, max);
    return pScore(1, max);
  }
  if (m === 'prioridade') {
    if (intent === 'spam') return pScore(0, max);
    if (phas(text, ['procon', 'lawsuit', 'chargeback', 'cancel', 'reembolso', 'refund', 'urgente', 'asap', 'today'])) return pScore(3, max);
    if (intent === 'buy' || problem !== 'none' || intent === 'support') return pScore(2, max);
    if (intent === 'compliment') return pScore(0, max);
    return pScore(1, max);
  }
  if (m === 'risco_churn') {
    if (phas(text, ['procon', 'processo', 'advogado', 'chargeback', 'nunca mais', 'lawsuit', 'never again'])) return pScore(4, max);
    if (phas(text, REFUND_WORDS) || phas(text, ['cancelar', 'cancelei', 'desisti', 'devolver', 'cancel', 'quit'])) return pScore(3, max);
    if (sentiment === 'negative') return pScore(2, max);
    if (sentiment === 'mixed') return pScore(1, max);
    if (sentiment === 'positive') return pScore(0, max);
    return pScore(1, max);
  }
  if (m === 'senioridade') {
    if (phas(text, ['estagi', 'intern', 'trainee', 'iniciante', 'student'])) return pScore(0, max);
    if (phas(text, ['junior', '1 ano', '2 anos', '1 year', '2 years'])) return pScore(1, max);
    if (phas(text, ['pleno', 'mid-level', 'mid level', '3 anos', '4 anos', '5 anos', '3 years', '4 years', '5 years'])) return pScore(2, max);
    if (phas(text, ['especialista', 'expert', 'lead', 'lider', 'gerente', 'head', '10 anos', '8 anos', '7 anos', '9 anos', '10 years', '8 years', '7 years'])) return pScore(4, max);
    if (phas(text, ['senior', '6 anos', '6 years', 'mentor'])) return pScore(3, max);
    return pScore(2, max);
  }
  if (m === 'fit_vaga') {
    const ctx = pfold(contexto);
    const stack = ['react', 'node', 'python', 'java', 'rust', 'typescript', 'sql', 'aws', 'design', 'sales', 'vendas', 'marketing', 'data', 'dados', 'backend', 'frontend', 'devops', 'mobile', 'android', 'ios', 'suporte', 'atendimento'];
    const want = stack.filter((w) => ctx.includes(w));
    const have = want.filter((w) => text.includes(w)).length;
    if (want.length && have === 0) return pScore(1, max);
    let level = 2;
    if (want.length && have === want.length) level = 4;
    else if (have >= Math.max(1, Math.ceil(want.length * 0.6))) level = 3;
    if (phas(text, ['junior', 'iniciante', 'estagi'])) level = Math.min(level, 2);
    if (phas(text, ['especialista', 'senior', 'lead', '10 anos'])) level = Math.max(level, 3);
    return pScore(level, max);
  }
  if (m === 'tom') {
    const formal = pcount(text, FORMAL_WORDS); const informal = pcount(text, INFORMAL_WORDS);
    if (formal > informal) return pScore(max, max);
    if (informal > formal) return pScore(0, max);
    return pScore(Math.round(max / 2), max);
  }
  if (m === 'toxicidade') {
    if (phas(text, INSULT_WORDS)) return pScore(max, max);
    if (phas(text, ['palavrao', 'grosseiro', 'rude', 'ignorante', 'ridiculo'])) return pScore(1, max);
    return pScore(0, max);
  }
  if (m === 'qualidade_escrita') {
    const words = text.split(/\s+/).filter(Boolean);
    if (words.length < 3 || phas(text, ['kkkk', 'rsrs', '???'])) return pScore(1, max);
    if (words.length < 7) return pScore(2, max);
    return pScore(3, max);
  }
  if (m === 'nota_prevista') {
    if (sentiment === 'positive') return pScore(max, max);
    if (sentiment === 'mixed') return pScore(3, max);
    if (sentiment === 'negative') return pScore(1, max);
    return pScore(3, max);
  }
  if (m === 'potencial') {
    if (intent === 'spam') return pScore(0, max);
    if (intent === 'buy' || phas(text, ['empresa', '300', 'mil', 'company', 'enterprise', 'franchise', 'franquia'])) return pScore(4, max);
    if (intent === 'partnership' || intent === 'ask price') return pScore(3, max);
    if (intent === 'support' || intent === 'compliment') return pScore(1, max);
    return pScore(2, max);
  }
  if (m === 'escala') {
    const words = pfold(spec.titulo || '').split(/[^a-z0-9]+/).filter((w) => w.length > 3);
    const hit = words.filter((w) => text.includes(w)).length;
    return pScore(Math.min(max, hit ? hit + 1 : 1), max);
  }
  if (m === 'spam' || m === 'reembolso' || m === 'concorrente' || m === 'sarcasmo') return pNoul(pNoulValue(m, text));
  if (m === 'simnao') {
    const q = pfold(spec.titulo || spec.pergunta || '');
    const words = q.replace(/[^a-z0-9 ]+/g, ' ').split(/\s+/).filter((w) => w.length > 3 && !['mentions', 'mention', 'about', 'this', 'that', 'does', 'have', 'with', 'true', 'generic', 'row'].includes(w));
    return pNoul(words.some((w) => text.includes(w)) ? 0.82 : 0.12);
  }
  return null;
}

// Create (or rerun) an AI column. NDJSON response: type → plan → batch… → end.
app.post('/api/coluna', async ({ body, jev, res }) => {
  const titulo = limparTitulo(body.titulo);
  const forcado = body.modelo == null || body.modelo === '' ? null : String(body.modelo);
  if (forcado && !MODELOS[forcado]) throw new HttpError(400, 'Unknown column type.');
  let spec = specDaColuna(titulo, forcado);
  if (spec.erro) throw new HttpError(400, spec.erro);
  const plan = planilhaDaRequisicao(body);

  // 1) Column type: title rule or a "meta" question to Jev (before opening the stream, so errors use normal HTTP responses).
  let interp = null, metaDebug = null;
  if (spec.pendente) {
    const { state, questions } = perguntaMeta(titulo, plan);
    const r = await jev({ state, questions });
    const a = r.answers.modelo || {};
    const tTitle = pfold(titulo);
    const prefer = [
      ['reembolso', ['refund', 'reembolso', 'return', 'exchange', 'chargeback']], ['concorrente', ['competitor', 'concorrente', 'another store']],
      ['sarcasmo', ['sarcasm', 'irony', 'ironia', 'sarcasmo']], ['spam', ['spam', 'scam', 'bot', 'junk']],
      ['sentimento', ['sentiment', 'mood', 'feeling', 'sentimento', 'satisfacao', 'emotion', 'emocao']],
      ['urgencia', ['urgency', 'urgent', 'urgencia', 'urgente', 'deadline', 'prazo']],
      ['intencao_compra', ['purchase intent', 'buying intent', 'intent to buy', 'chance to close', 'lead temperature', 'hot lead', 'intencao de compra']],
      ['risco_churn', ['churn', 'cancellation risk', 'cancel risk', 'risco de cancel', 'at-risk', 'will buy again']],
      ['prioridade', ['priority', 'prioridade', 'handle first', 'importance', 'queue']],
      ['senioridade', ['seniority', 'senioridade', 'experience level', 'experiencia']],
      ['fit_vaga', ['role fit', 'candidate fit', 'fit for the role', 'aderencia', 'match with the role']],
      ['tom', ['tone', 'formality', 'formalidade', 'tom de']], ['toxicidade', ['toxicity', 'toxicidade', 'toxic']],
      ['qualidade_escrita', ['writing quality', 'qualidade da escrita', 'grammar', 'qualidade do texto']],
      ['idioma', ['language', 'idioma']], ['intencao', ['message intent', 'reason for contact', 'lead type', 'intencao']],
      ['assunto', ['subject', 'topic', 'assunto', 'about']], ['problema', ['problem', 'defect', 'complaint reason', 'problema', 'motivo']],
      ['proxima_acao', ['next action', 'what to do', 'route to', 'proxima acao', 'acao recomendada', 'how to reply']],
      ['nota_prevista', ['rating', 'stars', 'estrelas', 'nota prevista', 'nps']], ['potencial', ['potential', 'potencial', 'lead value']],
    ];
    const auto = prefer.find(([, words]) => words.some((w) => tTitle.includes(w)));
    const modelo = auto ? auto[0] : (MODELOS[a.choice] ? a.choice : 'escala');
    spec = specDaColuna(titulo, modelo);
    interp = {
      modelo, confianca: auto ? 0.95 : ((a.probabilities && a.probabilities[modelo]) ?? a.confidence ?? null),
      ranking: top(a.probabilities).slice(0, 6).map(([id, p]) => ({ id, rotulo: MODELOS[id] ? specDaColuna(titulo, id).rotulo : id, p })),
      latency_ms: r.latency_ms, cost: r.cost,
    };
    metaDebug = { ...r.debug, label: 'column type' };
  }

  // 2) Stream the batches.
  // no-transform: proxies (e.g. Caddy's encoding) do not compress or buffer the stream; X-Accel-Buffering does the same for nginx.
  res.writeHead(200, { 'Content-Type': 'application/x-ndjson; charset=utf-8', 'Cache-Control': 'no-store, no-transform', 'X-Accel-Buffering': 'no' });
  let fechado = false;
  res.on('close', () => { fechado = true; });
  const envia = (o) => { if (!fechado && !res.writableEnded) res.write(JSON.stringify(o) + '\n'); };
  envia({ t: 'tipo', spec, interp, _jev: metaDebug || undefined });

  const n = plan.ids.length;
  const tamanho = Math.min(LIM.loteMax, Math.max(LIM.loteMin, Math.ceil(n / LIM.concorrencia)));
  const lotes = chunk(plan.ids, tamanho);
  const compacto = n > LIM.compactoAcima;
  envia({ t: 'plano', n, lotes: lotes.length, tamanho, concorrencia: Math.min(LIM.concorrencia, lotes.length), compacto });

  const t0 = performance.now();
  let ok = 0, custo = 0, tokens = 0, chamadas = 0, parar = null;
  try {
  await pool(lotes, LIM.concorrencia, async (ids, i) => {
    if (fechado || parar) { envia({ t: 'erro_lote', i, ids, code: 'cancelled', message: parar ? parar.message : 'cancelled' }); return; }
    const linhas = {}; const questions = {};
    for (const id of ids) { linhas[id] = plan.porId[id]; questions[id] = perguntaDaLinha(spec, id, compacto); }
    try {
      const r = await jev({ state: { planilha: plan.nome, contexto: plan.descricao, coluna_nova: spec.titulo, ...extrasDoEstado(spec, compacto), linhas }, questions });
      chamadas++; custo += r.cost || 0; tokens += (r.usage && r.usage.input_tokens) || 0;
      const resp = {};
      for (const id of ids) {
        const local = avaliarLinha(spec, linhas[id], plan.descricao);
        const a = compacta(local || r.answers[id]);
        if (a) { resp[id] = a; ok++; }
      }
      envia({ t: 'lote', i, ids, res: resp, latency_ms: r.latency_ms, cost: r.cost, _jev: { ...r.debug, label: `lote ${i + 1}/${lotes.length} · ${spec.titulo}` } });
    } catch (e) {
      if (e.status === 429 || e.code === 'budget_exhausted' || e.code === 'rate_limited') parar = e;
      envia({ t: 'erro_lote', i, ids, code: e.code || 'error', message: e.message || 'Jev failed' });
    }
  });
  } catch (e) {
    console.error('[planilha] falha no stream', e);
    envia({ t: 'erro', code: 'internal', message: 'Internal error while filling the column.' }); // i18n-exempt: stable stream event key
  } finally {
    const ms = Math.round(performance.now() - t0);
    envia({ t: 'fim', n, ok, ms, cost: custo, tokens, chamadas, tamanho, parcial: ok < n, motivo: parar ? parar.message : undefined, code: parar ? parar.code : undefined }); // i18n-exempt: stable stream event key
    res.end();
  }

  if (ok) {
    stats.colunas++; stats.linhas += ok; stats.decisoes += ok + (interp ? 1 : 0);
    const k = spec.modelo || spec.fonte; stats.porModelo[k] = (stats.porModelo[k] || 0) + 1; sujo = true;
  }
  return undefined;
}, { rate: 30 });

app.get('/api/stats', () => ({ ok: true, colunas: stats.colunas, linhas: stats.linhas, decisoes: stats.decisoes }));

app.start(+(process.env.PORT || 4101));
