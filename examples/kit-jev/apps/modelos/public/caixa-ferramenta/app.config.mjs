// Box that Becomes a Tool — a single text box: as you type, Jev picks the tool and the code does the maths.
// To adapt: replace the options of the "ferramenta" decision, the exchange rates in the context and the drawing of each tool in FERRAMENTAS.

const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const num = (v, d = 2) => Number(v || 0).toLocaleString('en-US', { minimumFractionDigits: d, maximumFractionDigits: d });
const reais = (v) => 'R$ ' + num(v);

// Number words accepted in English and Portuguese requests such as "between four" or "for two".
const EXTENSO = { um: 1, uma: 1, one: 1, dois: 2, duas: 2, two: 2, 'três': 3, tres: 3, three: 3, quatro: 4, four: 4, cinco: 5, five: 5, seis: 6, six: 6, sete: 7, seven: 7, oito: 8, eight: 8, nove: 9, nine: 9, dez: 10, ten: 10, onze: 11, eleven: 11, doze: 12, twelve: 12 };
const EXT = Object.keys(EXTENSO).join('|');

// todos os números do texto, no formato brasileiro ("1.250,50", "12,5", "230"), com a posição e o que vem depois
function numeros(t) {
  const out = [];
  for (const m of t.matchAll(/\d{1,3}(?:\.\d{3})+(?:,\d+)?|\d+(?:[.,]\d+)?/g)) {
    const s = m[0];
    const v = /^\d{1,3}(?:\.\d{3})+(?:,\d+)?$/.test(s) ? parseFloat(s.replace(/\./g, '').replace(',', '.')) : parseFloat(s.replace(',', '.'));
    const depois = t.slice(m.index + s.length, m.index + s.length + 12);
    out.push({ v, i: m.index, pct: /^\s*(?:%|por\s*cento)/i.test(depois), mil: /^\s*mil(?!\p{L})/iu.test(depois) });
  }
  return out;
}
const valorDe = (n) => n.v * (n.mil ? 1000 : 1);

// ---------- visual pieces (HTML with the engine colour variables) ----------
const ICONE = (i) => `<span style="flex:none;width:52px;height:52px;border-radius:15px;display:grid;place-items:center;font-size:27px;background:color-mix(in srgb,var(--mj-acento) 18%,transparent);border:1px solid color-mix(in srgb,var(--mj-acento) 45%,transparent)">${i}</span>`;
const ROTULO = (t) => `<div style="font:650 11px/1 var(--mj-mono);letter-spacing:.08em;text-transform:uppercase;color:var(--mj-acento);margin:4px 0 8px">${t}</div>`;
const GRANDE = (t, extra = '') => `<div style="font:800 clamp(26px,6.5vw,38px)/1.05 var(--mj-mono);letter-spacing:-.02em;color:var(--mj-texto);overflow-wrap:anywhere">${t}${extra ? `<span style="font:500 14px/1 var(--mj-f);color:var(--mj-mudo);margin-left:8px;letter-spacing:0">${extra}</span>` : ''}</div>`;
const LINHA = (t) => `<div style="margin-top:6px;font-size:13.5px;color:var(--mj-mudo)">${t}</div>`;
const DICA = (t) => `<div style="margin-top:12px;font-size:12.5px;color:var(--mj-dim)">${t}</div>`;
const cartao = (icone, titulo, corpo, rodape = '') => `<div style="display:flex;gap:14px;align-items:flex-start">${ICONE(icone)}<div style="min-width:0;flex:1">${ROTULO(titulo)}${corpo}</div></div>${rodape ? DICA(rodape) : ''}`;

// ---------- leitura do texto (regex) e desenho de cada ferramenta ----------
function pessoasDe(t) {
  const m = t.match(new RegExp(`(\\d+|${EXT})\\s*(?:pessoas?|amig[oa]s?|cabeças?|partes?|people|persons?|friends?|folks?|parts?|ways?)`, 'iu'))
    || t.match(new RegExp(`(?:entre|em|por|pra|para|com|between|among|by|for|with)\\s+(?:n[óo]s\\s+|the\\s+|us\\s+)?(?:os\\s+|as\\s+)?(\\d+|${EXT})(?![\\p{L}\\d%]|[.,]\\d)`, 'iu'));
  if (!m) return null;
  const s = m[1].toLowerCase();
  return { v: EXTENSO[s] ?? parseInt(s, 10), i: m.index + m[0].lastIndexOf(m[1]) };
}

function duracaoDe(t) {
  const x = t.toLowerCase();
  let seg = 0;
  const h = x.match(/(\d+(?:[.,]\d+)?)\s*(?:horas?|hrs?|h|hours?)(?!\p{L})\s*(?:(?:e|and)\s*)?(\d{1,2})?/u);
  if (h) seg += parseFloat(h[1].replace(',', '.')) * 3600 + (h[2] ? +h[2] * 60 : 0);
  const m = x.match(/(\d+)\s*(?:minutos?|mins?|m|minutes?)(?!\p{L})/u);
  if (m && !(h && h[2])) seg += +m[1] * 60;
  const s = x.match(/(\d+)\s*(?:segundos?|seg|s|seconds?|secs?)(?!\p{L})/u);
  if (s) seg += +s[1];
  if (!seg && /meia\s+hora|half\s+(?:an\s+)?hour/.test(x)) seg = 1800;
  if (!seg && /uma\s+hora|(?<!half\s)(?<!half\s)(?<!half\s)an\s+hour/.test(x)) seg = 3600;
  if (/hora\s+e\s+meia|hour\s+and\s+a\s+half/.test(x)) seg += 1800;
  if (!seg && /pomodoro/.test(x)) seg = 1500;
  return Math.round(seg);
}

const DIAS = ['domingo', 'segunda', 'terça', 'quarta', 'quinta', 'sexta', 'sábado'];
const DIAS_EN = ['sunday', 'monday', 'tuesday', 'wednesday', 'thursday', 'friday', 'saturday'];
function quandoDe(t) {
  const x = t.toLowerCase();
  const agora = new Date();
  let dia = null, rotulo = '';
  const soma = (n) => { const d = new Date(agora); d.setDate(d.getDate() + n); return d; };
  if (/depois\s+de\s+amanh[ãa]|day\s+after\s+tomorrow/.test(x)) { dia = soma(2); rotulo = 'day after tomorrow'; }
  else if (/amanh[ãa]|tomorrow/.test(x)) { dia = soma(1); rotulo = 'tomorrow'; }
  else if (/(?<!\p{L})(?:hoje|hj|today)(?!\p{L})/u.test(x)) { dia = agora; rotulo = 'today'; }
  else {
    const w = DIAS.findIndex((d) => x.includes(d) || x.includes(d.replace('ç', 'c').replace('á', 'a')));
    if (w >= 0) { dia = soma(((w - agora.getDay() + 7) % 7) || 7); rotulo = DIAS[w]; }
    else {
      const we = DIAS_EN.findIndex((d) => new RegExp(`\\b${d}\\b`).test(x));
      if (we >= 0) { dia = soma(((we - agora.getDay() + 7) % 7) || 7); rotulo = DIAS_EN[we]; }
    }
    const dm = x.match(/dia\s+(\d{1,2})(?!\d)/);
    if (dm) { dia = new Date(agora.getFullYear(), agora.getMonth() + (+dm[1] < agora.getDate() ? 1 : 0), +dm[1]); rotulo = 'day ' + dm[1]; }
  }
  let hh = null, mm = 0;
  const h1 = x.match(/(\d{1,2})\s*(?:h|:)\s*(\d{2})?(?![\p{L}\d])/u) || x.match(/(?:às|as|at)\s+(\d{1,2})(?::(\d{2}))?(?!\d)/);
  if (h1) { hh = +h1[1]; mm = h1[2] ? +h1[2] : 0; }
  else {
    const h2 = x.match(/(\d{1,2})\s+d[ae]\s+(?:manh[ãa]|tarde|noite)/) || x.match(/(\d{1,2})\s*(am|pm)(?!\p{L})/u) || x.match(/(\d{1,2})\s+in\s+the\s+(?:morning|afternoon|evening)/);
    if (h2) { hh = +h2[1]; if (/pm/i.test(h2[2] || '') && hh < 12) hh += 12; }
  }
  if (/meio[- ]dia|\bnoon\b|\bmidday\b/.test(x)) hh = 12;
  if (hh != null && hh < 12 && /tarde|noite|afternoon|evening/.test(x)) hh += 12;
  const data = dia ? dia.toLocaleDateString('en-US', { weekday: 'short', day: '2-digit', month: '2-digit' }).replace(',', '') : '';
  return { rotulo, data, hora: hh != null && hh < 24 ? `${String(hh).padStart(2, '0')}:${String(mm).padStart(2, '0')}` : '' };
}

function tarefaDe(t) {
  const s = t
    .replace(/^\s*(?:me\s+)?(?:lembr(?:ar|e|a|ete)(?:-me)?|n[ãa]o\s+(?:posso\s+)?esquecer)\s*(?:de|que|da|do|:)?\s*/iu, '')
    .replace(/^\s*(?:please\s+)?(?:remind\s+me(?:\s+to)?|remember\s+to|don'?t\s+(?:let\s+me\s+)?forget\s+to|don'?t\s+forget\s+to)\s*/iu, '')
    .replace(/depois\s+de\s+amanh[ãa]|amanh[ãa]|day\s+after\s+tomorrow|tomorrow|(?<!\p{L})(?:hoje|hj|today)(?!\p{L})/giu, '')
    .replace(/(?:n[ao]\s+|nesta\s+|neste\s+|pr[óo]xim[ao]\s+)?(?:segunda|terça|terca|quarta|quinta|sexta|sábado|sabado|domingo)(?:-feira)?/giu, '')
    .replace(/\b(?:sunday|monday|tuesday|wednesday|thursday|friday|saturday)\b/giu, '')
    .replace(/(?:às|as|at)\s+\d{1,2}(?::\d{2})?\s*(?:h(?:oras?)?|am|pm)?/giu, '')
    .replace(/\d{1,2}\s*(?:h|:)\s*\d{0,2}(?![\p{L}\d])/giu, '')
    .replace(/\b\d{1,2}\s*(?:am|pm)\b/giu, '')
    .replace(/(?:\d{1,2}\s+)?d[ae]\s+(?:manh[ãa]|tarde|noite)|meio[- ]dia|dia\s+\d{1,2}|\bnoon\b|\bin\s+the\s+(?:morning|afternoon|evening)\b/giu, '')
    .replace(/\s{2,}/g, ' ').replace(/^[\s,.;:-]+|[\s,.;:-]+$/g, '').trim();
  return s ? s.charAt(0).toUpperCase() + s.slice(1) : '';
}

const MOEDAS = {
  real: { nome: 'Brazilian real', simbolo: 'R$', bandeira: '🇧🇷' },
  dolar: { nome: 'Dollar', simbolo: 'US$', bandeira: '🇺🇸' },
  euro: { nome: 'Euro', simbolo: '€', bandeira: '🇪🇺' },
  libra: { nome: 'Pound', simbolo: '£', bandeira: '🇬🇧' },
};
function moedasDe(t) {
  const achadas = [];
  for (const m of t.matchAll(/us\$|r\$|€|£|(?<!\p{L})(?:usd|eur|gbp|brl|d[óo]lar(?:es)?|dollars?|bucks?|euros?|libras?|pounds?|reais|real)(?!\p{L})/giu)) {
    const s = m[0].toLowerCase();
    const id = /us\$|usd|d[óo]lar|dollar|bucks?/.test(s) ? 'dolar' : /€|eur|euro/.test(s) ? 'euro' : /£|gbp|libra|pound/.test(s) ? 'libra' : 'real';
    if (!achadas.length || achadas[achadas.length - 1] !== id) achadas.push(id);
  }
  return achadas;
}

const EMOJI_ITEM = { pão: '🥖', pao: '🥖', bread: '🥖', leite: '🥛', milk: '🥛', café: '☕', cafe: '☕', coffee: '☕', banana: '🍌', ovo: '🥚', ovos: '🥚', egg: '🥚', eggs: '🥚', arroz: '🍚', rice: '🍚', feijão: '🫘', feijao: '🫘', beans: '🫘', tomate: '🍅', tomato: '🍅', queijo: '🧀', cheese: '🧀', maçã: '🍎', maca: '🍎', apple: '🍎', carne: '🥩', meat: '🥩', frango: '🍗', chicken: '🍗', sabão: '🧼', sabao: '🧼', soap: '🧼', detergente: '🧴', detergent: '🧴', papel: '🧻', paper: '🧻', água: '💧', agua: '💧', water: '💧', cerveja: '🍺', beer: '🍺', vinho: '🍷', wine: '🍷', batata: '🥔', potato: '🥔', cebola: '🧅', onion: '🧅', alho: '🧄', garlic: '🧄', manteiga: '🧈', butter: '🧈', chocolate: '🍫', limão: '🍋', limao: '🍋', lemon: '🍋', uva: '🍇', grape: '🍇', morango: '🍓', strawberry: '🍓', abacate: '🥑', avocado: '🥑', cenoura: '🥕', carrot: '🥕', alface: '🥬', lettuce: '🥬', peixe: '🐟', fish: '🐟', iogurte: '🥛', yogurt: '🥛', açúcar: '🍬', acucar: '🍬', sugar: '🍬', biscoito: '🍪', cookie: '🍪', pizza: '🍕', macarrão: '🍝', macarrao: '🍝', pasta: '🍝' };
function itensDe(t) {
  return t
    .replace(/^\s*(?:(?:i\s+(?:need|have)\s+to\s+|i\s+want\s+to\s+|please\s+)?(?:buy|get|pick\s+up|grab|bring|restock|add|shopping\s+list)\s*:?\s*|(?:preciso\s+(?:de\s+)?|tenho\s+que\s+|vou\s+)?(?:comprar|compra|pegar|trazer|levar|repor|lista(?:\s+de\s+compras)?\s*:?|acabou\s+(?:o|a|os|as)?))\s*/iu, '')
    .split(/\s*(?:,|;|\n|\s+e\s+|\s+and\s+|\s+\+\s+)\s*/u)
    .map((s) => s.replace(/^(?:o|a|os|as|um|uma|uns|umas|the|some)\s+/iu, '').replace(/[.!?]+$/, '').trim())
    .filter(Boolean).slice(0, 12)
    .map((s) => s.charAt(0).toUpperCase() + s.slice(1));
}

const FERRAMENTAS = {
  divisor_conta(t) {
    const p = pessoasDe(t);
    const ns = numeros(t);
    const taxa = ns.find((n) => n.pct);
    const valores = ns.filter((n) => !n.pct && (!p || n.i !== p.i)).map(valorDe);
    const total = valores.length ? Math.max(...valores) : 0;
    if (!total) return cartao('🧾', 'Bill splitter', LINHA('What is the bill amount?'), 'Example: “split 230 between 4”.');
    if (!p || !p.v) return cartao('🧾', 'Bill splitter', GRANDE(reais(total)) + LINHA('Between how many people?'), 'Example: “split 230 between 4”.');
    const conta = taxa ? total * (1 + taxa.v / 100) : total;
    const cada = Math.floor((conta / p.v) * 100) / 100;
    const sobra = Math.round((conta - cada * p.v) * 100) / 100;
    const n = Math.min(p.v, 8);
    const pessoas = Array.from({ length: n }, (_, i) => `<span class="mj-chip" style="font-family:var(--mj-mono)">👤 ${reais(i === 0 && sobra ? cada + sobra : cada)}</span>`).join('') + (p.v > n ? `<span class="mj-chip">+${p.v - n}</span>` : '');
    return cartao('🧾', 'Bill splitter',
      GRANDE(reais(cada), 'per person')
      + LINHA(`${reais(total)}${taxa ? ` + ${num(taxa.v, 0)}% = <b>${reais(conta)}</b>` : ''} ÷ ${p.v} ${p.v === 1 ? 'person' : 'people'}`)
      + `<div style="display:flex;gap:6px;flex-wrap:wrap;margin-top:12px">${pessoas}</div>`,
      sobra ? `To close the bill, one person pays ${reais(cada + sobra)}.` : 'The bill closes exactly, with no cent left over.');
  },

  cronometro(t) {
    const seg = duracaoDe(t);
    if (!seg) return cartao('⏱️', 'Timer', GRANDE('00:00') + LINHA('How long? E.g.: “25 min de foco”.'));
    const h = Math.floor(seg / 3600), m = Math.floor((seg % 3600) / 60), s = seg % 60;
    const relogio = h ? `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}` : `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
    const x = t.toLowerCase();
    const tipo = /foco|pomodoro|estud|concentr|trabalh|focus|study|work/.test(x) ? 'Focus' : /forno|bolo|assar|cozinh|ovo|miojo|arroz|cook|bake|oven|pasta|rice|egg/.test(x) ? 'Cooking' : /pausa|descanso|intervalo|cochilo|break|rest|nap/.test(x) ? 'Break' : /treino|prancha|corrida|exerc|workout|run|plank|exercise/.test(x) ? 'Workout' : 'Timer';
    const acesas = Math.min(60, Math.ceil(seg / 60));
    let marcas = '';
    for (let i = 0; i < 60; i++) {
      const a = (i / 60) * 2 * Math.PI - Math.PI / 2;
      const r1 = i % 5 === 0 ? 39 : 43;
      marcas += `<line x1="${(60 + r1 * Math.cos(a)).toFixed(1)}" y1="${(60 + r1 * Math.sin(a)).toFixed(1)}" x2="${(60 + 49 * Math.cos(a)).toFixed(1)}" y2="${(60 + 49 * Math.sin(a)).toFixed(1)}" style="stroke:${i < acesas ? 'var(--mj-acento)' : 'var(--mj-borda2)'};stroke-width:${i % 5 === 0 ? 2.6 : 1.5};stroke-linecap:round"/>`;
    }
    const fim = new Date(Date.now() + seg * 1000).toLocaleTimeString('en-US', { hour: '2-digit', minute: '2-digit' });
    const falado = seg < 60 ? `${s} seconds` : h ? `${h} h${m ? ` ${m} min` : ''}` : `${m} min${s ? ` ${s} s` : ''}`;
    const mostrador = `<svg viewBox="0 0 120 120" width="138" height="138" role="img" aria-label="Timer of ${relogio}" style="flex:none">${marcas}<text x="60" y="${relogio.length > 5 ? 65 : 67}" text-anchor="middle" style="font:800 ${relogio.length > 5 ? 17 : 22}px var(--mj-mono);fill:var(--mj-texto)">${relogio}</text></svg>`;
    return `<div style="display:flex;gap:16px;align-items:center;flex-wrap:wrap">${mostrador}<div style="min-width:0;flex:1">${ROTULO('⏱️ Timer')}<div style="font:750 22px/1.2 var(--mj-f)">${tipo}</div>${LINHA(`${falado} · if it starts now, it ends at <b>${fim}</b>`)}${LINHA(acesas >= 60 ? 'each lit mark = 1 minute (more than 1 hour)' : `each lit mark = 1 minute · ${acesas} of 60`)}</div></div>`;
  },

  lembrete(t) {
    const q = quandoDe(t);
    const tarefa = tarefaDe(t) || 'Reminder';
    const chips = [q.rotulo && `<span class="mj-chip acento">📅 ${esc(q.rotulo)}${q.data && q.rotulo !== 'today' ? ` · ${esc(q.data)}` : ''}</span>`, q.hora && `<span class="mj-chip acento">⏰ ${q.hora}</span>`].filter(Boolean).join('');
    return `${ROTULO('🔔 Reminder')}<div style="padding:13px 15px;border-radius:16px;background:var(--mj-bg2);border:1px solid var(--mj-borda2);box-shadow:var(--mj-sombra)">
      <div style="display:flex;gap:8px;align-items:center;font-size:12px;color:var(--mj-dim)"><span>🔔 Reminders</span><span style="margin-left:auto">now</span></div>
      <div style="font:700 18px/1.3 var(--mj-f);margin-top:6px;color:var(--mj-texto)">${esc(tarefa)}</div>
      <div style="display:flex;gap:6px;flex-wrap:wrap;margin-top:9px">${chips || '<span class="mj-chip medio">⏰ when? say the day or the time</span>'}</div></div>`;
  },

  conversor_moeda(t, ctx) {
    const cambio = (ctx && ctx.cambio_em_reais) || {};
    const ns = numeros(t).filter((n) => !n.pct);
    const valor = ns.length ? valorDe(ns[0]) : 0;
    const ms = moedasDe(t);
    const de = ms[0] || 'dolar';
    const para = ms.find((x) => x !== de) || (de === 'real' ? 'dolar' : 'real');
    const taxa = (id) => (id === 'real' ? 1 : cambio[id] || 0);
    if (!taxa(de) || !taxa(para)) return cartao('💱', 'Currency converter', LINHA('That currency is not in the example exchange table.'));
    const res = valor * taxa(de) / taxa(para);
    const caixa = (id, v, forte) => `<div style="padding:12px;border-radius:13px;min-width:0;background:${forte ? 'color-mix(in srgb,var(--mj-acento) 14%,var(--mj-bg2))' : 'var(--mj-bg2)'};border:1px solid ${forte ? 'color-mix(in srgb,var(--mj-acento) 45%,transparent)' : 'var(--mj-borda)'}">
      <div style="font-size:12px;color:var(--mj-mudo)">${MOEDAS[id].bandeira} ${MOEDAS[id].nome}</div>
      <div style="font:800 ${forte ? 26 : 22}px/1.15 var(--mj-mono);margin-top:4px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${MOEDAS[id].simbolo} ${num(v)}</div></div>`;
    const ref = de === 'real' ? para : de;
    return `${ROTULO('💱 Currency converter')}<div style="display:grid;grid-template-columns:minmax(0,1fr) auto minmax(0,1fr);gap:10px;align-items:center">${caixa(de, valor, false)}<span style="font-size:22px;color:var(--mj-acento)">→</span>${caixa(para, res, true)}</div>${DICA(`Fixed rate of the example: 1 ${MOEDAS[ref].simbolo} = R$ ${num(taxa(ref))}. In a real app, the code fetches the rate of the day.`)}`;
  },

  porcentagem(t) {
    const ns = numeros(t);
    const p = ns.find((n) => n.pct);
    const outros = ns.filter((n) => !n.pct).map(valorDe);
    const base = outros.length ? Math.max(...outros) : 0;
    if (!p || !base) return cartao('%', 'Percentage', LINHA('Say the percentage and the value: “15% off 480”.'));
    const parte = base * p.v / 100;
    const x = t.toLowerCase();
    const modo = /desconto|off|abatimento|tirar|menos|abaixo|discount|less/.test(x) ? 'desconto' : /aumento|reajuste|acr[ée]scimo|juros|a\s+mais|subir|increase|raise|interest|more/.test(x) ? 'aumento' : '';
    const largura = Math.max(2, Math.min(100, p.v));
    return cartao('%', 'Percentage',
      GRANDE(reais(parte)) + LINHA(`${num(p.v, p.v % 1 ? 1 : 0)}% of ${reais(base)}`)
      + `<div style="height:10px;border-radius:99px;background:var(--mj-card2);margin-top:12px;overflow:hidden"><span style="display:block;height:100%;width:${largura}%;border-radius:99px;background:linear-gradient(90deg,var(--mj-acento),var(--mj-acento2))"></span></div>`
      + (modo ? `<div style="margin-top:12px;font-size:15px">${modo === 'desconto' ? 'Price with the discount' : 'Value with the increase'}: <b style="font:800 20px var(--mj-mono);color:var(--mj-acento)">${reais(modo === 'desconto' ? base - parte : base + parte)}</b></div>` : ''));
  },

  lista_compras(t) {
    const itens = itensDe(t);
    if (!itens.length) return cartao('🛒', 'Shopping list', LINHA('Write the items separated by commas.'));
    const li = itens.map((s) => {
      const e = EMOJI_ITEM[s.toLowerCase().split(/\s+/).find((w) => EMOJI_ITEM[w]) || ''] || '•';
      return `<label style="display:flex;align-items:center;gap:9px;padding:7px 10px;border-radius:10px;background:var(--mj-card);font-size:14.5px;cursor:pointer"><input type="checkbox" style="width:17px;height:17px;accent-color:var(--mj-acento)"><span>${e}</span><span>${esc(s)}</span></label>`;
    }).join('');
    return `${ROTULO(`🛒 Shopping list · ${itens.length} ${itens.length === 1 ? 'item' : 'items'}`)}<div style="display:grid;grid-template-columns:repeat(auto-fill,minmax(150px,1fr));gap:6px">${li}</div>${DICA('The boxes work: tick what is already in the trolley.')}`;
  },

  nenhuma() {
    const ex = ['split 230 between 4', '25 min focus', '100 dollars to euros', '15% of 480'].map((s) => `<span class="mj-chip">${s}</span>`).join('');
    return cartao('💬', 'Text only', LINHA('No tool fits this, so the box stays as it is.') + `<div style="display:flex;gap:6px;flex-wrap:wrap;margin-top:10px">${ex}</div>`);
  },
};

export default {
  id: 'caixa-ferramenta',
  titulo: 'A Box That Becomes a Tool',
  emoji: '🧰',
  categoria: 'imediata',
  ordem: 1,
  resumo: 'One text box: "split 230 between 4" becomes a bill splitter, "25 min of focus" becomes a timer, "100 dollars in euros" becomes a converter.',
  descricao: 'On every typing pause Jev decides which tool the sentence asks for, among seven fixed options (including "none"), in under half a second. The maths is handled by code: Jev picks the tool, and code reads the numbers and draws the result.',
  marcas: ['instant', 'closed list'],
  motor: 'aovivo',
  tema: { acento: '#facc15', acento2: '#fb923c' },
  origem: 'community: Shapeshift (a text box that changes shape)',

  contexto: {
    produto: 'single text box of a personal productivity app: the person writes the way they want and the box becomes the right tool',
    ferramentas: 'bill splitter, timer, reminder, currency converter, percentage and shopping list',
    cambio_em_reais: { dolar: 5.42, euro: 5.87, libra: 6.95 },
  },

  aovivo: {
    skin: 'caixa',
    janela: 'Magic box',
    rotulo: 'Text box',
    placeholder: 'Write anything: “split 230 between 4”, “25 min focus”, “buy bread and milk”…',
    dica: 'Jev picks the tool; the code reads the numbers.',
    minimo: 4,
    velocidade: 1,
    pausa: 3300,
  },

  decisoes: [
    {
      id: 'ferramenta', tipo: 'choice', papel: 'destaque', titulo: 'Tool',
      pergunta: 'Which tool does the typed text ask for? Decide by the intent, even with slang or half a sentence. Rules: split an amount between people → divisor_conta; count a time from now → cronometro; remember something on a set day or time → lembrete; convert an amount between currencies → conversor_moeda; work out a percentage, discount, interest or increase → porcentagem; items to buy → lista_compras; none of these → nenhuma.',
      opcoes: [
        { id: 'lembrete', rotulo: 'Reminder', icone: '🔔', desc: 'remember a task on a set day or time; accepts natural English and Portuguese date and time phrases' },
        { id: 'divisor_conta', rotulo: 'Bill splitter', icone: '🧾', desc: 'split a bill or amount between people; understands common English and Portuguese wording' },
        { id: 'conversor_moeda', rotulo: 'Currency converter', icone: '💱', desc: 'convert an amount from one currency to another: dollar, euro, pound, real' },
        { id: 'cronometro', rotulo: 'Timer', icone: '⏱️', desc: 'count a time from now; accepts focus sessions, Pomodoro, and cooking times in English or Portuguese' },
        { id: 'lista_compras', rotulo: 'Shopping list', icone: '🛒', desc: 'items to buy at the market or pharmacy; recognizes common English and Portuguese item names' },
        { id: 'porcentagem', rotulo: 'Percentage', icone: '%', desc: 'work out a percentage of an amount: discount, interest, or increase' },
        { id: 'nenhuma', rotulo: 'Text only', icone: '💬', desc: 'chat, loose note or request that none of the tools solves' },
      ],
    },
  ],

  render(r, texto, ctx) {
    const a = r.respostas && r.respostas.ferramenta;
    if (!a) return '';
    const desenhar = FERRAMENTAS[a.choice] || FERRAMENTAS.nenhuma;
    const conf = (a.probabilities || {})[a.choice] ?? 0;
    const duvida = conf < 0.6 ? `<div style="margin-bottom:12px"><span class="mj-chip medio">🤔 guess at ${Math.round(conf * 100)}% confidence: keep writing</span></div>` : '';
    return `<div class="mj-widget mj-painel-box" style="padding:18px;background:linear-gradient(160deg,color-mix(in srgb,var(--mj-acento) 12%,var(--mj-bg2)),var(--mj-bg2) 65%);border-color:color-mix(in srgb,var(--mj-acento) 32%,transparent)">${duvida}<div style="animation:mj-entra .35s var(--mj-ease)">${desenhar(texto, ctx || {})}</div></div>`;
  },

  exemplos: [
    { titulo: 'Split the bill', texto: 'split 230 between 4', esperado: { ferramenta: 'divisor_conta' } },
    { titulo: 'Focus', texto: '25 min focus', esperado: { ferramenta: 'cronometro' } },
    { titulo: 'Remember', texto: 'remind me to call mom tomorrow at 10am', esperado: { ferramenta: 'lembrete' } },
    { titulo: 'Discount', texto: '15% off 480', esperado: { ferramenta: 'porcentagem' } },
    { titulo: 'Dollar', texto: '100 dollars to euros', esperado: { ferramenta: 'conversor_moeda' } },
    { titulo: 'Market', texto: 'buy bread, milk, coffee and banana', esperado: { ferramenta: 'lista_compras' } },
  ],
};
