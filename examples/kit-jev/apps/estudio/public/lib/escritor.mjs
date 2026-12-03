// "✍️ Write texts with an AI text model": builds the request to the text model (the speech + the Jev decisions) and reads the answer
// as "FIELD: value" lines while it streams in. The reader is tolerant: it accepts the label with or without accents,
// markdown, numbering, quotes, and ignores echoes of the instructions (the model sometimes repeats the request on line 1).
export const LIMITE_TOKENS = 640;

export const CAMPOS = [
  { id: 'titulo', rotulo: 'TITLE', max: 70, desc: 'the main title of the site (short and striking)' },
  { id: 'subtitulo', rotulo: 'SUBTITLE', max: 170, desc: 'the subtitle of the site (one sentence explaining what the business does and for whom)' },
  { id: 'sobre', rotulo: 'ABOUT', max: 330, desc: 'the "about us" paragraph of the site, in the first person plural' },
  { id: 'legenda1', rotulo: 'CAPTION1', max: 240, desc: 'the caption of post 1' },
  { id: 'legenda2', rotulo: 'CAPTION2', max: 240, desc: 'the caption of post 2' },
  { id: 'legenda3', rotulo: 'CAPTION3', max: 240, desc: 'the caption of post 3' },
  { id: 'assunto', rotulo: 'SUBJECT', max: 70, desc: 'the subject line of the marketing email' },
  { id: 'preheader', rotulo: 'PREHEADER', max: 110, desc: 'the email preheader (the line that appears next to the subject)' },
  { id: 'email', rotulo: 'EMAIL', max: 320, desc: 'the opening paragraph of the marketing email' },
  { id: 'anuncio', rotulo: 'AD', max: 48, desc: 'the headline of the display ads' },
  { id: 'slogan', rotulo: 'SLOGAN', max: 60, desc: 'the brand slogan' },
];

const s = (v, max = 160) => String(v == null ? '' : v).replace(/[\r\n]+/g, ' ').replace(/\s+/g, ' ').trim().slice(0, max);

// d = already human-readable decisions (labels), assembled by the page from the Jev choices.
export function montarPrompt(fala, d) {
  const posts = Array.isArray(d.posts) ? d.posts.slice(0, 3).map((p, i) => `${i + 1}) ${s(p && p.formato, 40)} "${s(p && p.gancho, 90)}"`).join('; ') : '';
  const sistema = 'You are an English advertising copywriter. Natural English with perfect spelling, short, concrete sentences that carry the personality of the brand. '
    + 'Do not invent prices, numbers, awards or addresses. Do not use gender markings such as "(a)": prefer neutral sentences. Answer only with the 11 requested lines, each starting with the uppercase label and a colon, no markdown and no explanations.';
  const usuario = [
    `Owner speech (transcript): "${s(fala, 1200)}"`,
    `Business: ${s(d.nome, 60) || 'unnamed'} · ${s(d.segmento, 60)}${d.cidade ? ` · ${s(d.cidade, 50)}` : ''}.`,
    `Jev classifier decisions: personality ${s(d.personalidade, 70)}; audience ${s(d.publico, 50)}; goal ${s(d.objetivo, 60)}; `
      + `price ${s(d.preco, 20)}; differentiator: ${s(d.diferencial, 100)}; site button: ${s(d.cta, 40)}; offer: ${s(d.oferta, 80) || 'none'}; emojis: ${s(d.emojis, 20)}.`,
    posts ? `Instagram carousels: ${posts}.` : '',
    d.email ? `Marketing email: ${s(d.email, 200)}.` : '',
    d.anuncio ? `Display ads: ${s(d.anuncio, 160)}.` : '',
    'Write, in this order (limits in characters):',
    'TITLE: up to 60',
    'SUBTITLE: up to 150',
    'ABOUT: up to 300, in the first person plural',
    'CAPTION1: up to 220, for carousel 1, ending with a call to action',
    'CAPTION2: up to 220, for carousel 2, ending with a call to action',
    'CAPTION3: up to 220, for carousel 3, ending with a call to action',
    'SUBJECT: up to 60, an email subject that makes people want to open it',
    'PREHEADER: up to 100, complements the subject without repeating it',
    `EMAIL: up to 300, the email opening, warm and direct${d.oferta ? ', mentioning the offer' : ''}`,
    'AD: up to 40, banner headline, read in 1 second',
    'SLOGAN: up to 45',
  ].filter(Boolean).join('\n');
  return [{ role: 'system', content: sistema }, { role: 'user', content: usuario }];
}

const semAcento = (t) => t.normalize('NFD').replace(/[\u0300-\u036f]/g, '');
const RE_LINHA = /^\s*(?:[-*•>#]+\s*|\d+[.)]\s*)?[*_"“]*\s*(TITLE|SUBTITLE|ABOUT(?:\s+US)?|CAPTION\s*(?:(?:POST|CAROUSEL)\s*)?[123]|SUBJECT|PRE-?HEADER|E-?MAIL|AD|SLOGAN)\s*[*_"”]*\s*(?:\([^)]*\))?\s*[:：\-–—]\s*(.*)$/i;
const ECO = /(up to\s+\d+\s*(characters)?|first person plural|for (the )?(post|carousel) \d|ending with a call|without a final period|in this order|complements the subject|read in 1 second|makes people want to open)/i;

function campoDe(rotulo) {
  const r = semAcento(rotulo).toUpperCase().replace(/\s+/g, '');
  if (r === 'TITLE') return 'titulo';
  if (r === 'SUBTITLE') return 'subtitulo';
  if (r.startsWith('ABOUT')) return 'sobre';
  if (r.startsWith('CAPTION')) return 'legenda' + r.slice(-1);
  if (r === 'SUBJECT') return 'assunto';
  if (r.startsWith('PRE')) return 'preheader';
  if (r === 'EMAIL' || r === 'E-MAIL') return 'email';
  if (r === 'AD') return 'anuncio';
  if (r === 'SLOGAN') return 'slogan';
  return null;
}
// cuts at the character limit without splitting a word: keeps the last whole word that fits in max, with no trailing
// space or loose punctuation ("…the hot griddle re" → "…the hot griddle"); a single word longer than max takes the plain cut
function cortar(t, max) {
  if (t.length <= max) return t;
  const ini = t.slice(0, max);
  const inteira = /\s/.test(t[max]) ? ini : ini.slice(0, Math.max(0, ini.search(/\s\S*$/)));
  const limpa = inteira.replace(/[\s,;:·/\\|&+*(\[{<«"“'‘\-–—]+$/u, '');
  return limpa || ini;
}
function limparValor(v, id) {
  let t = String(v || '').replace(/\*\*|__/g, '').trim();
  t = t.replace(/^["“”'«»]+|["“”'«»]+$/g, '').trim();
  if (id.startsWith('legenda')) t = t.replace(/\s+\/\s+/g, '\n');
  else t = t.replace(/\s+\/\s+/g, ' ');
  if (id === 'titulo' || id === 'slogan' || id === 'anuncio' || id === 'assunto') t = t.replace(/[.。]+$/, '');
  const c = CAMPOS.find((x) => x.id === id);
  return c ? cortar(t, c.max) : t;
}

// Reads the accumulated text (it may be half written). Returns { campos: {id: value}, atual: id|null }.
// The last occurrence of a field wins (if the model repeats the request and then answers, the answer stays).
export function lerCampos(texto) {
  const campos = {};
  let atual = null;
  const linhas = String(texto || '').split(/\r?\n/);
  for (const linha of linhas) {
    const m = linha.match(RE_LINHA);
    if (m) {
      const id = campoDe(m[1]);
      if (!id) { atual = null; continue; }
      const valor = m[2] || '';
      if (ECO.test(valor) && valor.length < 90) { atual = null; continue; } // echo of the instruction
      campos[id] = limparValor(valor, id);
      atual = id;
    } else if (atual && linha.trim() && (atual === 'email' || atual === 'sobre')) {
      campos[atual] = limparValor(campos[atual] + ' ' + linha.trim(), atual);
    } else if (linha.trim()) {
      atual = null;
    }
  }
  return { campos, atual };
}
