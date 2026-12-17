// Living City — simulation core (no network, no I/O). Used by server.mjs.
// The world advances hour by hour. Every hour, ALL residents decide in a single call to Jev:
// `state` carries the city (hour, day, weather, events) + each resident's compact card,
// and there is one `choice` question per resident. Each resident's options are already filtered by the
// world rules (closed venue, no money, underage at the bar…) — Jev chooses among what is possible.

export const DIAS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
const DIAS_SET = {
  'seg-sex': [1, 2, 3, 4, 5], 'seg-sab': [1, 2, 3, 4, 5, 6], 'ter-dom': [2, 3, 4, 5, 6, 0],
  'qua-dom': [3, 4, 5, 6, 0], todos: [0, 1, 2, 3, 4, 5, 6], dom: [0],
};
const DIAS_TXT = { 'seg-sex': 'Mon to Fri', 'seg-sab': 'Mon to Sat', 'ter-dom': 'Tue to Sun', 'qua-dom': 'Wed to Sun' };
const START_WEEKDAY = 5; // t = 0 is Friday, 00:00 of day 1 (a new world is born on a Friday morning)

// ---------------------------------------------------------------- venues
// `ate` may pass 24 (the bar closes at 3am the next day). `feriado` = closed on holidays.
export const LUGARES = {
  casa: { nome: 'Home', emoji: '🏠' },
  escritorio: { nome: 'Office', emoji: '🏢', horario: [{ dias: 'seg-sex', de: 7, ate: 20 }], feriado: true },
  fabrica: { nome: 'Factory', emoji: '🏭', horario: [{ dias: 'seg-sab', de: 5, ate: 23 }], feriado: true },
  escola: { nome: 'School', emoji: '🏫', horario: [{ dias: 'seg-sex', de: 6, ate: 19 }], feriado: true },
  hospital: { nome: 'Hospital', emoji: '🏥' },
  restaurante: { nome: 'Restaurant', emoji: '🍝', horario: [{ dias: 'ter-dom', de: 10, ate: 24 }] },
  cafe: { nome: 'Cafe', emoji: '☕', horario: [{ dias: 'todos', de: 6, ate: 19 }] },
  mercado: { nome: 'Market', emoji: '🛒', horario: [{ dias: 'seg-sab', de: 7, ate: 22 }, { dias: 'dom', de: 8, ate: 14 }] },
  praca: { nome: 'Square', emoji: '⛲' },
  academia: { nome: 'Gym', emoji: '🏋️', horario: [{ dias: 'seg-sab', de: 5, ate: 23 }, { dias: 'dom', de: 8, ate: 14 }] },
  bar: { nome: 'Bar', emoji: '🍺', horario: [{ dias: 'ter-dom', de: 17, ate: 27 }] },
  parque: { nome: 'Park', emoji: '🌳' },
};
export const ORDEM_LUGARES = ['casa', 'escritorio', 'fabrica', 'escola', 'hospital', 'restaurante', 'cafe', 'mercado', 'praca', 'academia', 'bar', 'parque'];

// ---------------------------------------------------------------- activities
// d = change per hour (hunger up = more hungry; the rest up = better). `$` = cost in BRL.
export const ATIVIDADES = {
  dormir: { emoji: '😴', label: 'Sleep', lugar: 'casa', agora: 'sleeping', d: { fome: 2, energia: 14, social: 0, diversao: 0, saude: 1 } },
  trabalhar: { emoji: '💼', label: 'Work', lugar: 'trabalho', agora: 'working', d: { fome: 6, energia: -7, social: 2, diversao: -4, saude: 0 } },
  comer_no_restaurante: { emoji: '🍝', label: 'Eat at the restaurant', lugar: 'restaurante', agora: 'eating at the restaurant', d: { fome: -55, energia: -1, social: 10, diversao: 8, saude: 0 } },
  cozinhar_em_casa: { emoji: '🍳', label: 'Cook at home', lugar: 'casa', agora: 'cooking and eating at home', d: { fome: -45, energia: -3, social: -2, diversao: 2, saude: 1 } },
  fazer_compras: { emoji: '🛒', label: 'Go shopping', lugar: 'mercado', agora: 'shopping at the market', d: { fome: 5, energia: -4, social: 3, diversao: 2, saude: 0 } },
  socializar_na_praca: { emoji: '💬', label: 'Socialize in the square', lugar: 'praca', agora: 'in the square with other people', d: { fome: 5, energia: -3, social: 22, diversao: 12, saude: 0 } },
  tomar_cafe: { emoji: '☕', label: 'Have coffee', lugar: 'cafe', agora: 'having coffee at the cafe', d: { fome: -15, energia: 12, social: 8, diversao: 4, saude: 0 } },
  treinar_na_academia: { emoji: '🏋️', label: 'Work out at the gym', lugar: 'academia', agora: 'working out at the gym', d: { fome: 9, energia: -12, social: 4, diversao: 8, saude: 5 } },
  ir_ao_bar: { emoji: '🍺', label: 'Go to the bar', lugar: 'bar', agora: 'at the bar', d: { fome: -5, energia: -6, social: 20, diversao: 24, saude: -3 } },
  ir_ao_medico: { emoji: '🩺', label: 'See a doctor', lugar: 'hospital', agora: 'at the doctor', d: { fome: 5, energia: -3, social: 1, diversao: -4, saude: 35 } },
  descansar_em_casa: { emoji: '🛋️', label: 'Rest at home', lugar: 'casa', agora: 'resting at home', d: { fome: 5, energia: 7, social: -3, diversao: 6, saude: 1 } },
  passear_no_parque: { emoji: '🌳', label: 'Walk in the park', lugar: 'parque', agora: 'walking in the park', d: { fome: 5, energia: -3, social: 6, diversao: 10, saude: 3 } },
};
export const ORDEM_ATIVIDADES = Object.keys(ATIVIDADES);
const AO_AR_LIVRE = new Set(['praca', 'parque']);
const COMER = new Set(['comer_no_restaurante', 'cozinhar_em_casa']); // refeição de verdade (café e bar só enganam a fome)
const DESPENSA_MAX = 12;
const PRECO = { restaurante: 45, restaurante_desconto: 22, cafe: 12, mercado: 60, academia: 10, bar: 50 };

// ---------------------------------------------------------------- events (God Mode)
export const EVENTOS = {
  show: { emoji: '🎸', titulo: 'Free concert in the square', dur: 4, lugar: 'praca', estado: (ate) => `🎸 FREE LIVE MUSIC CONCERT in the square, happening now (until ${ate}). Everyone is invited.` },
  tempestade: { emoji: '⛈️', titulo: 'Storm', dur: 5, lugar: null, estado: (ate) => `⛈️ STRONG STORM with lightning and wind (until ${ate}). Dangerous to stay outside or in the open.` },
  desconto: { emoji: '🍝', titulo: 'Restaurant 50% off', dur: 5, lugar: 'restaurante', estado: (ate) => `🍝 PROMO: restaurant 50% off the whole menu (R$ ${PRECO.restaurante_desconto} instead of R$ ${PRECO.restaurante}, until ${ate}).` },
  gripe: { emoji: '🤒', titulo: 'Flu outbreak', dur: 12, lugar: 'hospital', estado: (ate) => `🤒 FLU OUTBREAK in the city: many residents with fever (health alert until ${ate}). The hospital treats for free.` },
  folga: { emoji: '🏭', titulo: 'Factory gives a day off', dur: 24, lugar: 'fabrica', estado: (ate) => `🏭 The factory gave all workers a DAY OFF and is closed (until ${ate}).` },
  feriado: { emoji: '🎉', titulo: 'Public holiday', dur: 24, lugar: null, estado: (ate) => `🎉 PUBLIC HOLIDAY in the city (until ${ate}): office, school and factory closed.` },
  livre: { emoji: '📣', titulo: 'Custom event', dur: 4, lugar: null },
};

// ---------------------------------------------------------------- utilidades
const clamp = (v, a = 0, b = 100) => Math.max(a, Math.min(b, v));
const rnd = (a, b) => a + Math.random() * (b - a);
const irnd = (a, b) => Math.round(rnd(a, b));
function mulberry32(seed) { return function () { seed |= 0; seed = seed + 0x6D2B79F5 | 0; let t = Math.imul(seed ^ seed >>> 15, 1 | seed); t = t + Math.imul(t ^ t >>> 7, 61 | t) ^ t; return ((t ^ t >>> 14) >>> 0) / 4294967296; }; }
const pad = (h) => String(h).padStart(2, '0') + ':00';

export function relogio(t) {
  const dia = Math.floor(t / 24) + 1;
  const hora = ((t % 24) + 24) % 24;
  const dow = (START_WEEKDAY + Math.floor(t / 24)) % 7;
  const periodo = hora < 5 ? 'dawn' : hora < 12 ? 'morning' : hora < 18 ? 'afternoon' : 'night';
  return { t, dia, hora, dow, diaSemana: DIAS[dow], periodo, label: pad(hora) };
}
export function rotuloHoraAbs(tAbs, tAgora) {
  const a = relogio(tAbs), b = relogio(tAgora);
  if (a.dia === b.dia) return pad(a.hora);
  if (a.dia === b.dia + 1) return (a.hora === 0 ? 'midnight' : 'tomorrow ' + pad(a.hora));
  return `${a.diaSemana} ${pad(a.hora)}`;
}

export function eventoAtivo(w, tipo) { return w.eventos.find((e) => e.tipo === tipo); }

export const despensaDe = (p, w) => (w.casas && w.casas[p.casa] ? w.casas[p.casa].despensa : 0);

export function aberto(lugarId, w, t = w.t) {
  const L = LUGARES[lugarId];
  if (!L) return false;
  if (L.feriado && eventoAtivo(w, 'feriado')) return false;
  if (lugarId === 'fabrica' && eventoAtivo(w, 'folga')) return false;
  if (!L.horario) return true;
  const { hora, dow } = relogio(t);
  for (const r of L.horario) {
    const dias = DIAS_SET[r.dias];
    if (dias.includes(dow) && hora >= r.de && hora < Math.min(r.ate, 24)) return true;
    if (r.ate > 24 && hora < r.ate - 24 && dias.includes((dow + 6) % 7)) return true;
  }
  return false;
}

function precoRestaurante(w) { return eventoAtivo(w, 'desconto') ? PRECO.restaurante_desconto : PRECO.restaurante; }

// Situação do turno de trabalho/aula do morador na hora t.
export function turno(p, w, t = w.t) {
  if (!p.trabalho) return { tem: false, agora: false, txt: null };
  const { hora, dow } = relogio(t);
  const [a, b] = p.turno;
  const dias = DIAS_SET[p.dias];
  const estudante = p.trabalho === 'escola' && p.salario === 0;
  const nomeT = estudante ? 'class' : 'shift';
  const faixa = `${a}h–${b}h`;
  const fechado = !aberto(p.trabalho, w, t) && (
    (LUGARES[p.trabalho].feriado && eventoAtivo(w, 'feriado')) || (p.trabalho === 'fabrica' && eventoAtivo(w, 'folga')));
  let agora;
  if (a < b) agora = dias.includes(dow) && hora >= a && hora < b;
  else agora = (dias.includes(dow) && hora >= a) || (dias.includes((dow + 6) % 7) && hora < b);
  const diaTxt = DIAS_TXT[p.dias] || '';
  if (fechado) return { tem: true, agora: false, txt: `off today (${eventoAtivo(w, 'feriado') ? 'public holiday' : 'the factory gave a day off'})` };
  if (agora) return { tem: true, agora: true, txt: `DURING ${estudante ? 'CLASS' : 'WORK'} HOURS (${nomeT} ${faixa})` };
  if (dias.includes(dow) && hora < a) return { tem: true, agora: false, txt: `${nomeT} today starts at ${a}h (${faixa})` };
  if (dias.includes(dow) && a < b && hora >= b) return { tem: true, agora: false, txt: `today's ${nomeT} is already over (${faixa})` };
  return { tem: true, agora: false, txt: `no ${nomeT} today (${nomeT} ${faixa}, ${diaTxt})` };
}

// ---------------------------------------------------------------- clima
function novoDiaClima(w) {
  const frio = Math.random() < 0.22;
  w.clima.base = frio ? rnd(12, 15) : rnd(19, 27);
  w.clima.chanceChuva = Math.random() < 0.3 ? rnd(0.35, 0.6) : rnd(0.03, 0.18);
}
function passoClima(w) {
  const { hora } = relogio(w.t);
  if (hora === 0 || w.clima.base == null) novoDiaClima(w);
  if (eventoAtivo(w, 'tempestade')) w.clima.cond = 'tempestade';
  else if (w.clima.cond === 'tempestade' || hora % 3 === 0) {
    if (w.clima.cond === 'tempestade' || Math.random() < 0.55) {
      const r = Math.random();
      w.clima.cond = r < w.clima.chanceChuva ? 'chuva' : r < w.clima.chanceChuva + 0.25 ? 'nublado' : 'sol';
    }
  }
  const chuva = w.clima.cond === 'chuva' || w.clima.cond === 'tempestade';
  w.clima.temp = Math.round(w.clima.base + 4.5 * Math.sin(((hora - 9) / 24) * 2 * Math.PI) - (chuva ? 2 : 0));
}
export function climaInfo(w) {
  const { hora } = relogio(w.t);
  const noite = hora < 6 || hora >= 19;
  const c = w.clima.cond, temp = w.clima.temp;
  const frio = temp <= 14;
  const base = { sol: noite ? ['🌙', 'Clear sky'] : ['☀️', 'Sunny'], nublado: ['☁️', 'Cloudy'], chuva: ['🌧️', 'Rain'], tempestade: ['⛈️', 'Storm'] }[c] || ['☀️', 'Sunny'];
  const txtJev = { sol: noite ? 'clear sky' : 'sunny', nublado: 'cloudy', chuva: 'raining', tempestade: 'storm with lightning' }[c];
  return { cond: c, temp, frio, noite, emoji: frio && c !== 'tempestade' && c !== 'chuva' ? '🥶' : base[0], label: frio && c !== 'tempestade' ? `${base[1]} and cold` : base[1], jev: `${txtJev}, ${temp}°C${frio ? ' (cold)' : ''}` };
}

// ---------------------------------------------------------------- mundo
export function criarMundo(perfis, seed = 20260923) {
  const R = mulberry32(seed);
  const r = (a, b) => a + R() * (b - a);
  const w = {
    versao: 1, t: 5, clima: { cond: 'sol', temp: 18, base: 21, chanceChuva: 0.1 }, eventos: [], seqEvento: 0,
    feed: [], stats: { horas: 0, custo: 0, decisoes: 0, tokens: 0, porData: {}, ultimas: [] },
    moradores: {}, casas: {},
  };
  for (const p of perfis) w.casas[p.casa] ||= { despensa: Math.round(r(4, 9)) }; // a despensa é da casa (a família divide)
  for (const p of perfis) {
    const adulto = p.idade >= 18;
    const dinheiro = p.trabalho ? (adulto ? Math.round(r(160, 620)) : Math.round(r(25, 90))) : p.prof.startsWith('retired') ? Math.round(r(180, 480)) : Math.round(r(30, 70));
    w.moradores[p.id] = {
      atv: 'dormir', lugar: p.casa, horas: 7, p: 1,
      fome: Math.round(r(22, 50)), energia: Math.round(r(62, 92)), social: Math.round(r(35, 75)), diversao: Math.round(r(35, 75)),
      saude: Math.round(r(78, 98)), dinheiro, gripe: false, semComer: Math.round(r(8, 11)), acordado: 0,
      hist: [], probs: null, alt: null,
    };
  }
  return w;
}

// Carrega um mundo salvo, completando moradores novos/ausentes.
export function normalizarMundo(w, perfis) {
  const base = criarMundo(perfis);
  if (!w || typeof w !== 'object' || w.versao !== 1) return base;
  w.moradores ||= {};
  for (const p of perfis) if (!w.moradores[p.id]) w.moradores[p.id] = base.moradores[p.id];
  for (const m of Object.values(w.moradores)) { m.semComer ??= 4; m.acordado ??= 0; m.hist ||= []; }
  if (!w.casas) {
    w.casas = {};
    for (const p of perfis) { const c = (w.casas[p.casa] ||= { despensa: 0 }); c.despensa = Math.min(DESPENSA_MAX, c.despensa + (w.moradores[p.id].despensa || 0)); }
  }
  for (const p of perfis) w.casas[p.casa] ||= { despensa: 4 };
  for (const id of Object.keys(w.moradores)) if (!perfis.find((p) => p.id === id)) delete w.moradores[id];
  w.eventos ||= []; w.feed ||= []; w.stats ||= base.stats; w.stats.porData ||= {}; w.stats.ultimas ||= [];
  w.clima ||= base.clima;
  return w;
}

// ---------------------------------------------------------------- opções viáveis por morador
const LAZER = new Set(['socializar_na_praca', 'passear_no_parque', 'ir_ao_bar', 'treinar_na_academia']);
// "Fraco de fome": sem comer há 14 h+ e com fome >= 95, o morador não tem forças para lazer (regra do mundo,
// como lugar fechado). O Jev segue escolhendo entre comer, dormir, descansar etc. Rede de segurança rara.
export function fracoDeFome(m) { return (m.semComer || 0) >= 14 && m.fome >= 95; }
export function opcoes(p, m, w) {
  const out = ['dormir', 'descansar_em_casa'];
  if (p.trabalho && aberto(p.trabalho, w)) out.push('trabalhar');
  const desp = despensaDe(p, w);
  if (desp >= 1) out.push('cozinhar_em_casa');
  if (aberto('restaurante', w) && m.dinheiro >= precoRestaurante(w)) out.push('comer_no_restaurante');
  if (aberto('mercado', w) && m.dinheiro >= 20 && desp <= DESPENSA_MAX - 5) out.push('fazer_compras');
  if (aberto('cafe', w) && m.dinheiro >= PRECO.cafe) out.push('tomar_cafe');
  if (aberto('academia', w) && m.dinheiro >= PRECO.academia) out.push('treinar_na_academia');
  if (aberto('bar', w) && p.idade >= 18 && m.dinheiro >= 25) out.push('ir_ao_bar');
  if (m.gripe || m.saude < 75 || /health-conscious/.test(p.tracos.join(' '))) out.push('ir_ao_medico');
  out.push('socializar_na_praca', 'passear_no_parque');
  const fraco = fracoDeFome(m);
  return ORDEM_ATIVIDADES.filter((a) => out.includes(a) && !(fraco && LAZER.has(a)));
}

// Criteria = the policy. Format "What (price). For whom …": Jev matches the resident card ("sleepy",
// "STARVING", "DURING WORK HOURS", "in a good mood") with each option's "for whom". Leisure is "for whoever is in a
// good mood": without that, someone starving for 30 h kept chasing concerts and circuses (measured: P(eat) 6–17%
// → 45–84% with this text + the card "needs to eat before anything else").
export function criterio(atv, p, w) {
  switch (atv) {
    case 'dormir': return 'Sleep. For whoever is sleepy or tired; the normal choice at dawn.';
    case 'descansar_em_casa': return 'Relax at home (TV, reading). For whoever wants quiet.';
    case 'trabalhar':
      if (p.trabalho === 'escola' && p.salario === 0) return 'Go to class. For whoever is in class hours.';
      return `Work (${LUGARES[p.trabalho].nome.toLowerCase()}, R$ ${p.salario}/h). For whoever is in work hours.`;
    case 'cozinhar_em_casa': return 'Cook at home. For whoever is hungry and wants to save money.';
    case 'comer_no_restaurante': return `Restaurant (R$ ${precoRestaurante(w)}${eventoAtivo(w, 'desconto') ? ', 50% off' : ''}). For whoever is hungry and wants to eat out.`;
    case 'fazer_compras': return `Market (R$ ${PRECO.mercado}). For whoever has an empty home pantry.`;
    case 'tomar_cafe': return `Cafe (R$ ${PRECO.cafe}). For whoever wants to wake up or grab a snack.`;
    case 'treinar_na_academia': return `Gym (R$ ${PRECO.academia}). For whoever is in a good mood and likes to exercise.`;
    case 'ir_ao_bar': return `Bar (R$ ${PRECO.bar}). For whoever is in a good mood and wants party and conversation at night.`;
    case 'ir_ao_medico': return 'Doctor at the hospital (free). For whoever has the flu, a fever or is sick.';
    case 'socializar_na_praca': return 'Square (free). For whoever is in a good mood and wants to see people and enjoy what is going on there.';
    case 'passear_no_parque': return 'Park (free). For whoever is in a good mood and wants fresh air and movement.';
    default: return atv;
  }
}

export function estadoEmPalavras(p, m, w) {
  const h = relogio(w.t).hora;
  const noite = h >= 23 || h < 6;
  const s = [];
  if (m.gripe) s.push('WITH FLU AND FEVER');
  if (m.fome >= 88) s.push(`STARVING, very hungry for ${Math.max(1, m.semComer || 0)}h — needs to eat before anything else`);
  else if (m.fome >= 75) s.push('STARVING');
  else if (m.fome >= 55) s.push('hungry');
  else if (m.fome >= 38) s.push('a little hungry');
  if (m.energia < 20) s.push('falling asleep');
  else if (m.atv !== 'dormir' && (m.acordado >= 16 || (noite && m.energia < 80))) s.push('sleepy');
  else if (m.energia < 40) s.push('tired');
  if (m.atv === 'dormir' && m.energia >= 90 && m.horas >= 6) s.push('well rested, time to get up');
  if (m.saude < 40 && !m.gripe) s.push('in poor health');
  if (m.social < 25) s.push('feeling lonely');
  if (m.diversao < 25) s.push('bored');
  if (m.dinheiro < 30) s.push('almost out of money');
  if (!s.length) s.push('in a good mood, with no urgent needs');
  return s.join(', ');
}

// Compact resident card for `state`. Needs are expressed in WORDS ("STARVING", "sleepy"):
// we measured that Jev reacts much better to salient words than to numbers (see README).
// Last hour's activity is NOT included: it anchored Jev and created inertia (people stayed in the square 20h in a row).
export function ficha(p, m, w) {
  const tu = turno(p, w);
  const partes = [`${p.nome}, ${p.idade} years old, ${p.prof} (${p.tracos.join(', ')})`];
  if (tu.txt) partes.push(tu.txt);
  partes.push(`right now: ${estadoEmPalavras(p, m, w)}`);
  const sono = m.atv === 'dormir' ? `has slept ${m.horas}h` : `awake for ${m.acordado}h`;
  partes.push(`last meal ${m.semComer}h ago, ${sono}`);
  const desp = despensaDe(p, w);
  partes.push(`R$ ${m.dinheiro}, home pantry with ${desp} meal${desp === 1 ? '' : 's'}`);
  return partes.join(' | ');
}

function dicaPeriodo(h) {
  return h >= 23 || h < 5 ? 'dawn, bedtime' : h < 7 ? 'early morning' : h < 11 ? 'morning' : h < 14 ? 'lunch time'
    : h < 18 ? 'afternoon' : h < 21 ? 'evening, dinner and going-out time' : 'night';
}

// Monta a chamada da hora `t` (a hora que está começando). Devolve { state, questions, opcoes }.
export function montarChamada(w, perfis) {
  const rel = relogio(w.t);
  const clima = climaInfo(w);
  const fechados = ORDEM_LUGARES.filter((l) => LUGARES[l].horario || l === 'fabrica').filter((l) => !aberto(l, w));
  const diaTipo = eventoAtivo(w, 'feriado') ? 'public holiday' : rel.dow === 0 || rel.dow === 6 ? 'weekend' : 'weekday';
  const eventos = w.eventos.map((e) => e.estado);
  const state = {
    cidade: 'Jev Village, a small town in rural Brazil',
    agora: `${rel.diaSemana}, ${rel.label} (${dicaPeriodo(rel.hora)}) — ${diaTipo}`,
    clima: clima.jev,
    eventos_na_cidade: eventos.length ? eventos : 'no special event right now',
    lugares_fechados_agora: fechados.length ? fechados.map((l) => LUGARES[l].nome.toLowerCase()).join(', ') : 'none',
    precos: `restaurant R$ ${precoRestaurante(w)} · cafe R$ ${PRECO.cafe} · bar R$ ${PRECO.bar} · market groceries R$ ${PRECO.mercado} · gym R$ ${PRECO.academia} · doctor free`,
    moradores: {},
  };
  const questions = {}; const ops = {};
  const prox = `${rel.label} to ${pad((rel.hora + 1) % 24)}`;
  for (const p of perfis) {
    const m = w.moradores[p.id];
    state.moradores[p.id] = ficha(p, m, w);
    const o = opcoes(p, m, w);
    ops[p.id] = o;
    const criteria = {};
    for (const a of o) criteria[a] = criterio(a, p, w);
    questions[p.id] = {
      type: 'choice',
      instructions: `What does ${p.nome} (${p.id}) do from ${prox}? Check moradores.${p.id}, the hour, the weather and the events.`,
      criteria,
    };
  }
  return { state, questions, opcoes: ops };
}

// ---------------------------------------------------------------- aplicar a hora
function felicidadeDe(m) {
  const dinheiro = clamp(m.dinheiro / 5);
  const f = ((100 - m.fome) + m.energia + m.social + m.diversao + m.saude + dinheiro) / 6 - (m.gripe ? 10 : 0);
  return clamp(f) / 100;
}

function aplicarEfeitos(p, m, atv, w) {
  const d = { ...ATIVIDADES[atv].d };
  const tr = p.tracos.join(' ');
  const acordado = atv !== 'dormir';
  if (/sociable/.test(tr)) d.social = d.social <= 0 ? d.social - 2 : Math.round(d.social * 1.3);
  if (/homebody/.test(tr)) { if (d.social < 0) d.social += 2; if (atv === 'descansar_em_casa' || atv === 'cozinhar_em_casa') d.diversao += 3; }
  if (/party lover/.test(tr)) { if (d.diversao <= 0 && acordado) d.diversao -= 2; if (atv === 'ir_ao_bar') d.diversao = Math.round(d.diversao * 1.4); }
  if (/foodie/.test(tr) && d.fome >= 0) d.fome += 2;
  if (/sleepyhead/.test(tr) && acordado && d.energia < 0) d.energia -= 2;
  if (/fitness/.test(tr) && (atv === 'treinar_na_academia' || atv === 'passear_no_parque')) d.diversao += 8;
  if (/coffee lover/.test(tr)) { if (atv === 'tomar_cafe') d.energia += 6; else if (acordado) d.energia -= 1; }
  const lugar = ATIVIDADES[atv].lugar;
  if (AO_AR_LIVRE.has(lugar)) {
    const c = w.clima.cond;
    if (c === 'chuva') { d.diversao -= 10; d.saude -= 2; }
    if (c === 'tempestade') { d.diversao -= 18; d.saude -= 5; }
    if (w.clima.temp <= 14) d.diversao -= 4;
  }
  if (atv === 'socializar_na_praca' && eventoAtivo(w, 'show')) { d.diversao += /party lover/.test(tr) ? 28 : 20; d.social += 8; }
  // Quem trabalha 4 h+ sem comer faz uma refeição no serviço (marmita/refeitório) — senão ninguém almoça no turno.
  let comeuNoTrabalho = false;
  if (atv === 'trabalhar' && (m.semComer || 0) >= 4 && m.fome >= 40) { d.fome -= 45; comeuNoTrabalho = true; }
  if (m.gripe) { d.saude -= 3; d.energia -= 3; }
  if (m.fome >= 90) d.saude -= 2;
  if (m.energia <= 5 && acordado) d.saude -= 1;

  let gasto = 0;
  if (atv === 'trabalhar') m.dinheiro += p.salario;
  if (atv === 'comer_no_restaurante') gasto = precoRestaurante(w);
  if (atv === 'tomar_cafe') gasto = PRECO.cafe;
  if (atv === 'treinar_na_academia') gasto = PRECO.academia;
  if (atv === 'ir_ao_bar') gasto = Math.min(PRECO.bar, m.dinheiro);
  const casa = w.casas && w.casas[p.casa];
  if (atv === 'fazer_compras') { gasto = Math.min(PRECO.mercado, m.dinheiro); if (casa) casa.despensa = Math.min(DESPENSA_MAX, casa.despensa + Math.max(1, Math.round(6 * gasto / PRECO.mercado))); }
  if (atv === 'cozinhar_em_casa' && casa) casa.despensa = Math.max(0, casa.despensa - 1);
  if (atv === 'ir_ao_medico' && m.gripe) m.gripe = false;
  m.dinheiro = Math.max(0, m.dinheiro - gasto);

  for (const k of ['fome', 'energia', 'social', 'diversao', 'saude']) m[k] = Math.round(clamp(m[k] + d[k]));
  m.semComer = COMER.has(atv) || comeuNoTrabalho ? 0 : (m.semComer || 0) + 1;
  m.acordado = atv === 'dormir' ? 0 : (m.acordado || 0) + 1;
}

// Viradas diárias (meia-noite): contas, aposentadoria, mesada.
function viradaDoDia(w, perfis) {
  for (const p of perfis) {
    const m = w.moradores[p.id];
    if (p.idade >= 18) m.dinheiro = Math.max(0, m.dinheiro - 30);
    if (p.prof.startsWith('retired')) m.dinheiro += 85;
    if (p.idade < 18) m.dinheiro += 20;
    if (p.prof === 'unemployed') m.dinheiro += 25;
    m.hist = [];
  }
}

// Avança o relógio para a próxima hora (antes de chamar o Jev).
export function avancarRelogio(w, perfis) {
  w.t += 1;
  w.eventos = w.eventos.filter((e) => e.ate > w.t);
  if (relogio(w.t).hora === 0) viradaDoDia(w, perfis);
  passoClima(w);
}

// Escolha final. Em geral é a opção mais provável do Jev. Quando o Jev está DIVIDIDO entre opções quase empatadas
// (cada uma com >= 60% da probabilidade da primeira), a cidade sorteia entre elas com peso p^3. Sem isso, um empate
// (ex.: cozinhar 38% × praça 36%) dava sempre o mesmo resultado hora após hora e o morador "travava".
export const AFIAR = 3, EMPATE = 0.6;
export function sortear(probs, k = AFIAR, rnd = Math.random) {
  const ent = Object.entries(probs || {}).filter(([, p]) => p > 0).sort((a, b) => b[1] - a[1]);
  if (!ent.length) return null;
  const cand = ent.filter(([, p]) => p >= ent[0][1] * EMPATE);
  const pesos = cand.map(([a, p]) => [a, Math.pow(p, k)]);
  const tot = pesos.reduce((s, [, v]) => s + v, 0);
  let r = rnd() * tot;
  for (const [a, v] of pesos) { r -= v; if (r <= 0) return a; }
  return pesos[pesos.length - 1][0];
}

// Aplica as respostas do Jev. Devolve o resumo da hora para o feed/SSE.
export function aplicarDecisoes(w, perfis, answers, ops) {
  const rel = relogio(w.t);
  const mudancas = [];
  let semResposta = 0;
  for (const p of perfis) {
    const m = w.moradores[p.id];
    const a = answers && answers[p.id];
    const validas = ops[p.id];
    const probs = {};
    if (a && a.probabilities) for (const [k, v] of Object.entries(a.probabilities)) if (validas.includes(k)) probs[k] = Math.round(v * 1000) / 1000;
    let atv = sortear(probs) || (a && a.choice);
    if (!atv || !validas.includes(atv)) { semResposta++; atv = validas.includes(m.atv) ? m.atv : 'descansar_em_casa'; }
    const ord = Object.entries(probs).sort((x, y) => y[1] - x[1]);
    const pTop = probs[atv] ?? (a && a.confidence) ?? null;
    const alt = ord.find(([k]) => k !== atv);
    m.segiuTop = ord.length ? ord[0][0] === atv : true;
    const antes = m.atv;
    m.horas = antes === atv ? m.horas + 1 : 1;
    m.atv = atv;
    m.p = pTop;
    m.probs = probs;
    m.alt = alt && alt[1] >= 0.12 ? { atv: alt[0], p: alt[1] } : null;
    const lugar = ATIVIDADES[atv].lugar;
    m.lugar = lugar === 'casa' ? p.casa : lugar === 'trabalho' ? p.trabalho : lugar;
    aplicarEfeitos(p, m, atv, w);
    m.hist.push(atv); if (m.hist.length > 24) m.hist.shift();
    if (antes !== atv) mudancas.push({ id: p.id, atv, de: antes, p: pTop, alt: m.alt });
  }
  // Seleciona o que vai para o feed: prioriza reações a eventos, atividades raras e decisões apertadas.
  const lugaresEvento = new Set(w.eventos.map((e) => e.lugar).filter(Boolean));
  const raras = new Set(['ir_ao_medico', 'ir_ao_bar', 'socializar_na_praca', 'passear_no_parque', 'treinar_na_academia', 'comer_no_restaurante', 'fazer_compras']);
  const peso = (c) => {
    const lug = ATIVIDADES[c.atv].lugar;
    let s = 0;
    if (lugaresEvento.has(lug) || (lug === 'trabalho' && lugaresEvento.has(perfis.find((p) => p.id === c.id).trabalho))) s += 5;
    if (raras.has(c.atv)) s += 2;
    if (c.alt && c.p != null && c.p - c.alt.p < 0.25) s += 1.5;
    return s + Math.random();
  };
  const escolhidas = [...mudancas].sort((a, b) => peso(b) - peso(a)).slice(0, 7);
  const feed = escolhidas.map((c) => ({ k: 'd', t: w.t, id: c.id, atv: c.atv, p: c.p, alt: c.alt }));
  if (mudancas.length > escolhidas.length) feed.push({ k: 'mais', t: w.t, n: mudancas.length - escolhidas.length });
  return { rel, mudancas: mudancas.length, semResposta, feed };
}

export function ocupacao(w, perfis) {
  const o = Object.fromEntries(ORDEM_LUGARES.map((l) => [l, 0]));
  for (const p of perfis) {
    const m = w.moradores[p.id];
    const l = m.lugar && m.lugar.startsWith('c') && m.lugar.length === 3 ? 'casa' : m.lugar;
    if (l in o) o[l]++;
  }
  return o;
}

export function felicidadeMedia(w, perfis) {
  let s = 0; for (const p of perfis) s += felicidadeDe(w.moradores[p.id]);
  return s / perfis.length;
}
export function felicidade(m) { return felicidadeDe(m); }

// Cria um evento a partir do modo Deus. `extra` traz o texto/classificação do evento livre.
export function criarEvento(w, tipo, extra = {}, perfis = []) {
  const def = EVENTOS[tipo];
  const ate = w.t + 1 + def.dur; // vale a partir da próxima hora
  const id = 'e' + (++w.seqEvento);
  const ateTxt = rotuloHoraAbs(ate, w.t + 1);
  let ev;
  if (tipo === 'livre') {
    const lugarTxt = extra.lugar && extra.lugar !== 'cidade_toda' ? ` (near: ${LUGARES[extra.lugar]?.nome.toLowerCase() || extra.lugar})` : '';
    ev = { id, tipo, emoji: extra.emoji || '📣', titulo: extra.texto, lugar: extra.lugar && LUGARES[extra.lugar] ? extra.lugar : null, ate, criado: w.t, estado: `📣 Happening in the city now (until ${ateTxt}): "${extra.texto}"${lugarTxt}` };
  } else {
    ev = { id, tipo, emoji: def.emoji, titulo: def.titulo, lugar: def.lugar, ate, criado: w.t, estado: def.estado(ateTxt) };
  }
  // Um evento do mesmo tipo substitui o anterior (renova a duração); eventos livres acumulam até 3.
  if (tipo !== 'livre') w.eventos = w.eventos.filter((e) => e.tipo !== tipo);
  else { const livres = w.eventos.filter((e) => e.tipo === 'livre'); if (livres.length >= 3) w.eventos = w.eventos.filter((e) => e.id !== livres[0].id); }
  w.eventos.push(ev);
  const efeitos = [];
  if (tipo === 'tempestade') w.clima.cond = 'tempestade';
  if (tipo === 'gripe') {
    const alvos = perfis.filter(() => Math.random() < 0.38);
    for (const p of alvos) { const m = w.moradores[p.id]; m.gripe = true; m.saude = Math.min(m.saude, irnd(24, 42)); m.energia = Math.max(0, m.energia - 15); }
    efeitos.push(`${alvos.length} residents caught the flu`);
  }
  return { ev, efeitos };
}

export function eventoParaCliente(e, w) {
  return { id: e.id, tipo: e.tipo, emoji: e.emoji, titulo: e.titulo, lugar: e.lugar, ate: e.ate, ate_label: rotuloHoraAbs(e.ate, w.t), resta: Math.max(0, e.ate - w.t) };
}

export { PRECO };
