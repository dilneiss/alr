// ROBUST transcript (2nd layer): Whisper on the server (whisper.cpp), with a CONTEXT prompt — an AI/programming glossary,
// the user’s terms and the latest utterances. It arrives ~2–3 s after the utterance; the 1st layer (browser recognition
// + Jev adjustment) keeps serving the instantaneous decisions.
// Measured on KVM8 (26 AI/programming sentences × 2 voices): technical terms right — browser 12%, Whisper without a prompt 44%,
// Whisper com o prompt de contexto 81%.
//   production:      STT_URL=http://stt:8080/inference
//   development:     tunnel  ssh -L 8090:127.0.0.1:8090 root@VPS  → STT_URL=http://127.0.0.1:8090/inference (default)
import { GLOSSARIO } from './public/lib/ajuste.mjs';

const URL_STT = process.env.STT_URL || 'http://127.0.0.1:8090/inference';
const BASE_STT = URL_STT.replace(/\/inference$/, '/');
const MAX_PARALELO = +(process.env.STT_CONCURRENCY || 1);
const TERMOS_BASE = [...new Set(GLOSSARIO.map((g) => g.t))];

let ativos = 0;
const espera = [];
function vez() {
  if (ativos < MAX_PARALELO) { ativos++; return Promise.resolve(); }
  if (espera.length >= 8) return Promise.reject(Object.assign(new Error('Too many utterances in the robust transcript queue.'), { status: 429, code: 'stt_busy' }));
  return new Promise((r) => espera.push(r));
}
function liberar() { const n = espera.shift(); if (n) n(); else ativos--; }

let prontoCache = { at: 0, v: false };
export async function sttPronto() {
  if (Date.now() - prontoCache.at < 10000) return prontoCache.v;
  const ctrl = new AbortController();
  const t = setTimeout(() => ctrl.abort(), 2000);
  let v = false;
  try { const r = await fetch(BASE_STT, { signal: ctrl.signal }); v = r.status < 500; } catch { v = false; } finally { clearTimeout(t); }
  prontoCache = { at: Date.now(), v };
  return v;
}

// Whisper treats the prompt as "the text that came before": the glossary teaches the spelling and the latest utterances give continuity.
export function promptDeContexto(ctx, historico = []) {
  const termos = [...new Set([...(ctx.termos || []), ...TERMOS_BASE])].join(', ');
  const falas = historico.slice(-2).map((h) => h.t).join(' ');
  return `Conversation in English about work, artificial intelligence, automation and programming, with terms such as: ${termos}. ${falas}`.slice(0, 1400);
}

// classic Whisper hallucinations when the slice is silence or noise
const ALUCINACOES = /(subtitles? by the community|amara\.org|thanks? for watching|please subscribe|subscribe|bye,? bye|^\W*(music|laughter|applause)\W*$)/i;

// Whisper repetition loop (at temperature 0 and without a retry it sometimes repeats the same sentence to the end of the
// slice: seen in the e2e, 14× the same question in 11.5 s). The 1st occurrence of each sentence and of each 3+ word
// sequence repeated 3+ times stays, and the total word count does not exceed what fits the duration (~4.5 words/s).
export function semRepeticao(texto, duracao_s = 0) {
  const frases = texto.match(/[^.!?]+(?:[.!?]+|$)/g) || [texto];
  const vistas = new Set();
  // repeated whole, or the opening piece of a sentence already said (the loop usually ends cut off at the end of the slice)
  let t = frases.map((f) => f.trim()).filter((f) => {
    const k = f.toLowerCase().replace(/[^\p{L}\p{N} ]/gu, '').replace(/\s+/g, ' ').trim();
    if (!k || vistas.has(k) || (k.split(' ').length >= 3 && [...vistas].some((v) => v.startsWith(k)))) return false;
    vistas.add(k); return true;
  }).join(' ');
  t = t.replace(/((?:\S+\s+){3,}?)\1{2,}/gu, '$1');
  const max = duracao_s ? Math.ceil(duracao_s * 4.5) + 4 : Infinity;
  const w = t.split(/\s+/).filter(Boolean);
  return (w.length > max ? w.slice(0, max) : w).join(' ');
}

export async function transcrever({ wav, ctx, historico = [], duracao_s = 0 }) {
  await vez();
  const t0 = performance.now();
  try {
    const fd = new FormData();
    fd.append('file', new Blob([wav], { type: 'audio/wav' }), 'fala.wav');
    fd.append('language', 'pt');
    fd.append('response_format', 'json');
    fd.append('temperature', '0');
    fd.append('prompt', promptDeContexto(ctx, historico));
    // sem nova tentativa com temperatura maior (evita os casos de 10 s+). Reduzir o audio_ctx ao tamanho da fala foi
    // measured and REJECTED: 1.3 s median, but the right terms dropped from 81% to 59% and p90 went to 11 s (repetitions).
    fd.append('temperature_inc', '0');
    // a revision that arrives much later no longer helps (the conversation moved on): cap proportional to the utterance (9 s up to 5 s of audio)
    const ctrl = new AbortController();
    let esgotou = false;
    const kill = setTimeout(() => { esgotou = true; ctrl.abort(); }, Math.max(9000, 1800 * duracao_s));
    let r;
    try { r = await fetch(URL_STT, { method: 'POST', body: fd, signal: ctrl.signal }); } catch (e) {
      if (esgotou) throw Object.assign(new Error('The robust transcript took too long; the browser one stays.'), { status: 504, code: 'stt_timeout' });
      prontoCache = { at: 0, v: false };
      throw Object.assign(new Error('The robust transcript is unavailable right now.'), { status: 503, code: 'stt_down' });
    } finally { clearTimeout(kill); }
    if (!r.ok) throw Object.assign(new Error(`The robust transcript answered ${r.status}.`), { status: 502, code: 'stt_error' });
    const j = await r.json().catch(() => ({}));
    let texto = String(j.text || '').replace(/\[[^\]]*\]|\([^)]*\)/g, ' ').replace(/\s+/g, ' ').trim();
    // echo of the prompt (comma-separated term list) or a ghost sentence: discard it
    const virgulas = (texto.match(/,/g) || []).length;
    if (ALUCINACOES.test(texto) || (virgulas >= 8 && texto.split(/\s+/).length < virgulas * 2.2)) texto = '';
    texto = semRepeticao(texto, duracao_s);
    return { texto, ms: Math.round(performance.now() - t0), duracao_s };
  } finally { liberar(); }
}
