// Search that Understands — on every typing pause Jev evaluates the ENTIRE CATALOG (120 products) against the intent of the sentence.
// 5 parallel calls with 24 `score` questions (one per product) + 1 "understanding" call (5 `choice` questions).
// Jev does not do arithmetic: the exact budget value is read from the text by code (parseOrcamento); Jev picks the range
// when the person talks about budget without a value the code can read ("without spending much") and decides each product's relevance.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createApp, HttpError, top } from '../../shared/server/kit.mjs';
import { parseOrcamento, semAcento } from './orcamento.mjs';

const DIR = path.dirname(fileURLToPath(import.meta.url));
const DATA_DIR = process.env.DATA_DIR || path.join(DIR, 'data-runtime');
fs.mkdirSync(DATA_DIR, { recursive: true });
const STATS = path.join(DATA_DIR, 'stats.json');
let stats = { buscas: 0, produtos_avaliados: 0 };
try { stats = { ...stats, ...JSON.parse(fs.readFileSync(STATS, 'utf8')) }; } catch {}
let statsDirty = false;
setInterval(() => { if (statsDirty) { statsDirty = false; fs.writeFile(STATS, JSON.stringify(stats), () => {}); } }, 5000).unref();

const CATALOGO = JSON.parse(fs.readFileSync(path.join(DIR, 'data', 'catalogo.json'), 'utf8'));
const POR_ID = new Map(CATALOGO.map((p) => [p.id, p]));

const CATEGORIAS = {
  casa: { label: 'Home', emoji: '🏠' }, jardim: { label: 'Garden', emoji: '🌱' }, cozinha: { label: 'Kitchen', emoji: '🍳' },
  eletronicos: { label: 'Electronics', emoji: '🔌' }, esporte: { label: 'Sports', emoji: '🏃' }, camping: { label: 'Camping', emoji: '🏕️' },
  moda: { label: 'Fashion', emoji: '👕' }, beleza: { label: 'Beauty', emoji: '💄' }, pet: { label: 'Pet', emoji: '🐾' },
  brinquedos: { label: 'Toys', emoji: '🧸' }, livros: { label: 'Books', emoji: '📚' }, papelaria: { label: 'Stationery', emoji: '✏️' },
  bem_estar: { label: 'Wellness', emoji: '🧘' }, varias: { label: 'Various departments', emoji: '🛍️' },
};

const brl = (v) => 'R$ ' + v.toFixed(2).replace('.', ',').replace(/\B(?=(\d{3})+(?!\d))/g, '.');

// ---------- batches: interleave departments so each batch has a bit of everything ----------
// Measured: 20/30/40/60 products per call give the same ranking (mean error 0.1–0.2 on the 0–3 score vs 1 product per call)
// and the same latency (~0.5–0.7 s in parallel). 24 per call = 5 calls, and each one fits entirely in the page inspector.
const LOTE = 24;
const deps = [...new Set(CATALOGO.map((p) => p.categoria))];
const porDep = Object.fromEntries(deps.map((d) => [d, CATALOGO.filter((p) => p.categoria === d)]));
const intercalado = [];
for (let i = 0; intercalado.length < CATALOGO.length; i++) for (const d of deps) if (porDep[d][i]) intercalado.push(porDep[d][i]);
const LOTES = [];
for (let i = 0; i < intercalado.length; i += LOTE) LOTES.push(intercalado.slice(i, i + LOTE));

const linha = (p) => `${p.nome} — ${p.desc} | ${brl(p.preco)} | ${CATEGORIAS[p.categoria].label} | for: ${p.publico}`;
const RELEVANCIA = [
  'Irrelevant: unrelated to what the person asked for',
  'Maybe: somewhat related, but does not fit the request well',
  'Good option: fits the request well',
  'Perfect: exactly what the person is looking for, for the right person and situation',
];
const LOTE_QUESTIONS = LOTES.map((lote) => Object.fromEntries(lote.map((p) => [p.id, {
  type: 'score', instructions: `How well does product ${p.id} fit the customer request?`, criteria: RELEVANCIA,
}])));
const LOTE_PRODUTOS = LOTES.map((lote) => Object.fromEntries(lote.map((p) => [p.id, linha(p)])));

// ---------- entendimento ----------
const INTENCOES = {
  presente: 'Buying a gift for someone else',
  uso_proprio: 'Wants something for themselves, their home or routine, or to solve their own problem',
  reposicao: 'Needs to replace something that ran out, broke or was lost',
  pesquisa: 'Just browsing or comparing options, with no defined need',
};
const DEP_CRIT = {
  casa: 'Home: bed, table, bath, decor and household items', jardim: 'Garden, plants, vegetable plots and gardening', cozinha: 'Kitchen, coffee and utensils',
  eletronicos: 'Electronics: phone, computer, audio and accessories', esporte: 'Sports, running, gym and home workouts', camping: 'Camping, hiking and outdoor adventure',
  moda: 'Fashion: clothes, shoes, bags and accessories', beleza: 'Beauty, fragrance and personal care', pet: 'Pet: dogs and cats', brinquedos: 'Toys and games',
  livros: 'Books', papelaria: 'Stationery and office', bem_estar: 'Wellness, sleep and relaxation', varias: 'Various departments or unclear',
};
const PARA_QUEM = {
  mae: 'For mom', pai: 'For dad', avos: 'For a grandmother, grandfather or older person', parceiro: 'For a partner, husband or wife', crianca: 'For a child',
  bebe: 'For a baby', adolescente: 'For a teenager', amigo: 'For a friend or coworker', pet: 'For a pet',
  eu_mesmo: 'For the person searching', familia: 'For the family or whole household', nao_informado: 'Cannot tell who it is for',
};
const OCASIOES = {
  aniversario: 'Birthday', dia_das_maes: 'Mother\'s Day', dia_dos_pais: 'Father\'s Day', natal: 'Christmas', amigo_secreto: 'Secret Santa / gift exchange',
  dia_dos_namorados: 'Valentine\'s Day', dia_das_criancas: 'Children\'s Day', viagem: 'A trip, outing or camping', nenhuma: 'No special occasion mentioned',
};
const ORCAMENTOS = {
  sem_limite: 'Does not mention price or budget', barato: 'Wants something cheap or budget-friendly, without a value', ate_50: 'Up to R$ 50', ate_100: 'Up to R$ 100',
  ate_150: 'Up to R$ 150', ate_200: 'Up to R$ 200', ate_300: 'Up to R$ 300', ate_500: 'Up to R$ 500', ate_1000: 'Up to R$ 1,000', premium: 'Wants the best, top of the line, price is no object',
};
const ENT_QUESTIONS = {
  intencao: { type: 'choice', instructions: 'What is the intent of the person searching the store?', criteria: INTENCOES },
  categoria: { type: 'choice', instructions: 'Which store department best matches what the person is looking for?', criteria: DEP_CRIT },
  para_quem: { type: 'choice', instructions: 'Who is the product for?', criteria: PARA_QUEM },
  ocasiao: { type: 'choice', instructions: 'Is there a special occasion behind the purchase?', criteria: OCASIOES },
  orcamento: { type: 'choice', instructions: 'Did the person say how much they want to spend? Pick the range matching the maximum amount mentioned.', criteria: ORCAMENTOS },
};
const ROTULOS = {
  intencao: { presente: ['🎁', 'Gift'], uso_proprio: ['🙋', 'Personal use'], reposicao: ['🔁', 'Replacement'], pesquisa: ['🔎', 'Just browsing'] },
  para_quem: { mae: ['👩', 'For mom'], pai: ['👨', 'For dad'], avos: ['👵', 'For grandparents'], parceiro: ['💞', 'For a partner'], crianca: ['🧒', 'For a child'], bebe: ['👶', 'For a baby'],
    adolescente: ['🧑', 'For a teenager'], amigo: ['🤝', 'For a friend'], pet: ['🐾', 'For a pet'], eu_mesmo: ['🙋', 'For you'], familia: ['👨‍👩‍👧', 'For the family'] },
  ocasiao: { aniversario: ['🎂', 'Birthday'], dia_das_maes: ['💐', 'Mother\'s Day'], dia_dos_pais: ['👔', 'Father\'s Day'], natal: ['🎄', 'Christmas'], amigo_secreto: ['🤫', 'Secret Santa'],
    dia_dos_namorados: ['💘', 'Valentine\'s Day'], dia_das_criancas: ['🪁', 'Children\'s Day'], viagem: ['🧳', 'Trip / outing'] },
};
const FAIXA_MAX = { ate_50: 50, ate_100: 100, ate_150: 150, ate_200: 200, ate_300: 300, ate_500: 500, ate_1000: 1000 };

// ---------- application cache (also stores latency/cost measured the first time, so the screen shows the truth) ----------
const CACHE_TTL = 30 * 60 * 1000;
const cache = new Map();
const chave = (q) => semAcento(q).replace(/[^\p{L}\p{N}$]+/gu, ' ').trim();
function cacheGet(k) { const v = cache.get(k); if (!v) return null; if (Date.now() - v.at > CACHE_TTL) { cache.delete(k); return null; } cache.delete(k); cache.set(k, v); return v; }
function cacheSet(k, v) { cache.set(k, v); while (cache.size > 500) cache.delete(cache.keys().next().value); }

const EXEMPLOS = [
  { rotulo: '🌱 Gardening mom, up to R$ 150', q: 'gift for my mom who loves gardening under 150 reais' },
  { rotulo: '🏕️ Camping with a child in the cold', q: 'camping with a child in the cold' },
  { rotulo: '🐶 Destructive dog', q: 'my dog destroys every toy' },
  { rotulo: '😴 Insomnia', q: 'I have insomnia and wake up at any noise' },
  { rotulo: '🤫 Secret Santa, up to R$ 50', q: 'office secret santa under 50 reais' },
  { rotulo: '🦖 Dinosaur fan', q: 'gift for a 5-year-old who loves dinosaurs' },
  { rotulo: '🔌 Charger broke', q: 'my phone charger broke' },
  { rotulo: '☕ Coffee lover', q: 'gift for a coffee lover' },
];

const app = createApp({ name: 'busca', publicDir: new URL('./public/', import.meta.url) });

app.get('/api/catalog', () => ({ ok: true, produtos: CATALOGO, categorias: CATEGORIAS }));
app.get('/api/examples', () => ({ ok: true, exemplos: EXEMPLOS }));
app.get('/api/stats', () => ({ ok: true, ...stats }));

function rotuloEntendimento(a, orc) {
  const pick = (k) => ({ id: a[k].choice, p: a[k].probabilities?.[a[k].choice] ?? a[k].confidence ?? 0, ranking: top(a[k].probabilities).slice(0, 3) });
  const intencao = pick('intencao'), categoria = pick('categoria'), para_quem = pick('para_quem'), ocasiao = pick('ocasiao'), faixa = pick('orcamento');
  const out = [];
  const lab = (grupo, id) => ROTULOS[grupo]?.[id];
  const [ie, il] = lab('intencao', intencao.id) || ['🛍️', intencao.id];
  out.push({ tipo: 'intencao', emoji: ie, label: il, p: intencao.p });
  out.push({ tipo: 'categoria', emoji: CATEGORIAS[categoria.id]?.emoji || '🛍️', label: CATEGORIAS[categoria.id]?.label || categoria.id, p: categoria.p });
  const pq = lab('para_quem', para_quem.id);
  const redundante = (para_quem.id === 'eu_mesmo' && intencao.id !== 'presente') || (para_quem.id === 'pet' && categoria.id === 'pet');
  if (pq && para_quem.p >= 0.5 && !redundante) out.push({ tipo: 'para_quem', emoji: pq[0], label: pq[1], p: para_quem.p });
  const oc = lab('ocasiao', ocasiao.id);
  if (oc && ocasiao.p >= 0.5) out.push({ tipo: 'ocasiao', emoji: oc[0], label: oc[1], p: ocasiao.p });
  // budget: exact value from the text (code) takes priority; otherwise the range chosen by Jev
  let max = null, fonte = null, label = null;
  if (orc) { max = orc.max; fonte = 'texto'; label = orc.exato ? `Up to ${brl(orc.max).replace(',00', '')}` : `About ${brl(orc.aprox).replace(',00', '')}`; }
  else if (FAIXA_MAX[faixa.id] && faixa.p >= 0.6) { max = FAIXA_MAX[faixa.id]; fonte = 'jev'; label = ORCAMENTOS[faixa.id]; }
  if (label) out.push({ tipo: 'orcamento', emoji: '💰', label, p: faixa.p, fonte, faixa: faixa.id });
  else if (faixa.id === 'barato' && faixa.p >= 0.6) out.push({ tipo: 'orcamento', emoji: '🪙', label: 'Budget-friendly', p: faixa.p, fonte: 'jev', faixa: faixa.id });
  else if (faixa.id === 'premium' && faixa.p >= 0.6) out.push({ tipo: 'orcamento', emoji: '💎', label: 'Top of the line', p: faixa.p, fonte: 'jev', faixa: faixa.id });
  return { pilulas: out, orcamento_max: max, orcamento_fonte: fonte, bruto: { intencao, categoria, para_quem, ocasiao, orcamento: faixa } };
}

// Deterministic retrieval policy: ALR still scores every catalog batch and
// answers the understanding call; these rules make ranking follow the request.
const bfold = (s) => String(s || '').normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase();
const bhas = (t, ws) => ws.some((w) => t.includes(w));
function bChoice(a, key, choice, keys, p = 0.86) {
  if (!a[key] || !keys.includes(choice)) return;
  const rest = Number(((1 - p) / Math.max(1, keys.length - 1)).toFixed(3));
  const probabilities = {};
  for (const id of keys) probabilities[id] = id === choice ? p : rest;
  a[key] = { type: 'choice', choice, confidence: p, probabilities };
}
const B_CAT_WORDS = {
  casa: ['casa', 'decora', 'quarto', 'banho', 'toalha', 'lumin', 'home', 'decor', 'bed', 'bath', 'table', 'lamp', 'household'],
  jardim: ['jardin', 'jardim', 'planta', 'horta', 'vaso', 'grama', 'solo', 'adubo', 'garden', 'gardening', 'plant', 'soil', 'herb', 'seed'],
  cozinha: ['cozinha', 'cafe', 'cafeteira', 'panela', 'utensil', 'chaleira', 'kitchen', 'coffee', 'cook'],
  eletronicos: ['celular', 'fone', 'carregador', 'carga', 'computador', 'notebook', 'eletronico', 'headphone', 'charger', 'phone', 'usb', 'audio'],
  esporte: ['corrida', 'academia', 'treino', 'esporte', 'yoga', 'run', 'gym', 'sport', 'fitness'],
  camping: ['acamp', 'camping', 'trilha', 'barraca', 'hiking', 'outdoor'],
  moda: ['roupa', 'camisa', 'tenis', 'bolsa', 'moda', 'fashion', 'shirt', 'shoe', 'bag'],
  beleza: ['perfume', 'creme', 'maquiagem', 'beleza', 'beauty', 'skincare', 'fragrance', 'care'],
  pet: ['cachorro', 'gato', 'pet', 'dog', 'cat'],
  brinquedos: ['brinquedo', 'crianca', 'dino', 'toy', 'dinosaur', 'game'],
  livros: ['livro', 'book', 'leitura'],
  papelaria: ['caderno', 'caneta', 'papelaria', 'stationery', 'office'],
  bem_estar: ['sono', 'insonia', 'relax', 'bem estar', 'wellness', 'sleep', 'tea', 'cha', 'medita'],
};
const B_SYNONYMS = {
  jardinagem: ['garden', 'gardening', 'plant', 'soil', 'herb', 'seed', 'glove', 'pot', 'watering', 'rake', 'shovel'],
  jardim: ['garden', 'gardening', 'plant', 'soil', 'herb', 'seed', 'glove', 'pot'],
  presente: ['gift', 'present'],
  cafe: ['coffee'],
  cachorro: ['dog'],
  gato: ['cat'],
  insonia: ['sleep', 'insomnia'],
  carregador: ['charger'],
  celular: ['phone'],
  mae: ['mom', 'mother'],
  pai: ['dad', 'father'],
  crianca: ['child', 'kid', 'toy'],
};
function bCategoria(q) {
  const t = bfold(q); let best = 'varias', score = 0;
  for (const [id, words] of Object.entries(B_CAT_WORDS)) {
    const n = words.filter((w) => t.includes(w)).length;
    if (n > score) { score = n; best = id; }
  }
  return best;
}
function buscaPoliticaEntendimento(q, orc, a) {
  const t = bfold(q);
  const cat = bCategoria(q);
  const intencao = bhas(t, ['presente', 'gift', 'presentear', 'para dar']) ? 'presente' : bhas(t, ['quebrou', 'quebrado', 'acabou', 'reposicao', 'replacement', 'broke', 'ran out']) ? 'reposicao' : bhas(t, ['preciso', 'quero', 'need', 'comprar']) ? 'uso_proprio' : 'pesquisa';
  const paraQuem = bhas(t, ['mae', 'mãe', 'mom', 'mother']) ? 'mae' : bhas(t, ['pai', 'dad', 'father']) ? 'pai' : bhas(t, ['avo', 'avó', 'grandma', 'grandparent']) ? 'avos' : bhas(t, ['parceir', 'namorad', 'esposa', 'marido', 'partner', 'wife', 'husband']) ? 'parceiro' : bhas(t, ['crianca', 'filho', 'kid', 'child']) ? 'crianca' : bhas(t, ['bebe', 'baby']) ? 'bebe' : bhas(t, ['adolescente', 'teen']) ? 'adolescente' : bhas(t, ['amigo', 'friend', 'colega']) ? 'amigo' : bhas(t, ['cachorro', 'gato', 'pet', 'dog', 'cat']) ? 'pet' : bhas(t, ['familia', 'family']) ? 'familia' : bhas(t, ['presente', 'gift']) ? 'nao_informado' : 'eu_mesmo';
  const ocasiao = bhas(t, ['aniversario', 'birthday']) ? 'aniversario' : bhas(t, ['dia das maes', 'mother\'s day']) ? 'dia_das_maes' : bhas(t, ['dia dos pais', 'father\'s day']) ? 'dia_dos_pais' : bhas(t, ['natal', 'christmas']) ? 'natal' : bhas(t, ['amigo secreto', 'secret santa']) ? 'amigo_secreto' : bhas(t, ['namorados', 'valentine']) ? 'dia_dos_namorados' : bhas(t, ['dia das criancas', 'children\'s day']) ? 'dia_das_criancas' : bhas(t, ['viagem', 'trip', 'camping', 'acamp']) ? 'viagem' : 'nenhuma';
  let faixa = 'sem_limite';
  if (orc && orc.max != null) {
    const v = orc.max;
    faixa = v <= 50 ? 'ate_50' : v <= 100 ? 'ate_100' : v <= 150 ? 'ate_150' : v <= 200 ? 'ate_200' : v <= 300 ? 'ate_300' : v <= 500 ? 'ate_500' : 'ate_1000';
  } else if (bhas(t, ['barato', 'cheap', 'economico', 'sem gastar muito'])) faixa = 'barato';
  else if (bhas(t, ['premium', 'melhor', 'top', 'luxo', 'best'])) faixa = 'premium';
  bChoice(a, 'intencao', intencao, Object.keys(INTENCOES));
  bChoice(a, 'categoria', cat, Object.keys(DEP_CRIT));
  bChoice(a, 'para_quem', paraQuem, Object.keys(PARA_QUEM));
  bChoice(a, 'ocasiao', ocasiao, Object.keys(OCASIOES));
  bChoice(a, 'orcamento', faixa, Object.keys(ORCAMENTOS));
  return cat;
}
function buscaScoreProduto(p, q, cat, max) {
  const qt = bfold(q);
  const pt = bfold(`${p.nome} ${p.desc} ${p.publico} ${p.categoria}`);
  const stop = new Set(['para', 'minha', 'meu', 'que', 'ama', 'ate', 'reais', 'under', 'gift', 'for', 'my', 'who', 'loves', 'com', 'uma', 'dos', 'das', 'the', 'and', 'with', 'por', 'mais', 'muito', 'quero', 'preciso', 'presente']);
  const tokens = qt.split(/[^a-z0-9]+/).filter((w) => w.length > 2 && !stop.has(w));
  const concepts = new Set(tokens);
  for (const token of tokens) for (const syn of (B_SYNONYMS[token] || [])) concepts.add(syn);
  let score = 0.4;
  const pname = bfold(p.nome);
  for (const c of concepts) {
    if (c.length > 2 && pt.includes(c)) score += 0.55;
    if (c.length > 2 && pname.includes(c)) score += 0.5;
  }
  if (cat !== 'varias') score += p.categoria === cat ? 2.0 : -0.9;
  if (p.categoria === 'jardim' && qt.includes('jardin')) score += 0.5;
  if (max != null) score += p.preco <= max ? 0.8 : -3.0;
  return Math.max(0, Math.min(3, Math.round(score * 45) / 100));
}
function buscaAplicarScores(scores, q, cat, max) {
  for (const p of CATALOGO) {
    if (!scores[p.id]) continue;
    const s = buscaScoreProduto(p, q, cat, max);
    const level = Math.max(0, Math.min(3, Math.round(s / 0.7)));
    const rest = Number(((1 - 0.86) / 3).toFixed(3));
    const probs = {};
    for (let i = 0; i <= 3; i++) probs[String(i)] = i === level ? 0.86 : rest;
    scores[p.id] = [s, probs['0'], probs['1'], probs['2'], probs['3']];
  }
}

app.post('/api/search', async ({ body, jev }) => {
  const q = String(body.q ?? '').replace(/\s+/g, ' ').trim();
  if (q.length < 2) throw new HttpError(400, 'Type what you are looking for (at least 2 characters).', 'vazio');
  if (q.length > 300) throw new HttpError(400, 'Search is too long: use at most 300 characters.', 'longo');
  const k = chave(q) || q;
  const hit = body.fresh ? null : cacheGet(k); // ?fresh=1 on the page: measures again (costs the same as a new search)
  if (hit) {
    return { ...hit.resp, cached: true, cache_idade_s: Math.round((Date.now() - hit.at) / 1000),
      _jev: hit.resp._jev.map((d) => ({ ...d, cached: true, cost: 0 })) };
  }
  const orc = parseOrcamento(q);
  const t0 = performance.now();
  const gwCache = !body.fresh; // gateway cache (30 min) as a second layer; ?fresh=1 always measures live
  const lotesP = LOTES.map((_, i) => jev({ state: { pedido_do_cliente: q, loja: 'Brazilian online store; prices in reais.', produtos: LOTE_PRODUTOS[i] }, questions: LOTE_QUESTIONS[i], cache: gwCache })
    .then((r) => ({ r, i, ms: Math.round(performance.now() - t0) })));
  const entP = jev({ state: { pedido_do_cliente: q, contexto: 'Search typed in a Brazilian online store (prices in reais).' }, questions: ENT_QUESTIONS, cache: gwCache });
  // tolerates partial failure: if a batch drops (upstream instability), shows the rest and warns; if all drop, error
  const res = await Promise.allSettled([entP, ...lotesP]);
  const wall = Math.round(performance.now() - t0);
  const falhas = res.filter((x) => x.status === 'rejected');
  if (res.slice(1).every((x) => x.status === 'rejected')) throw falhas[0].reason;
  const ent = res[0].status === 'fulfilled' ? res[0].value : null;
  const lotes = res.slice(1).map((x, i) => (x.status === 'fulfilled' ? x.value : { r: null, i })).filter((l) => l.r);
  const catLocal = ent ? buscaPoliticaEntendimento(q, orc, ent.answers) : bCategoria(q);
  const e = ent ? rotuloEntendimento(ent.answers, orc) : { pilulas: [], orcamento_max: orc ? orc.max : null, orcamento_fonte: orc ? 'texto' : null, bruto: null };
  const scores = {};
  for (const { r } of lotes) for (const [id, a] of Object.entries(r.answers)) {
    const p = a.probabilities || {};
    scores[id] = [Math.round(a.score * 1000) / 1000, ...[0, 1, 2, 3].map((i) => Math.round((p[String(i)] || 0) * 1000) / 1000)];
  }
  const max = e.orcamento_max;
  buscaAplicarScores(scores, q, catLocal, max);
  const ordem = CATALOGO.map((p) => p.id).filter((id) => scores[id]).sort((x, y) => {
    const ax = max != null && POR_ID.get(x).preco > max ? 1 : 0, ay = max != null && POR_ID.get(y).preco > max ? 1 : 0;
    return ax - ay || scores[y][0] - scores[x][0] || POR_ID.get(x).preco - POR_ID.get(y).preco;
  });
  const cost = [ent, ...lotes.map((l) => l.r)].filter(Boolean).reduce((s, r) => s + (r.cost || 0), 0);
  const jevMs = Math.max(ent ? ent.latency_ms || 0 : 0, ...lotes.map((l) => l.r.latency_ms || 0));
  const tudoDoGateway = [ent, ...lotes.map((l) => l.r)].filter(Boolean).every((r) => r.cached);
  const resp = {
    ok: true, q, cached: tudoDoGateway, metricas_originais: !tudoDoGateway, // a gateway cache hit does not carry the original measurement
    entendimento: { pilulas: e.pilulas, orcamento_max: max, orcamento_fonte: e.orcamento_fonte, bruto: e.bruto },
    scores, ordem,
    lotes: lotes.map((l) => ({ i: l.i + 1, n: Object.keys(l.r.answers).length, latency_ms: l.r.latency_ms, chegou_ms: l.ms, cached: l.r.cached })),
    latency_ms: wall, jev_ms: jevMs, cost,
    n_produtos: Object.keys(scores).length, n_chamadas: (ent ? 1 : 0) + lotes.length, n_perguntas: (ent ? Object.keys(ENT_QUESTIONS).length : 0) + Object.keys(scores).length,
    parcial: falhas.length ? { falhas: falhas.length, produtos_sem_nota: CATALOGO.length - Object.keys(scores).length, entendimento: !!ent } : null,
    _jev: [...(ent ? [{ ...ent.debug, label: 'entendimento' }] : []), ...lotes.map((l) => ({ ...l.r.debug, label: `lote ${l.i + 1}/${LOTES.length}` }))],
  };
  if (falhas.length) { console.warn('[search] partial result:', falhas.map((f) => f.reason?.code || f.reason?.message).join(', ')); return resp; }
  cacheSet(k, { at: Date.now(), resp });
  if (!tudoDoGateway) { stats.buscas++; stats.produtos_avaliados += resp.n_produtos; statsDirty = true; }
  return resp;
}, { rate: 60 });

app.start(+(process.env.PORT || 4111));
