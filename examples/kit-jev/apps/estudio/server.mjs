// Voice Studio — the person talks about the business and 5 pieces (site, visual identity, 3 Instagram carousels, email
// marketing with signature and display ads) come together AT THE SAME TIME, changing as they speak. At every speech pause
// the transcript comes here and we fire 6 PARALLEL calls to Jev (one per group, 89 typed questions in total).
// Each group streams back over SSE as soon as Jev responds, lighting up its panel immediately.
// Extra (button): the text model rewrites the texts from the speech + Jev decisions, in streaming.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createApp, HttpError } from '../../shared/server/kit.mjs';
import { streamLocal, localReady, localInfo } from '../../shared/server/llm.mjs';
import { PERGUNTAS, GRUPOS, TOTAL, POR_GRUPO, META, estado, ROTA, CONTEXTO_ROTA, ALVOS, perguntasComando, estadoComando } from './public/lib/perguntas.mjs';
import crypto from 'node:crypto';
import { montarPrompt, LIMITE_TOKENS } from './public/lib/escritor.mjs';
import { PERGUNTAS_AJUSTE, IDS_AJUSTE, interpretarAjustes, modoDoComando, lerMarca } from './public/lib/ajustes.mjs';
import { PALETAS, SEGMENTOS, PERSONALIDADES, PUBLICOS, OBJETIVOS, CANAIS, PRECO_ROT, MATURIDADE_ROT, ANGULOS, OFERTAS, EMOJIS_ROT } from './public/lib/biblioteca.mjs';

const DIR = path.dirname(fileURLToPath(import.meta.url));
const DATA_DIR = process.env.DATA_DIR || path.join(DIR, 'data-runtime');
fs.mkdirSync(DATA_DIR, { recursive: true });
const EXEMPLOS = JSON.parse(fs.readFileSync(path.join(DIR, 'data', 'exemplos.json'), 'utf8'));
const IDS_EXEMPLO = new Set(EXEMPLOS.map((e) => e.id));

const LIMITES = { textoMin: 3, textoMax: 3000, jevMax: 1500, porSessao: +(process.env.MAX_UPDATES_PER_SESSION || 260) };

// ---------- global statistics (counters only) ----------
const STATS = path.join(DATA_DIR, 'stats.json');
let stats = { atualizacoes: 0, decisoes: 0, textos_ia: 0 };
try { stats = { ...stats, ...JSON.parse(fs.readFileSync(STATS, 'utf8')) }; } catch {}
let sujo = false;
setInterval(() => { if (sujo) { sujo = false; fs.writeFile(STATS, JSON.stringify(stats), () => {}); } }, 3000).unref();

// ---------- economy: simulated speeches (examples) run live up to a quota per IP/hour; after that the gateway ----------
// reuses the identical cached answer. Microphone and typed text are always live.
const SIM_AO_VIVO_POR_HORA = +(process.env.SIM_LIVE_PER_IP_HOUR || 120);
const cotaSim = new Map();
function simAoVivo(ip) {
  const agora = Date.now();
  let b = cotaSim.get(ip);
  if (!b || agora - b.at > 3600e3) { b = { n: 0, at: agora }; cotaSim.set(ip, b); }
  if (b.n >= SIM_AO_VIVO_POR_HORA) return false;
  b.n++;
  return true;
}
setInterval(() => { const corte = Date.now() - 3600e3; for (const [k, b] of cotaSim) if (b.at < corte) cotaSim.delete(k); }, 600e3).unref();

const limpar = (s, max) => String(s == null ? '' : s).replace(/[\u0000-\u0008\u000b-\u001f\u007f]/g, ' ').replace(/\s+/g, ' ').trim().slice(0, max);

// Deterministic understanding policy: ALR still answers every group; these rules
// keep the core business reading faithful to the transcript.
const efold = (s) => String(s || '').normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase();
const ehas = (t, ws) => ws.some((w) => t.includes(w));
function eChoice(a, key, choice, options, p = 0.86) {
  if (!a[key]) return;
  const ids = (options || []).map((x) => x.id || x);
  if (!ids.includes(choice)) return;
  const rest = Number(((1 - p) / Math.max(1, ids.length - 1)).toFixed(3));
  const probabilities = {};
  for (const id of ids) probabilities[id] = id === choice ? p : rest;
  a[key] = { type: 'choice', choice, confidence: p, probabilities };
}
function eScore(a, key, level, labels, p = 0.86) {
  if (!a[key]) return;
  const max = Math.max(0, labels.length - 1);
  const idx = Math.max(0, Math.min(max, level));
  const rest = Number(((1 - p) / Math.max(1, max)).toFixed(3));
  const probabilities = {};
  for (let i = 0; i <= max; i++) probabilities[String(i)] = i === idx ? p : rest;
  a[key] = { type: 'score', score: idx, confidence: p, probabilities };
}
function estudioPolitica(texto, a) {
  const t = efold(texto);
  const segs = [
    ['odontologia', ['odontolog', 'dentista', 'dental', 'implante', 'ortodont', 'clareamento']],
    ['saude', ['clinica', 'fisioterap', 'medic', 'exame', 'fonoaudiolog', 'terapia']],
    ['estetica', ['estetica', 'harmonizacao', 'botox', 'pele', 'sobrolho', 'sobrancelha']],
    ['salao', ['salao', 'cabelo', 'corte', 'coloracao', 'pentead']],
    ['barbearia', ['barbearia', 'barba']],
    ['academia', ['academia', 'crossfit', 'musculacao', 'personal', 'treino']],
    ['nutricao', ['nutricionista', 'nutricao', 'dieta']],
    ['psicologia', ['psicolog', 'terapia', 'ansiedade']],
    ['hamburgueria', ['hamburguer', 'burger', 'lanchonete']],
    ['pizzaria', ['pizzaria', 'pizza']],
    ['restaurante', ['restaurante', 'comida caseira', 'self service', 'almoco', 'jantar']],
    ['cafeteria', ['cafeteria', 'cafe', 'barista', 'coffee']],
    ['confeitaria', ['confeitaria', 'bolo', 'doce', 'doceria', 'brigadeiro']],
    ['saudavel', ['comida saudavel', 'saudavel', 'vegano', 'vegetariano', 'acai']],
    ['bar', ['bar ', 'cervejaria', 'choperia', 'drinks']],
    ['fotografia', ['fotograf', 'ensaio fotografico', 'casamento']],
    ['moda', ['moda', 'roupa', 'boutique', 'loja de roupa', 'vestido']],
    ['pet', ['pet shop', 'pet ', 'veterinari', 'banho e tosa']],
    ['advocacia', ['advocacia', 'advogad', 'escritorio de direito', 'juridico']],
    ['contabilidade', ['contabilidade', 'contador', 'contabil']],
    ['consultoria', ['consultoria', 'consultor', 'b2b']],
    ['marketing', ['marketing', 'agencia', 'trafego', 'publicidade', 'social media']],
    ['tecnologia', ['tecnologia', 'software', 'sistema', 'startup', 'aplicativo', ' ti ', 'dev']],
    ['idiomas', ['idiomas', 'escola de ingles', 'aula de ingles', 'ingles', 'espanhol']],
    ['cursos', ['curso', 'cursos', 'mentoria', 'treinamento', 'escola']],
    ['imobiliaria', ['imobiliaria', 'corretor', 'imovel', 'imoveis']],
    ['arquitetura', ['arquitet', 'projeto de interiores', 'design de interiores']],
    ['reformas', ['reforma', 'construcao', 'pedreiro', 'obra']],
    ['oficina', ['oficina', 'mecanica', 'auto center', 'carro', 'veiculo']],
  ];
  let seg = 'outro';
  let best = 0;
  for (const [id, words] of segs) {
    const score = words.filter((w) => t.includes(w)).length;
    if (score > best) { best = score; seg = id; }
  }
  eChoice(a, 'seg', seg, SEGMENTOS);
  let pers = 'moderna';
  if (ehas(t, ['especialista', 'dentista', 'medic', 'advogad', 'engenheir', 'tecnic', 'premium', 'sofisticad'])) pers = 'especialista';
  else if (ehas(t, ['acolhedor', 'humano', 'cuidado', 'caloroso', 'familiar', 'proxim'])) pers = 'acolhedora';
  else if (ehas(t, ['divertid', 'descontraid', 'engracad', 'alegre'])) pers = 'divertida';
  else if (ehas(t, ['rebelde', 'ousad', 'irreverente'])) pers = 'rebelde';
  else if (ehas(t, ['tradicional', 'historia', 'antig', 'classic'])) pers = 'tradicional';
  else if (ehas(t, ['energetic', 'agitad', 'intens'])) pers = 'energetica';
  else if (ehas(t, ['delicad', 'suave', 'leve', 'minimal'])) pers = 'delicada';
  else if (ehas(t, ['ludic', 'criativ', 'colorid'])) pers = 'ludica';
  else if (ehas(t, ['natural', 'organico', 'artesanal', 'rustic'])) pers = 'natural';
  else if (ehas(t, ['sofisticad', 'elegant', 'luxo', 'refinad'])) pers = 'sofisticada';
  eChoice(a, 'pers', pers, PERSONALIDADES);
  let pub = 'geral';
  if (ehas(t, ['crianc', 'filho', 'kids', 'infantil'])) pub = 'criancas';
  else if (ehas(t, ['jovem', 'universitari', 'adolescent', 'teen'])) pub = 'jovens';
  else if (ehas(t, ['familia'])) pub = 'familias';
  else if (ehas(t, ['casal', 'noiv', 'namorad'])) pub = 'casais';
  else if (ehas(t, ['mulher', 'feminin'])) pub = 'mulheres';
  else if (ehas(t, ['homem', 'masculin'])) pub = 'homens';
  else if (ehas(t, ['empresa', 'negocio', 'b2b', 'corporativ', 'industria'])) pub = 'empresas';
  else if (ehas(t, ['pet', 'cachorro', 'gato', 'tutor', 'veterinari'])) pub = 'tutores';
  else if (ehas(t, ['alto padrao', 'luxo', 'premium', 'classe a'])) pub = 'premium';
  else if (ehas(t, ['50+', 'idoso', 'terceira idade', 'maduro'])) pub = 'maduros';
  eChoice(a, 'pub', pub, PUBLICOS);
  let obj = 'leads';
  if (ehas(t, ['agend', 'consulta', 'marcar horario', 'marcar uma', 'booking'])) obj = 'agendar';
  else if (ehas(t, ['delivery', 'entrega', 'ifood', 'entregador'])) obj = 'delivery';
  else if (ehas(t, ['e-commerce', 'ecommerce', 'loja online', 'vender online', 'online store'])) obj = 'vender_online';
  else if (ehas(t, ['orcamento', 'cotacao', 'proposta'])) obj = 'orcamento';
  else if (ehas(t, ['visita', 'loja fisica', 'endereco', 'ponto fisico'])) obj = 'visitar';
  else if (ehas(t, ['seguidor', 'instagram', 'redes sociais', 'engajamento'])) obj = 'redes';
  eChoice(a, 'obj', obj, OBJETIVOS);
  let canal = 'whatsapp';
  if (ehas(t, ['whatsapp', 'whats'])) canal = 'whatsapp';
  else if (ehas(t, ['instagram', 'insta', 'reels'])) canal = 'instagram';
  else if (ehas(t, ['site', 'loja online', 'ecommerce', 'e-commerce'])) canal = 'site';
  else if (ehas(t, ['ifood', 'delivery app', 'rappi', 'apps'])) canal = 'apps';
  else if (ehas(t, ['telefone', 'ligacao', 'call center'])) canal = 'telefone';
  else if (ehas(t, ['linkedin', 'email', 'e-mail'])) canal = 'linkedin';
  else if (ehas(t, ['presencial', 'loja fisica', 'balcao'])) canal = 'presencial';
  eChoice(a, 'canal', canal, CANAIS);
  let preco = 2;
  if (ehas(t, ['barato', 'baixo custo', 'economico', 'promocao', 'popular', 'acessivel', 'preco baixo'])) preco = 0;
  else if (ehas(t, ['custo beneficio', 'bom preco', 'justo', 'conta'])) preco = 1;
  else if (ehas(t, ['premium', 'alto padrao', 'sofisticad', 'elegant', 'caro'])) preco = 3;
  if (ehas(t, ['luxo', 'exclusiv', 'high-end', 'bespoke', 'alto luxo'])) preco = 4;
  eScore(a, 'preco', preco, PRECO_ROT);
  let mat = 2;
  if (ehas(t, ['vou abrir', 'abrir agora', 'comecando', 'iniciando', 'abrindo', 'about to open', 'just starting'])) mat = 0;
  else if (ehas(t, ['menos de um ano', 'menos de 1 ano', 'novo', 'recem', 'recent', 'new'])) mat = 1;
  else if (ehas(t, ['muitos clientes', 'consolidad', 'estabelecid', 'loyal', 'many years', 'anos de mercado'])) mat = 3;
  if (ehas(t, ['decada', 'tradicao', 'décadas', 'decades', 'tradicional'])) mat = 4;
  eScore(a, 'mat', mat, MATURIDADE_ROT);
  let dif = 'qualidade';
  if (ehas(t, ['confianca', 'seguranca', 'garantia', 'credibilidade', 'trust'])) dif = 'confianca';
  else if (ehas(t, ['rapidez', 'rapido', 'agil', 'entrega rapida', 'fast'])) dif = 'rapidez';
  else if (ehas(t, ['preco', 'barato', 'economico', 'custo beneficio', 'cheap'])) dif = 'preco';
  else if (ehas(t, ['experiencia', 'acolhedor', 'atendimento', 'experience'])) dif = 'experiencia';
  else if (ehas(t, ['exclusiv', 'unico', 'luxo', 'exclusive'])) dif = 'exclusividade';
  else if (ehas(t, ['convenien', 'pratic', 'facil', 'delivery', 'convenient'])) dif = 'conveniencia';
  else if (ehas(t, ['resultado', 'transformacao', 'result'])) dif = 'resultado';
  else if (ehas(t, ['comunidade', 'grupo', 'community'])) dif = 'comunidade';
  eChoice(a, 'dif', dif, ANGULOS);
  let oferta = 'nenhuma';
  if (ehas(t, ['diagnostico', 'diagnosis'])) oferta = 'diagnostico';
  else if (ehas(t, ['aula gratis', 'aula experimental', 'free class', 'trial class'])) oferta = 'aula';
  else if (ehas(t, ['avaliacao gratis', 'consulta gratis', 'free assessment', 'free consultation'])) oferta = 'avaliacao';
  else if (ehas(t, ['cupom', '10%', 'dez por cento', 'coupon'])) oferta = 'cupom10';
  else if (ehas(t, ['frete gratis', 'free delivery', 'free shipping'])) oferta = 'frete';
  else if (ehas(t, ['brinde', 'presente na primeira', 'free gift'])) oferta = 'brinde';
  else if (ehas(t, ['pacote', 'combo', 'package'])) oferta = 'pacote';
  else if (ehas(t, ['sobremesa', 'free dessert'])) oferta = 'sobremesa';
  eChoice(a, 'oferta', oferta, OFERTAS);
  let emoji = 1;
  if (ehas(t, ['sem emoji', 'no emoji', 'formal', 'sober'])) emoji = 0;
  else if (ehas(t, ['muitos emojis', 'bastante emoji', 'many emoji', 'descontraid'])) emoji = 3;
  else if (ehas(t, ['moderad', 'alguns emoji', 'moderate'])) emoji = 2;
  eScore(a, 'emoji', emoji, EMOJIS_ROT);
}

const app = createApp({ name: 'estudio', publicDir: new URL('./public/', import.meta.url), maxBody: 400_000 });

app.get('/api/config', async () => ({
  ok: true, exemplos: EXEMPLOS, total: TOTAL, por_grupo: POR_GRUPO, grupos: GRUPOS, limites: LIMITES,
  local: { ...localInfo(), max_tokens: LIMITE_TOKENS }, stats,
}));
app.get('/api/stats', () => ({ ok: true, ...stats }));
app.get('/api/local', async () => ({ ok: true, pronto: await localReady(), ...localInfo() }));

// ---------- Jev decisions: 6 parallel calls, each group comes back over SSE as soon as it is ready ----------
app.post('/api/decide', async ({ body, jev, ip, sse }) => {
  const texto = limpar(body && body.texto, LIMITES.textoMax + 1);
  if (texto.length < LIMITES.textoMin) throw new HttpError(400, 'Speak or type a little about your business.');
  if (texto.length > LIMITES.textoMax) throw new HttpError(400, `Text too long (maximum ${LIMITES.textoMax} characters).`);
  const paraJev = texto.length > LIMITES.jevMax ? '…' + texto.slice(-LIMITES.jevMax) : texto;
  const exemplo = IDS_EXEMPLO.has(String(body.exemplo || ''));
  const cache = exemplo ? !simAoVivo(ip) : false;
  const st = estado(paraJev);
  const seq = Number.isFinite(+body.seq) ? +body.seq : 0;
  // router: once something is created, Jev says whether the latest utterance describes the business or asks to change a piece (in parallel)
  const ultima = limpar(body && body.ultima, 400);
  const comRota = !!(body && body.rota) && ultima.length >= 3;

  const ch = sse();
  const t0 = performance.now();
  let n = 0, custo = 0, erros = 0, maxLat = 0, cacheados = 0;
  const rota = comRota ? (async () => {
    try {
      const r = await jev({ state: { contexto: CONTEXTO_ROTA, ultima_fala: ultima }, questions: ROTA, cache });
      const a = r.answers, pr = (q) => (a[q] && a[q].probabilities && a[q].probabilities[a[q].choice]) || 0;
      custo += r.cost || 0;
      ch.send('rota', { seq, ultima, tipo: a.tipo.choice, p_tipo: pr('tipo'), alvo: a.alvo.choice, p_alvo: pr('alvo'), latency_ms: r.latency_ms, cost: r.cost, _jev: r.debug });
    } catch (e) { ch.send('rota', { seq, ultima, erro: true, mensagem: e.message }); }
  })() : null;
  await Promise.all([rota, ...GRUPOS.map(async (g) => {
    try {
      const r = await jev({ state: st, questions: PERGUNTAS[g.id], cache });
      if (g.id === 'entender') estudioPolitica(paraJev, r.answers);
      const nq = POR_GRUPO[g.id];
      n += nq; custo += r.cost || 0; if (r.cached) cacheados++;
      if (!r.cached) maxLat = Math.max(maxLat, r.latency_ms || 0);
      ch.send('grupo', { seq, grupo: g.id, n: nq, answers: r.answers, latency_ms: r.latency_ms, cost: r.cost, cached: r.cached, t: Math.round(performance.now() - t0), _jev: r.debug });
    } catch (e) {
      erros++;
      ch.send('falha', { seq, grupo: g.id, code: e.code || 'erro', status: e.status || 500, mensagem: e.message || 'Jev failed' });
    }
  })]);
  ch.send('fim', { seq, n, custo, erros, cacheados, latencia_max: maxLat, ms: Math.round(performance.now() - t0) });
  ch.close();
  if (n) { stats.atualizacoes++; stats.decisoes += n; sujo = true; }
  return undefined;
}, { rate: 70 });

// ---------- text model: rewrites the texts from the speech + Jev decisions (streaming) ----------
const gerando = new Set();
app.post('/api/write', async ({ body, ip, sse }) => {
  const texto = limpar(body && body.texto, LIMITES.textoMax);
  if (texto.length < LIMITES.textoMin) throw new HttpError(400, 'Talk about your business first — the text AI writes from your speech.');
  const d = body && typeof body.decisoes === 'object' && body.decisoes ? body.decisoes : {};
  if (gerando.has(ip)) throw new HttpError(429, 'I am already writing your texts — wait for it to finish.', 'llm_um_por_vez');
  if (!(await localReady())) throw new HttpError(503, 'The text model is loading right now (it takes a few minutes after a server restart). Meanwhile, the texts come from the library Jev chose.', 'llm_down');
  const info = localInfo();
  if (info.running && info.waiting >= +(process.env.LOCAL_LLM_MAX_QUEUE || 8)) throw new HttpError(429, 'The text model queue is full right now. Try again in a few seconds.', 'llm_busy');

  const messages = montarPrompt(texto, d);
  gerando.add(ip);
  const ch = sse();
  const ctrl = new AbortController();
  ch.onclose = () => ctrl.abort();
  ch.send('inicio', { modelo: info.label, fila: info.running ? info.waiting + 1 : 0 });
  let lote = '', ultimo = 0, ntok = 0;
  const t0 = performance.now();
  try {
    const r = await streamLocal({
      messages, max_tokens: LIMITE_TOKENS, temperature: 0.7, top_p: 0.9, signal: ctrl.signal,
      onQueued: (pos) => ch.send('fila', { posicao: pos }),
      onToken: (delta) => {
        lote += delta; ntok++;
        const agora = performance.now();
        if (agora - ultimo > 45) { ch.send('tok', { t: lote, n: ntok }); lote = ''; ultimo = agora; }
      },
    });
    if (lote) ch.send('tok', { t: lote, n: ntok });
    ch.send('fim', { ms: r.ms, primeiro_ms: r.first_token_ms, tokens: r.tokens, tok_s: r.tok_s, modelo: r.model, custo: 0 });
    stats.textos_ia++; sujo = true;
  } catch (e) {
    if (!ctrl.signal.aborted) ch.send('erro', { code: e.code || 'llm_error', mensagem: e.message || 'The text model failed.', ms: Math.round(performance.now() - t0) });
  } finally {
    gerando.delete(ip);
    ch.close();
  }
  return undefined;
}, { rate: 8 });

// ---------- router for a finished sentence: does it describe the business or ask to change a piece? ----------
app.post('/api/route', async ({ body, jev, ip }) => {
  const ultima = limpar(body && body.ultima, 400);
  if (ultima.length < 3) throw new HttpError(400, 'Phrase too short.');
  const exemplo = IDS_EXEMPLO.has(String((body && body.exemplo) || ''));
  const r = await jev({ state: { contexto: CONTEXTO_ROTA, ultima_fala: ultima }, questions: ROTA, cache: exemplo ? !simAoVivo(ip) : false });
  const a = r.answers, pr = (q) => (a[q] && a[q].probabilities && a[q].probabilities[a[q].choice]) || 0;
  return { ok: true, ultima, tipo: a.tipo.choice, p_tipo: pr('tipo'), alvo: a.alvo.choice, p_alvo: pr('alvo'), latency_ms: r.latency_ms, cost: r.cost, _jev: r.debug };
}, { rate: 90 });

// today’s palette for resolving "brand color": the one the client sends in `marca.cores`; otherwise the current choice’s (atuais.paleta)
function marcaDoCorpo(body) {
  const m = lerMarca(body && body.marca);
  if (m) return m;
  const pal = body && body.atuais && typeof body.atuais === 'object' ? String(body.atuais.paleta || '') : '';
  const p = pal && PALETAS.find((x) => x.id === pal || x.rotulo === pal);
  return p ? lerMarca({ cores: p.c }) : null;
}

// ---------- voice or typed command: (route, if missing) + new choices for the requested piece + free adjustments ----------
// A single call carries the piece questions (with "keep") and the adjustment ones (aj_*: background, gradient, caps, size…).
// The usual response gains `modo` ('biblioteca' | 'ajuste' | 'ambos' | 'nenhum') and `ajustes` (always an array).
// `answers` still holds only the piece questions (null when the target has none): apply them with library or both mode.
app.post('/api/command', async ({ body, jev }) => {
  const comando = limpar(body && body.comando, 400);
  if (comando.length < 3) throw new HttpError(400, 'Say or type what you want to change (e.g. “make the logo look like a stamp”).');
  const descricao = limpar(body && body.descricao, LIMITES.jevMax);
  let tipo = String((body && body.tipo) || ''), alvo = String((body && body.alvo) || '');
  const t0 = performance.now();
  let custo = 0, rotaDbg = null, pTipo = null, pAlvo = null;
  if (!ROTA.tipo.criteria[tipo] || !ROTA.alvo.criteria[alvo]) {
    const r = await jev({ state: { contexto: CONTEXTO_ROTA, ultima_fala: comando }, questions: ROTA });
    const a = r.answers, pr = (q) => (a[q] && a[q].probabilities && a[q].probabilities[a[q].choice]) || 0;
    tipo = a.tipo.choice; alvo = a.alvo.choice; pTipo = pr('tipo'); pAlvo = pr('alvo'); custo += r.cost || 0; rotaDbg = r.debug;
  }
  const atuais = {};
  const recebidos = body && typeof body.atuais === 'object' && body.atuais ? body.atuais : {};
  for (const q of ALVOS[alvo] || []) if (recebidos[q] != null) atuais[q] = limpar(recebidos[q], 80);
  let answers = null, dbg = null, lat = null, modo = 'nenhum', ajustes = [], answersAjuste = null;
  if (tipo === 'comando_de_edicao') {
    // target tudo, nenhum or outside ALVOS: only the adjustment questions go (and the piece ones, when they exist)
    const qPeca = ALVOS[alvo] ? perguntasComando(alvo, atuais) : {};
    const r = await jev({ state: estadoComando(descricao, comando, atuais), questions: { ...qPeca, ...PERGUNTAS_AJUSTE } });
    const a = r.answers || {};
    const idsPeca = Object.keys(qPeca).filter((q) => a[q]);
    answers = idsPeca.length ? Object.fromEntries(idsPeca.map((q) => [q, a[q]])) : null;
    answersAjuste = Object.fromEntries(IDS_AJUSTE.filter((q) => a[q]).map((q) => [q, a[q]]));
    ajustes = interpretarAjustes(answersAjuste, comando, alvo, marcaDoCorpo(body));
    modo = modoDoComando({ tipo, answers: answersAjuste, ajustes, temBiblioteca: !!ALVOS[alvo] || alvo === 'tudo' });
    dbg = r.debug; lat = r.latency_ms; custo += r.cost || 0;
    stats.decisoes += Object.keys(a).length; sujo = true;
  }
  return { ok: true, tipo, alvo, p_tipo: pTipo, p_alvo: pAlvo, answers, modo, ajustes, answers_ajuste: answersAjuste, latency_ms: lat, custo, ms: Math.round(performance.now() - t0), _jev: [rotaDbg, dbg].filter(Boolean) };
}, { rate: 40 });

// ---------- projects and versions: each state becomes a "recipe" (decisions + locks + texts) that redraws everything ----------
const PROJ = path.join(DATA_DIR, 'projetos');
fs.mkdirSync(PROJ, { recursive: true });
const MAX_VERSOES = 300, MAX_PROJETOS = 200;
const idOk = (s) => /^[a-z0-9]{10}$/.test(String(s || ''));
const novoId = () => crypto.randomBytes(8).toString('base64url').toLowerCase().replace(/[^a-z0-9]/g, '').padEnd(10, '0').slice(0, 10);
const arqIndice = (id) => path.join(PROJ, `${id}.json`);
function lerIndice(id) {
  if (!idOk(id)) throw new HttpError(404, 'Project not found.');
  try { return JSON.parse(fs.readFileSync(arqIndice(id), 'utf8')); } catch { throw new HttpError(404, 'Project not found.'); }
}
function gravar(arq, obj) { const tmp = arq + '.tmp'; fs.writeFileSync(tmp, JSON.stringify(obj)); fs.renameSync(tmp, arq); }
function podar() {
  const ids = fs.readdirSync(PROJ).filter((f) => /^[a-z0-9]{10}\.json$/.test(f)).map((f) => f.slice(0, 10));
  if (ids.length <= MAX_PROJETOS) return;
  const velhos = ids.map((id) => { try { return [id, fs.statSync(arqIndice(id)).mtimeMs]; } catch { return [id, 0]; } }).sort((a, b) => a[1] - b[1]).slice(0, ids.length - MAX_PROJETOS);
  for (const [id] of velhos) { fs.rmSync(arqIndice(id), { force: true }); fs.rmSync(path.join(PROJ, id), { recursive: true, force: true }); }
}
app.post('/api/projects', ({ body }) => {
  const id = novoId(), agora = Date.now();
  const idx = { id, nome: limpar(body && body.nome, 40), criado: agora, atualizado: agora, versoes: [] };
  fs.mkdirSync(path.join(PROJ, id), { recursive: true });
  gravar(arqIndice(id), idx);
  podar();
  return { ok: true, id };
}, { rate: 30 });
app.get('/api/projects', () => {
  const lista = [];
  for (const f of fs.readdirSync(PROJ)) {
    if (!/^[a-z0-9]{10}\.json$/.test(f)) continue;
    try {
      const i = JSON.parse(fs.readFileSync(path.join(PROJ, f), 'utf8'));
      if (!i.versoes.length) continue;
      const u = i.versoes[i.versoes.length - 1];
      lista.push({ id: i.id, nome: i.nome, atualizado: i.atualizado, n: i.versoes.length, ultima: u.id, cores: u.resumo && u.resumo.cores, seg: u.resumo && u.resumo.seg });
    } catch { /* corrupted index: ignore it */ }
  }
  lista.sort((a, b) => b.atualizado - a.atualizado);
  return { ok: true, projetos: lista.slice(0, 40) };
});
app.get('/api/projects/:id', ({ params }) => ({ ok: true, projeto: lerIndice(params.id) }));
app.post('/api/projects/:id/versions', ({ params, body }) => {
  const idx = lerIndice(params.id);
  const receita = body && body.receita;
  if (!receita || typeof receita !== 'object' || !receita.R) throw new HttpError(400, 'Version without a recipe.');
  const j = JSON.stringify(receita);
  if (j.length > 300_000) throw new HttpError(413, 'Version too large.');
  // logo thumbnail: simple SVG only (no script, foreignObject, events or external links); the rest is discarded
  const svg = typeof body.logo_svg === 'string' ? body.logo_svg : '';
  const logo = svg.startsWith('<svg') && svg.length < 40_000 && !/<script|<foreignObject|<iframe|<use\b|\son[a-z]+\s*=|javascript:|href\s*=\s*["'](?!#)/i.test(svg) ? svg : '';
  const n = (idx.versoes.length ? idx.versoes[idx.versoes.length - 1].n : 0) + 1;
  const vid = 'v' + String(n).padStart(4, '0');
  const sel = {};
  for (const [q, v] of Object.entries((body && body.sel) || {})) if (META[q] && (typeof v === 'string' || typeof v === 'number')) sel[q] = typeof v === 'string' ? v.slice(0, 40) : v;
  const resumo = body && typeof body.resumo === 'object' && body.resumo ? JSON.parse(JSON.stringify(body.resumo, (k, v) => (typeof v === 'string' ? v.slice(0, 120) : v))) : {};
  const meta = { id: vid, n, t: Date.now(), motivo: limpar(body && body.motivo, 20), rotulo: limpar(body && body.rotulo, 140), alvo: limpar(body && body.alvo, 12), sel, resumo, logo: !!logo };
  fs.mkdirSync(path.join(PROJ, idx.id), { recursive: true });
  gravar(path.join(PROJ, idx.id, `${vid}.json`), receita);
  if (logo) fs.writeFileSync(path.join(PROJ, idx.id, `${vid}.svg`), logo);
  idx.versoes.push(meta);
  if (idx.versoes.length > MAX_VERSOES) {
    for (const v of idx.versoes.splice(0, idx.versoes.length - MAX_VERSOES)) { fs.rmSync(path.join(PROJ, idx.id, `${v.id}.json`), { force: true }); fs.rmSync(path.join(PROJ, idx.id, `${v.id}.svg`), { force: true }); }
  }
  if (resumo.nome) idx.nome = String(resumo.nome).slice(0, 40);
  idx.atualizado = meta.t;
  gravar(arqIndice(idx.id), idx);
  return { ok: true, versao: meta };
}, { rate: 120 });
app.get('/api/projects/:id/versions/:vid', ({ params }) => {
  const idx = lerIndice(params.id);
  if (!idx.versoes.some((v) => v.id === params.vid)) throw new HttpError(404, 'Version not found.');
  return { ok: true, receita: JSON.parse(fs.readFileSync(path.join(PROJ, idx.id, `${params.vid}.json`), 'utf8')) };
});
app.get('/api/projects/:id/versions/:vid/logo', ({ params, res }) => {
  const idx = lerIndice(params.id);
  const v = idx.versoes.find((x) => x.id === params.vid);
  const arq = v && path.join(PROJ, idx.id, `${v.id}.svg`);
  if (!v || !fs.existsSync(arq)) throw new HttpError(404, 'Logo not found.');
  res.writeHead(200, {
    'Content-Type': 'image/svg+xml; charset=utf-8', 'Cache-Control': 'private, max-age=86400', 'X-Content-Type-Options': 'nosniff',
    'Content-Security-Policy': "default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:; sandbox",
  });
  res.end(fs.readFileSync(arq));
  return undefined;
});

app.start(+(process.env.PORT || 4116));
