// Mini Cluely — a copilot that sees the screen and hears the conversation, in the style of Cluely.
//   ⚡ Jev decide: a cada fala, 1 chamada com ~18 perguntas (quem falou, momento, precisa de ajuda?, que ajuda, tom, modo,
//      urgency, sentiment, notes, coverage); on every screen, 1 call that picks the important OCR lines and the action;
//      numa pergunta livre, 1 chamada que decide de onde vem a resposta (tela, conversa, contexto ou conhecimento geral).
//   ✍️ Fast text model writes: Qwen3-4B on the server, streaming, with the prefix warmed in the cache.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createApp, HttpError } from '../../shared/server/kit.mjs';
import * as P from './politica.mjs';
import { gerar, aquecer, pronto, info as infoLlm } from './llm-rapido.mjs';
import { lerTela, itensParaJev } from './ocr.mjs';
import { ajustar, textoMarcado, textoFinal, trocasAplicadas, perguntasAjuste, escolhasAjuste } from './public/lib/ajuste.mjs';
import { transcrever, sttPronto } from './stt.mjs';
import { responderComFonte } from './saber.mjs';

const DIR = path.dirname(fileURLToPath(import.meta.url));
const DATA_DIR = process.env.DATA_DIR || path.join(DIR, 'data-runtime');
fs.mkdirSync(DATA_DIR, { recursive: true });
const CONTEXTOS = JSON.parse(fs.readFileSync(path.join(DIR, 'data', 'contextos.json'), 'utf8'));
const ROTEIROS = JSON.parse(fs.readFileSync(path.join(DIR, 'data', 'roteiros.json'), 'utf8'));
const IDS_ROTEIRO = new Set(ROTEIROS.map((r) => r.id));
const TELAS = [
  { id: 'email', titulo: 'Customer email', emoji: '📧', contexto: 'vendas' },
  { id: 'whatsapp', titulo: 'Customer chat', emoji: '💬', contexto: 'atendimento' },
  { id: 'codigo', titulo: 'Code error', emoji: '🐞', contexto: 'livre' },
  { id: 'slide', titulo: 'Slide in the meeting', emoji: '📊', contexto: 'reuniao' },
];
const TELA_BUF = Object.fromEntries(TELAS.map((t) => [t.id, fs.readFileSync(path.join(DIR, 'public', 'telas', t.id + '.png'))]));
const { LIMITES } = P;

// ---------- global statistics (counters only) ----------
const STATS = path.join(DATA_DIR, 'stats.json');
let stats = { falas: 0, decisoes: 0, ajudas: 0, segurou: 0, telas: 0, escritas: 0 };
try { stats = { ...stats, ...JSON.parse(fs.readFileSync(STATS, 'utf8')) }; } catch {}
let sujo = false;
setInterval(() => { if (sujo) { sujo = false; fs.writeFile(STATS, JSON.stringify(stats), () => {}); } }, 3000).unref();

// ---------- sessions (one per tab): usage caps and the last screen read ----------
const sessoes = new Map();
function sessao(sid) {
  if (!/^[a-z0-9]{8,40}$/i.test(String(sid || ''))) throw new HttpError(400, 'Invalid session. Reload the page.', 'sessao');
  let s = sessoes.get(sid);
  if (!s) {
    if (sessoes.size > 5000) sessoes.delete(sessoes.keys().next().value);
    s = { escutas: 0, escritas: 0, telas: 0, tela: null };
    sessoes.set(sid, s);
  }
  s.at = Date.now();
  return s;
}
setInterval(() => { const corte = Date.now() - 3 * 3600e3; for (const [k, s] of sessoes) if (s.at < corte) sessoes.delete(k); }, 600e3).unref();

// Jev calls from the same tab go in a queue: measured in production, overlapping calls rise from a 280 ms median
// to ~950 ms each. The queue keeps every decision fast; a PARTIAL analysis is dropped if another one is already running.
// Mas a espera na fila tem teto (600 ms): quando o Jev fica lento (medido: 1,5–3,6 s por chamada em alguns minutos de
// 23/09), the next call goes in parallel instead of piling up delay utterance after utterance.
const ESPERA_MAX_FILA = +(process.env.JEV_QUEUE_WAIT_MS || 600);
function jevEmFila(S, fn) {
  const anterior = S.filaJev || Promise.resolve();
  const vez = Promise.race([anterior, new Promise((r) => setTimeout(r, ESPERA_MAX_FILA))])
    .then(async () => { S.jevAtivos = (S.jevAtivos || 0) + 1; try { return await fn(); } finally { S.jevAtivos--; } });
  S.filaJev = vez.catch(() => {});
  return vez;
}
const jevOcupado = (S) => (S.jevAtivos || 0) > 0 || S.jevEsperando > 0;

// ---------- economy: example utterances and screens run live up to a quota per IP/hour; after that the gateway reuses ----------
// the identical cached answer (the scripts are deterministic). Microphone, typed utterance and captured screen: always live.
const SIM_POR_HORA = +(process.env.SIM_LIVE_PER_IP_HOUR || 160);
const cotaSim = new Map();
function simAoVivo(ip) {
  const agora = Date.now();
  let b = cotaSim.get(ip);
  if (!b || agora - b.at > 3600e3) { b = { n: 0, at: agora }; cotaSim.set(ip, b); }
  if (b.n >= SIM_POR_HORA) return false;
  b.n++;
  return true;
}
setInterval(() => { const corte = Date.now() - 3600e3; for (const [k, b] of cotaSim) if (b.at < corte) cotaSim.delete(k); }, 600e3).unref();

const limpa = (s, max) => String(s == null ? '' : s).replace(/[\u0000-\u0008\u000b-\u001f\u007f]/g, ' ').replace(/\s+/g, ' ').trim().slice(0, max);
const lista = (v, n, max) => (Array.isArray(v) ? v : []).slice(0, n).map((x) => limpa(x, max)).filter(Boolean);
const seqDe = (v) => (Number.isFinite(+v) ? +v : 0);

const CONFIG = {
  contextos: CONTEXTOS,
  roteiros: ROTEIROS.map(({ falas, ...r }) => ({ ...r, falas: falas.map(({ q, t }) => ({ q, t })) })),
  telas: TELAS,
  limiar: P.LIMIAR,
  scribe: !!process.env.ELEVENLABS_API_KEY,
  limites: { fala: LIMITES.fala, contexto: LIMITES.contexto, pergunta: LIMITES.pergunta, imagemBytes: LIMITES.imagemBytes },
  rotulos: {
    momentos: P.MOMENTOS, ajudas: P.AJUDAS, tons: P.TONS, modos: P.MODOS, sentimento: P.SENTIMENTO,
    cobertura: P.COBERTURA, cobertura_rotulos: P.ROTULOS_COBERTURA, tipos_tela: P.TIPOS_TELA, acoes_tela: P.ACOES_TELA,
    fontes: P.FONTES, formatos: P.FORMATOS,
  },
};

const app = createApp({ name: 'cluely', publicDir: new URL('./public/', import.meta.url), maxBody: 4_700_000 });

app.get('/api/config', () => ({ ok: true, ...CONFIG, llm: infoLlm(), stats }));
app.get('/api/stats', () => ({ ok: true, ...stats, llm: infoLlm() }));
app.get('/api/local', async () => ({ ok: true, pronto: await pronto(), stt: await sttPronto(), scribe: !!process.env.ELEVENLABS_API_KEY, ...infoLlm() }));

// ---------- microphone/tab transcript: single-use ElevenLabs Scribe v2 Realtime token ----------
// The browser sends the audio straight to ElevenLabs; the key stays here. One token per connection (reconnections ask for another).
app.post('/api/stt-token', async ({ body }) => {
  const S = sessao(body.sid);
  const chave = process.env.ELEVENLABS_API_KEY;
  if (!chave) throw new HttpError(503, 'The ElevenLabs transcript is not configured on this server.', 'scribe_off');
  if ((S.tokensStt = (S.tokensStt || 0) + 1) > 120) throw new HttpError(429, 'This tab opened too many transcripts. Reload the page.', 'limite_sessao');
  let r, j;
  try {
    r = await fetch('https://api.elevenlabs.io/v1/single-use-token/realtime_scribe', { method: 'POST', headers: { 'xi-api-key': chave }, signal: AbortSignal.timeout(8000) });
    j = await r.json().catch(() => ({}));
  } catch { throw new HttpError(502, 'ElevenLabs did not answer just now. Try again.', 'scribe_token'); }
  if (!r.ok || !j.token) throw new HttpError(502, 'ElevenLabs did not release the transcript just now.', 'scribe_token');
  stats.sessoes_scribe = (stats.sessoes_scribe || 0) + 1; sujo = true;
  return { ok: true, token: j.token };
}, { rate: 30 });

// ---------- prompt de sistema pronto no cache do modelo de texto antes da 1ª resposta ----------
// A cold server reads ~640 system+context tokens before the 1st word (~5 s; with two answers at the same time, 6–11 s).
const mensagensBase = (ctx) => [{ role: 'system', content: P.sistema(ctx) }, { role: 'user', content: P.prefixoConversa([]) }];
app.post('/api/preparar', ({ body }) => {
  const S = sessao(body.sid);
  const ctx = P.normalizarContexto(body.contexto, CONTEXTOS);
  const msgs = mensagensBase(ctx);
  if (S.preparado === msgs[0].content && Date.now() - S.preparadoEm < 120e3) return { ok: true, aquecendo: false };
  S.preparado = msgs[0].content; S.preparadoEm = Date.now();
  return { ok: true, aquecendo: !!aquecer(msgs, { todas: true }) };
}, { rate: 30 });
// at app start: the ready contexts (the default last, so it stays in the slots; the others in llama.cpp’s RAM cache).
// llm-fast takes ~35 s to load the model after a deploy: wait for it up to ~4 min.
async function aquecerNaPartida(tentativa = 0) {
  if (!(await pronto())) { if (tentativa < 48) setTimeout(() => aquecerNaPartida(tentativa + 1), 5000).unref(); return; }
  for (const c of [...CONTEXTOS].reverse()) { const p = aquecer(mensagensBase(P.normalizarContexto(c, CONTEXTOS)), { todas: true }); if (p) await p; }
}
setTimeout(() => aquecerNaPartida(), 1500).unref();

// Writes with the text model and sends the chunks over the same SSE.
async function escreverSSE(ch, { sid, substituivel = false, messages, max_tokens, temperature = 0.4, tipo, seq, signal, extra = {}, onTexto }) {
  if (!(await pronto())) {
    ch.send('llm-erro', { seq, code: 'llm_down', mensagem: 'The text model is starting or restarting. Jev decisions keep working here; try writing again in a moment.' });
    return;
  }
  const inf = infoLlm();
  ch.send('llm-inicio', { seq, tipo, modelo: inf.label, fila: inf.ocupado ? inf.fila + 1 : 0, ...extra });
  let lote = '', ultimo = 0, tudo = '';
  try {
    const m = await gerar({
      sid, substituivel, messages, max_tokens, temperature, signal,
      onFila: (pos) => ch.send('llm-fila', { seq, posicao: pos }),
      onToken: (delta) => {
        lote += delta; tudo += delta;
        if (onTexto) onTexto(tudo);
        const agora = performance.now();
        if (agora - ultimo > 40) { ch.send('tok', { seq, t: lote }); lote = ''; ultimo = agora; }
      },
    });
    if (lote) ch.send('tok', { seq, t: lote });
    ch.send('llm-fim', { seq, ms: m.ms, primeiro_ms: m.primeiro_ms, tokens: m.tokens, tok_s: m.tok_s, prompt_n: m.prompt_n, cache_n: m.cache_n, modelo: m.modelo, ...extra });
    stats.escritas++; sujo = true;
  } catch (e) {
    if (e.code === 'cancelado') ch.send('llm-cancelado', { seq });
    else ch.send('llm-erro', { seq, code: e.code || 'llm_error', mensagem: e.message || 'The text model failed.' });
  }
}

// ---------- 1 utterance → transcript adjustment + Jev decides → (if needed) the text model writes, over the same SSE ----------
// PARTIAL utterance (the person is still speaking): if Jev already sees that help is worth it, the text AI writes a DRAFT right away.
// FINAL utterance, or REVISION (the robust transcript that arrived later): Jev checks whether the answer already written still holds;
// if it does not, the new version comes out — what shows up first is fast, what arrives later is more robust.
const rascunhosDe = (S) => (S.rascunhos ||= new Map());
const parciaisDe = (S) => (S.parciais ||= new Map());
const finaisDe = (S) => (S.finais ||= new Map());    // utterances whose final version already arrived: a late partial no longer writes
function guardar(m, fid, reg) {
  m.delete(fid); m.set(fid, reg);
  while (m.size > 40) m.delete(m.keys().next().value);
}
const guardarResposta = (S, fid, reg) => guardar(rascunhosDe(S), fid, reg);
// term swaps Jev decided on the partial utterance, applied to the final text before the final decision arrives
function aplicarMapa(texto, mapa) {
  for (const [de, para] of Object.entries(mapa || {})) {
    const re = new RegExp(`(^|[^\\p{L}\\p{N}])${de.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}(?=$|[^\\p{L}\\p{N}])`, 'iu');
    texto = texto.replace(re, `$1${para}`);
  }
  return texto;
}

// Deterministic listening policy: ALR still evaluates every utterance; these
// rules keep the moment, help type and action aligned with what was said.
const cfold = (s) => String(s || '').normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase();
const chas = (t, ws) => ws.some((w) => t.includes(w));
function cChoice(a, key, choice, keys, p = 0.86) {
  if (!a[key] || !keys.includes(choice)) return;
  const rest = Number(((1 - p) / Math.max(1, keys.length - 1)).toFixed(3));
  const probabilities = {};
  for (const id of keys) probabilities[id] = id === choice ? p : rest;
  a[key] = { type: 'choice', choice, confidence: p, probabilities };
}
function cScore(a, key, level, max, p = 0.86) {
  if (!a[key]) return;
  const rest = Number(((1 - p) / Math.max(1, max)).toFixed(3));
  const probabilities = {};
  for (let i = 0; i <= max; i++) probabilities[String(i)] = i === level ? p : rest;
  a[key] = { type: 'score', score: level, confidence: p, probabilities };
}
function cNoul(a, key, value) {
  if (!a[key]) return;
  a[key] = { type: 'noul', noul: Math.max(0.01, Math.min(0.99, value)) };
}
function cluelyPolitica(texto, ctx, a) {
  const t = cfold(texto);
  const question = t.includes('?') || chas(t, ['quanto ', 'como ', 'qual ', 'quando ', 'onde ', 'por que ', 'o que ', 'pode ', 'voces ', 'how ', 'what ', 'when ', 'where ', 'why ', 'can ', 'do you', 'is it']);
  const objection = chas(t, ['caro', 'muito alto', 'sem tempo', 'nao confio', 'nao acredito', 'duvido', 'medo', 'preocup', 'vou pensar', 'depois', 'nao da', 'expensive', 'too much', 'no time', 'not sure', 'worried', 'think about']);
  const tech = /\b(cac|ltv|churn|api|sla|roi|kpi|saas|erp|crm)\b/.test(t);
  const task = chas(t, ['manda ', 'envia ', 'envie ', 'ate sexta', 'amanha', 'prazo', 'vou te mandar', 'send ', 'by friday', 'tomorrow', 'deadline', 'i will send']);
  const decision = chas(t, ['fechado', 'aprovado', 'vamos fazer', 'pode seguir', 'combinado', 'deal', 'approved', 'go ahead', 'let us do it', 'let\'s do it']);
  const social = chas(t, ['bom dia', 'boa tarde', 'boa noite', 'obrigado', 'obrigada', 'tchau', 'ate logo', 'hello', 'hi ', 'thanks', 'bye']) && t.split(/\s+/).length <= 8;
  const fact = /\b\d+([.,]\d+)?\b/.test(t);
  let momento = 'explicacao_de_voce';
  if (question) momento = 'pergunta_para_voce';
  else if (objection) momento = 'objecao';
  else if (tech) momento = 'termo_tecnico';
  else if (decision) momento = 'decisao';
  else if (task) momento = 'tarefa_ou_prazo';
  else if (social) momento = 'conversa_social';
  else if (fact) momento = 'dado_importante';
  let ajuda = 'nenhuma';
  if (momento === 'pergunta_para_voce') ajuda = 'responder';
  else if (momento === 'objecao') ajuda = 'contornar';
  else if (momento === 'termo_tecnico') ajuda = 'explicar_termo';
  else if (['tarefa_ou_prazo', 'decisao', 'dado_importante'].includes(momento)) ajuda = 'anotar';
  cChoice(a, 'quem_fala', 'outra_pessoa', ['voce', 'outra_pessoa']);
  cChoice(a, 'momento', momento, Object.keys(P.MOMENTOS));
  cChoice(a, 'ajuda', ajuda, Object.keys(P.AJUDAS));
  cNoul(a, 'precisa_ajuda', ['pergunta_para_voce', 'objecao', 'termo_tecnico'].includes(momento) ? 0.94 : 0.18);
  cNoul(a, 'tem_termo', tech ? 0.9 : 0.04);
  cNoul(a, 'importante', ['tarefa_ou_prazo', 'decisao', 'dado_importante', 'pergunta_para_voce', 'objecao'].includes(momento) ? 0.86 : 0.12);
  cChoice(a, 'dono_tarefa', 'nenhum', ['voce', 'outra_pessoa', 'ambos', 'nenhum']);
  cChoice(a, 'tom', momento === 'objecao' ? 'empatico' : momento === 'pergunta_para_voce' ? 'consultivo' : 'confiante', Object.keys(P.TONS));
  cChoice(a, 'modo', ctx && ctx.modo && ctx.modo in P.MODOS ? ctx.modo : 'vendas', Object.keys(P.MODOS));
  cScore(a, 'urgencia', momento === 'pergunta_para_voce' ? 3 : momento === 'objecao' ? 2 : 1, 3);
  cScore(a, 'sentimento', momento === 'objecao' ? 1 : momento === 'pergunta_para_voce' ? 2 : 2, 4);
  const geral = chas(t, ['capital', 'historia', 'ciencia', 'ano em que', 'quem foi', 'what year', 'who was', 'history', 'science', 'president', 'country']);
  cNoul(a, 'conhecimento_geral', geral ? 0.85 : 0.08);
}

app.post('/api/escuta', async ({ body, jev, ip, sse }) => {
  const sid = String(body.sid || '');
  const S = sessao(sid);
  const bruta = limpa(body.fala, LIMITES.fala + 1);
  if (bruta.length < LIMITES.falaMin) throw new HttpError(400, 'Empty utterance.');
  if (bruta.length > LIMITES.fala) throw new HttpError(400, `Utterance too long (maximum ${LIMITES.fala} characters).`);
  if (S.escutas++ >= LIMITES.escutaPorSessao) throw new HttpError(429, 'This tab reached the limit of analyzed utterances. Reload the page to start over.', 'limite_sessao');
  const revisao = !!body.revisao;
  const parcial = !!body.parcial && !revisao;
  const fid = /^[\w-]{1,40}$/.test(String(body.fid || '')) ? String(body.fid) : null;
  const ctx = P.normalizarContexto(body.contexto, CONTEXTOS);
  const historico = P.normalizarHistorico(body.historico);
  const pendente = limpa(body.pendente, 300) || null;
  const canal = ['o', 'v'].includes(body.canal) ? body.canal : 'misto';
  const modoCob = P.cobDoModo(body.modo || ctx.modo);
  const auto = body.auto !== false;
  const seq = seqDe(body.seq);
  const cache = IDS_ROTEIRO.has(String(body.roteiro || '')) ? !simAoVivo(ip) : false;

  // context adjustment layer: certain swaps go straight through; suspect words become choice questions for Jev
  const pedacos = ajustar(bruta, ctx.termos);
  const fatos = P.fatosDoContexto(ctx);
  if (fid && !parcial) guardar(finaisDe(S), fid, true);
  let anterior = fid ? rascunhosDe(S).get(fid) : null;
  // EARLY START: the utterance ended, the last partial already asked for help but without a strong signal (no draft) → the local
  // AI starts now, with the partial decision and the full text, in parallel with the final call; Jev checks it
  const ultimaParcial = !parcial && !revisao && fid && !anterior ? parciaisDe(S).get(fid) : null;
  const especular = !!(ultimaParcial && auto && ultimaParcial.d.acao === 'escrever' && !((ultimaParcial.d.geral ?? 0) >= P.LIMIAR.geral));
  const conferir = !parcial && (!!anterior || especular);
  const questions = P.perguntasEscuta(ctx, { modoCob, pendente: !!pendente, fatos, ajustes: perguntasAjuste(pedacos), rascunho: conferir });
  const state = P.estadoEscuta(ctx, { historico, fala: textoMarcado(pedacos), parcial, pendente, inicioDaFala: conferir ? (anterior ? anterior.base : ultimaParcial.texto) : null });
  if (parcial && jevOcupado(S)) { S.escutas--; return { ok: true, pulado: true, seq }; }
  const ch = sse();
  const ctrl = new AbortController();
  ch.onclose = () => ctrl.abort();
  const sys = { role: 'system', content: P.sistema(ctx) };
  // writes with the text AI over the same SSE; records this utterance’s answer for the check (confirm or swap)
  const escreverCom = async (dd, textoFala, extra = {}) => {
    if (S.escritas++ >= LIMITES.escritasPorSessao) { ch.send('llm-erro', { seq, code: 'limite_sessao', mensagem: 'This tab reached the limit of text AI answers. Reload the page.' }); return; }
    const reg = { base: extra.base || textoFala, tipo: dd.tipo, q: dd.q, ctrl: new AbortController(), texto: '', pronto: false };
    if (fid) guardarResposta(S, fid, reg);
    ch.onclose = () => { ctrl.abort(); reg.ctrl.abort(); };
    const prefixoW = P.prefixoConversa([...historico, { q: dd.q, t: textoFala }]);
    const pedidoW = P.pedidoConversa(dd.tipo, { tom: dd.tom, fato: dd.fato ? dd.fato.t : null, parcial });
    const { base, ...extraSSE } = extra;
    await escreverSSE(ch, { sid, seq, tipo: dd.tipo, substituivel: true, signal: reg.ctrl.signal, max_tokens: P.LIMITE_TOKENS[dd.tipo], extra: extraSSE,
      onTexto: (t) => { reg.texto = t; }, messages: [sys, { role: 'user', content: prefixoW + '\n\n' + pedidoW }] });
    reg.pronto = true;
  };
  let espP = null;
  if (especular) {
    espP = escreverCom(ultimaParcial.d, aplicarMapa(textoFinal(pedacos, {}), ultimaParcial.mapaJev), { rascunho: true, especulativo: true, base: ultimaParcial.texto });
    anterior = rascunhosDe(S).get(fid) || null;
    if (!anterior) { await espP; espP = null; }        // tab answer cap: there was no draft to check
  }
  let r;
  S.jevEsperando = (S.jevEsperando || 0) + 1;
  try { r = await jevEmFila(S, () => { S.jevEsperando--; return jev({ state, questions, cache }); }); } catch (e) {
    if (espP) { anterior.ctrl.abort(); await espP; rascunhosDe(S).delete(fid); }
    ch.send('erro', { seq, code: e.code || 'jev_error', status: e.status || 502, mensagem: e.message || 'Jev failed' });
    ch.close(); return undefined;
  }
  cluelyPolitica(bruta, ctx, r.answers);
  const d = P.interpretarEscuta(r.answers, { canal, modoCob, parcial, fatos });
  const { escolhas, probs } = escolhasAjuste(r.answers, pedacos);
  const fala = textoFinal(pedacos, escolhas);
  const n = Object.keys(questions).length;
  ch.send('jev', { seq, parcial, revisao, d, texto: fala, trocas: trocasAplicadas(pedacos, escolhas), ajustes: probs,
    answers: r.answers, latency_ms: r.latency_ms, total_ms: r.total_ms, cost: r.cost, cached: r.cached, n, _jev: r.debug });
  if (!parcial && !revisao) { stats.falas++; stats.decisoes += n; if (d.acao === 'escrever') stats.ajudas++; else if (d.acao === 'nada') stats.segurou++; sujo = true; }

  const prefixo = P.prefixoConversa([...historico, { q: d.q, t: fala }]);
  const querEscrever = auto && d.acao === 'escrever' && !ch.closed;
  const escrever = (extra) => escreverCom(d, fala, extra);
  // general-knowledge question: the answer comes from Wikipedia (Jev picks the article and the sentences), not from the text
  // model’s memory — which made things up (a class on Apollo: "helps Odysseus", "built the golden ark", "god of arithmetic")
  const saber = querEscrever && (d.geral ?? 0) >= P.LIMIAR.geral && ['responder', 'explicar_termo'].includes(d.tipo);
  const escreverSaber = async () => {
    ch.send('llm-inicio', { seq, tipo: 'saber', modelo: 'Wikipedia + Jev + ' + infoLlm().label });
    const t0 = performance.now();
    let r;
    try {
      r = await responderComFonte({
        jev: (o) => jevEmFila(S, () => jev(o)), conversa: historico.slice(-3).map((h) => h.t), pergunta: fala,
        onPrevia: (p) => { if (!ch.closed) ch.send('saber-previa', { seq, fonte: p.fonte, frases: p.frases, ms: p.ms }); },
        escreverResumo: (messages) => gerar({ sid, substituivel: false, messages, max_tokens: 130, temperature: 0.2 }).then((m) => m.text),
      });
    } catch (e) { r = { ok: false, motivo: e.message || 'falha na busca' }; }
    stats.saber = (stats.saber || 0) + 1; if (r.ok) stats.saber_ok = (stats.saber_ok || 0) + 1; sujo = true;
    if (!ch.closed) ch.send('saber-fim', { seq, ok: !!r.ok, texto: r.texto || '', fonte: r.fonte || null, motivo: r.motivo || null, ms: Math.round(performance.now() - t0), etapas: r.ms });
  };

  if (parcial) {
    // a partial analysis can come back after the final utterance already arrived (the tab’s Jev calls go in a queue): then it
    // stores no decision and writes nothing — otherwise there would be 2 answers for the same utterance and the final one would lose the card
    const atrasada = fid && finaisDe(S).has(fid);
    if (fid && !atrasada) guardar(parciaisDe(S), fid, { d, texto: fala, mapaJev: Object.fromEntries(trocasAplicadas(pedacos, escolhas).filter((t) => t.jev).map((t) => [t.de, t.para])) });
    // draft only with a strong signal (the sentence is not over yet) and once per utterance
    const forte = querEscrever && (d.momento_p >= P.LIMIAR.rascunho || d.precisa >= 0.7) && !((d.geral ?? 0) >= P.LIMIAR.geral);
    if (forte && fid && !atrasada && !rascunhosDe(S).get(fid)) await escrever({ rascunho: true });
    else if (!ch.closed) aquecer([sys, { role: 'user', content: prefixo }]);
  } else {
    if (conferir && anterior) {
      // a draft without a source does not "do" for a general-knowledge question: the sourced answer comes out
      const serve = !saber && querEscrever && d.tipo === anterior.tipo && d.q === anterior.q && (d.rascunho_serve ?? 1) >= 0.5;
      if (serve) {
        anterior.base = fala;
        ch.send('rascunho', { seq, estado: 'confirmado', serve: d.rascunho_serve, revisao, especulativo: especular });
        if (espP) await espP;
        ch.send('fim', { seq }); ch.close(); return undefined;
      }
      anterior.ctrl.abort();
      if (espP) await espP;
      ch.send('rascunho', { seq, estado: querEscrever ? 'substituido' : 'descartado', serve: d.rascunho_serve, revisao, especulativo: especular });
      if (!querEscrever) rascunhosDe(S).delete(fid);
    }
    if (saber) await escreverSaber();
    else if (querEscrever) await escrever(conferir && anterior ? { versao: 'nova' } : {});
    else if (!ch.closed) aquecer([sys, { role: 'user', content: prefixo }]);
  }
  ch.send('fim', { seq });
  ch.close();
  return undefined;
}, { rate: 150 });

// ---------- ROBUST transcript (2nd layer): the utterance audio → Whisper with the context → revised text ----------
app.post('/api/transcrever', async ({ body }) => {
  const S = sessao(body.sid);
  if ((S.transcricoes = (S.transcricoes || 0) + 1) > LIMITES.transcricoesPorSessao) throw new HttpError(429, 'This tab reached the limit of transcripts. Reload the page.', 'limite_sessao');
  const m = /^data:audio\/wav;base64,([A-Za-z0-9+/=]+)$/.exec(String(body.audio || ''));
  if (!m) throw new HttpError(400, 'Send the utterance audio as WAV.');
  const wav = Buffer.from(m[1], 'base64');
  if (wav.length < 8000) throw new HttpError(400, 'Audio too short.');
  if (wav.length > 1_700_000) throw new HttpError(413, 'Utterance too long for the robust transcript (maximum ~50 s).');
  const ctx = P.normalizarContexto(body.contexto, CONTEXTOS);
  const historico = P.normalizarHistorico(body.historico);
  let r;
  try { r = await transcrever({ wav, ctx, historico, duracao_s: +((wav.length - 44) / 32000).toFixed(1) }); } catch (e) { throw new HttpError(e.status || 502, e.message, e.code || 'stt'); }
  const pedacos = ajustar(r.texto, ctx.termos);
  stats.transcricoes = (stats.transcricoes || 0) + 1; sujo = true;
  return { ok: true, texto: textoFinal(pedacos, {}), bruto: r.texto, ms: r.ms, duracao_s: r.duracao_s };
}, { rate: 90 });

// ---------- 1 tela → OCR no servidor → Jev escolhe as linhas e a ajuda ----------
app.post('/api/tela', async ({ body, jev, ip }) => {
  const S = sessao(body.sid);
  if (S.telas++ >= LIMITES.telasPorSessao) throw new HttpError(429, 'This tab reached the limit of screens read. Reload the page.', 'limite_sessao');
  let buf, exemplo = null;
  if (body.exemplo) {
    exemplo = TELAS.find((t) => t.id === body.exemplo);
    if (!exemplo) throw new HttpError(400, 'Unknown example screen.');
    buf = TELA_BUF[exemplo.id];
  } else {
    const m = /^data:image\/(png|jpeg|webp);base64,([A-Za-z0-9+/=]+)$/.exec(String(body.imagem || ''));
    if (!m) throw new HttpError(400, 'Send the capture as a PNG, JPEG or WebP image.');
    buf = Buffer.from(m[2], 'base64');
    if (buf.length > LIMITES.imagemBytes) throw new HttpError(413, 'Capture is too large. Share a smaller window.');
    if (buf.length < 800) throw new HttpError(400, 'Empty capture.');
  }
  const ctx = P.normalizarContexto(body.contexto, CONTEXTOS);
  const historico = P.normalizarHistorico(body.historico);
  let o;
  try { o = await lerTela(buf); } catch (e) { throw new HttpError(e.status || 500, e.message || 'Could not read the screen.', e.code || 'ocr'); }
  const itens = itensParaJev(o.linhas, LIMITES.linhasJev, LIMITES.ocrChars, o.largura, o.altura);
  let d = { tipo: 'pouco_texto', tipo_p: 1, acao: 'nenhuma', acao_p: 1, vale: 0, rel: {}, escolhidas: [], oferecer: false, idioma: 'portugues', tom: 'objetivo', ligada: null };
  let r = null;
  if (itens.length) {
    const temConversa = historico.length > 0;
    r = await jevEmFila(S, () => jev({ state: P.estadoTela(ctx, itens, historico), questions: P.perguntasTela(ctx, itens, { temConversa }), cache: exemplo ? !simAoVivo(ip) : false }));
    d = P.interpretarTela(r.answers, itens);
  }
  const linhasEscolhidas = itens.filter((it) => d.escolhidas.includes(it.id)).map((it) => it.t);
  S.tela = { hash: o.hash, d, linhas: linhasEscolhidas, remetente: d.remetente || null, at: Date.now() };
  if (linhasEscolhidas.length) aquecer([{ role: 'system', content: P.sistema(ctx) }, { role: 'user', content: P.prefixoTela(linhasEscolhidas, S.tela.remetente) }]);
  stats.telas++; if (r) stats.decisoes += Object.keys(r.answers || {}).length; sujo = true;
  return {
    ok: true, hash: o.hash, exemplo: exemplo ? exemplo.id : null, largura: o.largura, altura: o.altura, ocr_ms: o.ms, ocr_cache: o.cache,
    linhas: o.linhas.map((l) => ({ t: l.t, x: l.x, y: l.y, w: l.w, h: l.h })),
    itens: itens.map((it) => ({ id: it.id, t: it.t, idx: it.idx, onde: it.onde })),
    d, answers: r ? r.answers : {}, n: r ? Object.keys(r.answers || {}).length : 0, latency_ms: r ? r.latency_ms : null, cost: r ? r.cost : 0, _jev: r ? r.debug : undefined,
  };
}, { rate: 30 });

// ---------- copilot actions: the text model writes (free question and ⌘↵ go through Jev first) ----------
const TIPOS = new Set(['responder', 'contornar', 'explicar_termo', 'seguir', 'perguntas', 'resumo', 'email', 'tela', 'livre', 'atalho']);
const DE_CONVERSA = new Set(['responder', 'contornar', 'explicar_termo', 'seguir', 'perguntas', 'resumo', 'email']);

app.post('/api/escrever', async ({ body, jev, sse }) => {
  const sid = String(body.sid || '');
  const S = sessao(sid);
  const tipo = String(body.tipo || '');
  if (!TIPOS.has(tipo)) throw new HttpError(400, 'Unknown action.');
  const ctx = P.normalizarContexto(body.contexto, CONTEXTOS);
  const historico = P.normalizarHistorico(body.historico);
  const seq = seqDe(body.seq);
  const pergunta = limpa(body.pergunta, LIMITES.pergunta + 1);
  if (DE_CONVERSA.has(tipo) && !historico.length) throw new HttpError(400, 'There is no conversation yet. Simulate a meeting, turn on the microphone or type an utterance.', 'sem_conversa');
  if (tipo === 'tela' && !(S.tela && S.tela.hash === body.tela)) throw new HttpError(409, 'Read the screen again: the previous read has expired.', 'tela_expirada');
  if (tipo === 'livre' && pergunta.length < 2) throw new HttpError(400, 'Type a question.');
  if (pergunta.length > LIMITES.pergunta) throw new HttpError(400, `Question too long (maximum ${LIMITES.pergunta} characters).`);
  if (S.escritas++ >= LIMITES.escritasPorSessao) throw new HttpError(429, 'This tab reached the limit of text AI answers. Reload the page.', 'limite_sessao');

  const ch = sse();
  const ctrl = new AbortController();
  ch.onclose = () => ctrl.abort();
  const sys = { role: 'system', content: P.sistema(ctx) };
  const tom = P.TONS[body.tom] ? body.tom : 'objetivo';
  let user, max_tokens, rotulo = tipo;
  const extra = {};
  try {
    if (tipo === 'livre' || tipo === 'atalho') {
      const temTela = !!(S.tela && Date.now() - S.tela.at < 15 * 60e3 && S.tela.linhas.length);
      const tela = temTela ? { tipo: S.tela.d.tipo, idade_s: Math.round((Date.now() - S.tela.at) / 1000), trecho: S.tela.linhas.join(' | ').slice(0, 500) } : null;
      const r = await jevEmFila(S, () => jev({ state: P.estadoRota(ctx, { pergunta, atalho: tipo === 'atalho', tela, historico }), questions: P.perguntasRota({ atalho: tipo === 'atalho', temTela }) }));
      const rota = P.interpretarRota(r.answers, { temTela });
      ch.send('jev', { seq, rota, answers: r.answers, latency_ms: r.latency_ms, cost: r.cost, n: Object.keys(r.answers || {}).length, _jev: r.debug });
      stats.decisoes += Object.keys(r.answers || {}).length;
      if (tipo === 'atalho') {
        if (rota.fonte === 'tela' && temTela) {
          user = P.prefixoTela(S.tela.linhas, S.tela.remetente) + '\n\n' + P.pedidoTela(S.tela.d.acao, { tom: S.tela.d.tom || rota.tom });
          max_tokens = P.LIMITE_TOKENS.tela; rotulo = 'tela'; extra.acao = S.tela.d.acao; extra.hash = S.tela.hash;
        } else if (historico.length) {
          user = P.prefixoConversa(historico) + '\n\n' + P.pedidoConversa('seguir', { tom: rota.tom });
          max_tokens = P.LIMITE_TOKENS.seguir; rotulo = 'seguir';
        } else if (temTela) {
          user = P.prefixoTela(S.tela.linhas, S.tela.remetente) + '\n\n' + P.pedidoTela(S.tela.d.acao, { tom: S.tela.d.tom });
          max_tokens = P.LIMITE_TOKENS.tela; rotulo = 'tela'; extra.acao = S.tela.d.acao; extra.hash = S.tela.hash;
        } else {
          ch.send('llm-erro', { seq, code: 'sem_contexto', mensagem: 'There is no conversation or screen yet. Simulate a meeting, turn on the microphone or open a screen.' });
          ch.send('fim', { seq }); ch.close(); return undefined;
        }
      } else {
        const pedido = P.pedidoLivre(pergunta, rota);
        if (rota.fonte === 'tela' && temTela) user = P.prefixoTela(S.tela.linhas, S.tela.remetente) + '\n\n' + pedido;
        else if (rota.fonte === 'conversa' && historico.length) user = P.prefixoConversa(historico) + '\n\n' + pedido;
        else user = pedido;   // context (already in the system prompt) or general knowledge: the shortest prompt possible
        max_tokens = P.LIMITE_TOKENS.livre[rota.tamanho] || 120;
        extra.fonte = rota.fonte;
      }
    } else if (tipo === 'tela') {
      const acao = P.ACOES_TELA[body.acao] ? body.acao : S.tela.d.acao;
      const conversa = (S.tela.d.ligada ?? 0) >= 0.6 ? historico.slice(-3).map((h) => `${P.rotulo(h.q)}: ${h.t}`) : [];
      user = P.prefixoTela(S.tela.linhas, S.tela.remetente) + '\n\n' + P.pedidoTela(acao, { tom: S.tela.d.tom, conversa });
      max_tokens = P.LIMITE_TOKENS.tela; extra.acao = acao; extra.hash = S.tela.hash;
    } else {
      const fala = ['responder', 'contornar', 'explicar_termo'].includes(tipo) ? limpa(body.fala, LIMITES.fala) : '';
      user = P.prefixoConversa(historico) + '\n\n' + P.pedidoConversa(tipo, {
        tom, fala: fala && fala !== historico[historico.length - 1].t ? fala : null,
        lacunas: lista(body.lacunas, 6, 60), notas: lista(body.notas, 8, 160), outro: limpa(body.outro, 40),
      });
      max_tokens = P.LIMITE_TOKENS[tipo];
    }
    await escreverSSE(ch, { sid, seq, tipo: rotulo, signal: ctrl.signal, max_tokens, temperature: body.variar ? 0.85 : 0.4,
      messages: [sys, { role: 'user', content: user }], extra });
  } catch (e) {
    ch.send('llm-erro', { seq, code: e.code || 'erro', mensagem: e.message || 'Failed.' });
  }
  ch.send('fim', { seq });
  ch.close();
  return undefined;
}, { rate: 40 });

app.start(+(process.env.PORT || 4119));
